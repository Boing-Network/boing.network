//! Consensus v2 engine tests: targeted regressions for the 2026-11 review findings (H1, C2, H3)
//! and a randomized multi-node simulator that checks agreement under message loss, reordering,
//! timeouts and a Byzantine validator.

use super::*;
use crate::bft_quorum;
use boing_primitives::{BlockHeader, Hash};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::HashSet;

const CHAIN: u64 = 77;
const HEIGHT: u64 = 1;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i.wrapping_add(1); 32])
}

fn id(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn block(proposer: AccountId, height: u64, nonce: u64) -> Block {
    Block {
        header: BlockHeader {
            parent_hash: Hash::ZERO,
            height,
            timestamp: nonce,
            proposer,
            tx_root: Hash::ZERO,
            receipts_root: Hash::ZERO,
            state_root: Hash::ZERO,
            blobs_root: None,
        },
        transactions: vec![],
        signatures: vec![],
        priority_tips: vec![],
        gas_limits: vec![],
    }
}

struct Set {
    vals: Vec<AccountId>,
}

impl Set {
    fn new(n: u8) -> (Self, Vec<SigningKey>) {
        let keys: Vec<SigningKey> = (0..n).map(key).collect();
        let vals = keys.iter().map(id).collect();
        (Self { vals }, keys)
    }
}

impl BftMembership for Set {
    fn is_validator(&self, who: &AccountId) -> bool {
        self.vals.contains(who)
    }
    fn counts(&self, who: &AccountId) -> bool {
        self.vals.contains(who)
    }
    fn quorum(&self) -> usize {
        bft_quorum(self.vals.len())
    }
    fn join_threshold(&self) -> usize {
        (self.vals.len() - 1) / 3 + 1
    }
    fn leader(&self, height: u64, view: u64) -> AccountId {
        self.vals[((height + view) % self.vals.len() as u64) as usize]
    }
}

fn leader_index(m: &Set, view: u64) -> usize {
    let l = m.leader(HEIGHT, view);
    m.vals.iter().position(|a| *a == l).unwrap()
}

fn broadcasts(out: &[BftOutput]) -> Vec<ConsensusMsgV2> {
    out.iter()
        .filter_map(|o| match o {
            BftOutput::Broadcast(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn commits(out: &[BftOutput]) -> Vec<Hash> {
    out.iter()
        .filter_map(|o| match o {
            BftOutput::Commit { block_hash, .. } | BftOutput::MissingBlock { block_hash, .. } => {
                Some(*block_hash)
            }
            _ => None,
        })
        .collect()
}

/// Deliver every message to every node (except back to its sender) until quiet.
fn flood(m: &Set, nodes: &mut [Bft], mut queue: Vec<(usize, ConsensusMsgV2)>) -> Vec<Vec<Hash>> {
    let mut decided = vec![Vec::new(); nodes.len()];
    while let Some((from, msg)) = queue.pop() {
        for (i, n) in nodes.iter_mut().enumerate() {
            if i == from {
                continue;
            }
            let out = n.on_message(m, msg.clone()).unwrap_or_default();
            decided[i].extend(commits(&out));
            queue.extend(broadcasts(&out).into_iter().map(|b| (i, b)));
        }
    }
    decided
}

#[test]
fn happy_path_commits_in_view_zero() {
    let (m, keys) = Set::new(4);
    let mut nodes: Vec<Bft> = keys
        .iter()
        .map(|k| Bft::new(CHAIN, HEIGHT, Some(k.clone())))
        .collect();
    let l = leader_index(&m, 0);
    let b = block(m.vals[l], HEIGHT, 1);
    let out = nodes[l].propose(&m, b.clone()).expect("leader proposes");
    let mut decided = flood(
        &m,
        &mut nodes,
        broadcasts(&out).into_iter().map(|x| (l, x)).collect(),
    );
    decided[l].extend(commits(&out));
    for d in decided {
        assert_eq!(d, vec![b.hash()]);
    }
}

/// A proposal for `height` whose block carries `body` bytes of deploy payload.
fn big_proposal(signer: &SigningKey, height: u64, view: u64, body: usize) -> ConsensusMsgV2 {
    use boing_primitives::{AccessList, Transaction, TransactionPayload};
    let mut b = block(id(signer), height, view);
    b.transactions.push(Transaction {
        nonce: view,
        sender: id(signer),
        payload: TransactionPayload::ContractDeploy {
            bytecode: vec![0; body],
            create2_salt: None,
        },
        access_list: AccessList::default(),
    });
    ConsensusMsgV2::Proposal(Box::new(ProposalV2::sign(
        CHAIN, view, b, None, None, signer,
    )))
}

#[test]
fn nonvalidator_future_proposals_are_not_buffered() {
    // GHSA-rvrw-jpg8-jgx7: self-signed next-height proposals from a non-member took buffer space.
    let (m, keys) = Set::new(4);
    let outsider = key(200);
    let mut bft = Bft::new(CHAIN, HEIGHT, Some(keys[0].clone()));
    for view in 0..8 {
        let msg = big_proposal(&outsider, HEIGHT + 1, view, 64 * 1024);
        assert!(matches!(
            bft.on_message(&m, msg),
            Err(BftReject::NotValidator)
        ));
    }
    assert_eq!(bft.future_buffered_bytes(), 0);
    let replay = bft.reset(&m, HEIGHT + 1);
    assert!(replay.is_empty());

    // A member's next-height proposal is still kept and replayed after the height change.
    let mut bft = Bft::new(CHAIN, HEIGHT, Some(keys[0].clone()));
    let member = big_proposal(&keys[1], HEIGHT + 1, 0, 1024);
    bft.on_message(&m, member).unwrap();
    assert!(bft.future_buffered_bytes() > 0);
    let replay = bft.reset(&m, HEIGHT + 1);
    assert_eq!(
        replay
            .iter()
            .filter(|o| matches!(o, BftOutput::ReplayProposal(_)))
            .count(),
        1
    );
}

#[test]
fn future_buffer_is_bounded_in_bytes() {
    // Even members cannot make the next-height buffer hold more than MAX_FUTURE_BYTES.
    let (m, keys) = Set::new(4);
    let mut bft = Bft::new(CHAIN, HEIGHT, Some(keys[0].clone()));
    let body = 8 * 1024 * 1024;
    for view in 0..12 {
        bft.on_message(&m, big_proposal(&keys[1], HEIGHT + 1, view, body))
            .unwrap();
        assert!(bft.future_buffered_bytes() <= MAX_FUTURE_BYTES);
    }
    assert!(bft.future_buffered_bytes() > MAX_FUTURE_BYTES / 2);
}

#[test]
fn proposal_from_non_leader_or_with_bad_signature_is_rejected() {
    // H3: proposals are signed by the view's leader and nothing else is accepted.
    let (m, keys) = Set::new(4);
    let l = leader_index(&m, 0);
    let other = (l + 1) % 4;
    let n = Bft::new(CHAIN, HEIGHT, Some(keys[(l + 2) % 4].clone()));
    let wrong = ProposalV2::sign(
        CHAIN,
        0,
        block(m.vals[other], HEIGHT, 1),
        None,
        None,
        &keys[other],
    );
    assert_eq!(n.precheck_proposal(&m, &wrong), Err(BftReject::NotLeader));
    // Leader's block, signed by someone else and relabelled.
    let mut forged = ProposalV2::sign(
        CHAIN,
        0,
        block(m.vals[l], HEIGHT, 1),
        None,
        None,
        &keys[other],
    );
    forged.proposer = m.vals[l];
    assert!(matches!(
        n.precheck_proposal(&m, &forged),
        Err(BftReject::Invalid(_))
    ));
    // Leader signing a block that names another proposer, without being forced to.
    let relabel = ProposalV2::sign(
        CHAIN,
        0,
        block(m.vals[other], HEIGHT, 1),
        None,
        None,
        &keys[l],
    );
    assert_eq!(n.precheck_proposal(&m, &relabel), Err(BftReject::NotLeader));
    let ok = ProposalV2::sign(CHAIN, 0, block(m.vals[l], HEIGHT, 1), None, None, &keys[l]);
    assert_eq!(n.precheck_proposal(&m, &ok), Ok(()));
    let mut wrong_chain = ok.clone();
    wrong_chain.chain_id = CHAIN + 1;
    assert_eq!(
        n.precheck_proposal(&m, &wrong_chain),
        Err(BftReject::WrongChain)
    );
}

#[test]
fn revote_in_a_later_view_is_not_equivocation() {
    // H1: votes are bound to the view, so an honest prepare for B in view 1 after a prepare for A
    // in view 0 is not evidence; two prepares in one view are.
    let k = key(9);
    let a = VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, Hash([1; 32]), &k);
    let b = VoteV2::sign(CHAIN, HEIGHT, 1, VotePhase::Prepare, Hash([2; 32]), &k);
    assert!(EquivocationEvidenceV2::try_from_votes(a.clone(), b).is_err());
    let c = VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, Hash([2; 32]), &k);
    let ev = EquivocationEvidenceV2::try_from_votes(a, c).expect("same view, two blocks");
    assert!(ev.verify().is_ok());
}

#[test]
fn engine_reports_same_view_double_vote_only() {
    let (m, keys) = Set::new(4);
    let mut n = Bft::new(CHAIN, HEIGHT, Some(keys[0].clone()));
    let bad = &keys[3];
    let v0a = VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, Hash([1; 32]), bad);
    let v1b = VoteV2::sign(CHAIN, HEIGHT, 1, VotePhase::Prepare, Hash([2; 32]), bad);
    let v0b = VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, Hash([2; 32]), bad);
    assert!(n.on_vote(&m, v0a).unwrap().is_empty());
    let out = n.on_vote(&m, v1b).unwrap();
    assert!(!out.iter().any(|o| matches!(o, BftOutput::Equivocation(_))));
    let out = n.on_vote(&m, v0b).unwrap();
    assert!(out.iter().any(|o| matches!(o, BftOutput::Equivocation(_))));
}

/// C2 regression: a quorum locks block A in view 0 but the commit never completes; the view times
/// out. The next leader must re-propose A, and a proposal of a different block B is refused by
/// the engine (MustRepropose) and by locked validators.
#[test]
fn lock_forces_reproposal_after_view_change() {
    let (m, keys) = Set::new(4);
    let mut nodes: Vec<Bft> = keys
        .iter()
        .map(|k| Bft::new(CHAIN, HEIGHT, Some(k.clone())))
        .collect();
    let l0 = leader_index(&m, 0);
    let a = block(m.vals[l0], HEIGHT, 1);
    let out = nodes[l0].propose(&m, a.clone()).unwrap();
    let proposal = broadcasts(&out)
        .into_iter()
        .find(|x| matches!(x, ConsensusMsgV2::Proposal(_)))
        .unwrap();
    // Everyone receives the proposal; collect prepare votes but deliver no commit votes.
    let mut prepares = Vec::new();
    for (i, n) in nodes.iter_mut().enumerate() {
        let out = if i == l0 {
            out.clone()
        } else {
            n.on_message(&m, proposal.clone()).unwrap()
        };
        for b in broadcasts(&out) {
            if let ConsensusMsgV2::Vote(v) = b {
                if v.phase == VotePhase::Prepare {
                    prepares.push(v);
                }
            }
        }
    }
    assert_eq!(prepares.len(), 4);
    // Only node `lk` sees a prepare quorum (it locks on A; its commit vote is lost).
    let lk = (l0 + 2) % 4;
    assert_ne!(lk, leader_index(&m, 1));
    for v in &prepares {
        let _ = nodes[lk].on_vote(&m, v.clone());
    }
    assert_eq!(nodes[lk].high_qc().map(|q| q.block_hash), Some(a.hash()));
    // Everyone times out of view 0; deliver all timeouts.
    let mut touts = Vec::new();
    for (i, n) in nodes.iter_mut().enumerate() {
        for b in broadcasts(&n.on_local_timeout(&m)) {
            touts.push((i, b));
        }
    }
    // Deliver the locked validator's timeout first so the next leader learns the lock.
    touts.sort_by_key(|(from, _)| *from != lk);
    let mut propose_now = Vec::new();
    for (from, t) in &touts {
        for (i, n) in nodes.iter_mut().enumerate() {
            if i != *from {
                for o in n.on_message(&m, t.clone()).unwrap_or_default() {
                    if let BftOutput::ProposeNow {
                        view,
                        reproposal,
                        justify,
                    } = o
                    {
                        propose_now.push((i, view, reproposal, justify));
                    }
                }
            }
        }
    }
    let l1 = leader_index(&m, 1);
    let (who, view, reproposal, justify) =
        propose_now.into_iter().next().expect("leader of view 1");
    assert_eq!((who, view), (l1, 1));
    assert_eq!(reproposal, Some(a.hash()), "lock reported through timeouts");
    // A malicious view-1 leader proposing B with the same certificate but no high_qc.
    let b = block(m.vals[l1], HEIGHT, 2);
    let evil = ProposalV2::sign(CHAIN, 1, b.clone(), justify.clone(), None, &keys[l1]);
    assert_eq!(
        nodes[lk].precheck_proposal(&m, &evil),
        Err(BftReject::MustRepropose)
    );
    // Even hiding the lock (a TC that omits it) cannot move the locked validator: build a TC from
    // the three timeouts that carry no lock.
    let unlocked: Vec<TimeoutV2> = touts
        .iter()
        .filter_map(|(_, t)| match t {
            ConsensusMsgV2::Timeout(t) if t.high_qc.is_none() => Some((**t).clone()),
            _ => None,
        })
        .collect();
    assert_eq!(unlocked.len(), 3);
    let tc = TimeoutCert {
        chain_id: CHAIN,
        height: HEIGHT,
        view: 0,
        timeouts: unlocked,
    };
    let sneaky = ProposalV2::sign(CHAIN, 1, b, Some(tc), None, &keys[l1]);
    let out = nodes[lk].on_proposal(&m, sneaky).unwrap();
    assert!(
        !broadcasts(&out)
            .iter()
            .any(|x| matches!(x, ConsensusMsgV2::Vote(v) if v.view == 1)),
        "locked validator must not vote for a conflicting block"
    );
    // The honest leader re-proposes A and the network commits A.
    let body = nodes[l1].block(&a.hash()).cloned().unwrap();
    let mut fresh: Vec<Bft> = nodes.drain(..).collect();
    let out = fresh[l1].propose(&m, body).expect("re-proposal");
    let decided = flood(
        &m,
        &mut fresh,
        broadcasts(&out).into_iter().map(|x| (l1, x)).collect(),
    );
    for (i, d) in decided.iter().enumerate() {
        if i != lk {
            assert!(d.iter().all(|h| *h == a.hash()));
        }
    }
    assert!(decided.iter().flatten().all(|h| *h == a.hash()));
    assert!(!decided.iter().flatten().collect::<Vec<_>>().is_empty());
}

#[test]
fn safety_state_survives_restart() {
    let (m, keys) = Set::new(4);
    let l = leader_index(&m, 0);
    let me = (l + 1) % 4;
    let mut n = Bft::new(CHAIN, HEIGHT, Some(keys[me].clone()));
    let p = ProposalV2::sign(CHAIN, 0, block(m.vals[l], HEIGHT, 1), None, None, &keys[l]);
    let out = n.on_proposal(&m, p).unwrap();
    assert_eq!(broadcasts(&out).len(), 2, "relay + prepare vote");
    let saved = n.safety_state().clone();
    let mut r = Bft::restore(CHAIN, HEIGHT, Some(keys[me].clone()), saved);
    // A second proposal in view 0 after restart gets no vote (already signed in view 0).
    let p2 = ProposalV2::sign(CHAIN, 0, block(m.vals[l], HEIGHT, 2), None, None, &keys[l]);
    let out = r.on_proposal(&m, p2).unwrap();
    assert!(!broadcasts(&out)
        .iter()
        .any(|x| matches!(x, ConsensusMsgV2::Vote(_))));
}

// ---------------------------------------------------------------------------------------------
// Randomized simulator
// ---------------------------------------------------------------------------------------------

/// Seeds per simulator test (debug builds verify signatures slowly; CI runs debug).
fn seeds(release: u64) -> u64 {
    if cfg!(debug_assertions) {
        (release / 2).max(8)
    } else {
        release
    }
}

struct Sim {
    m: Set,
    keys: Vec<SigningKey>,
    byz: HashSet<usize>,
    nodes: Vec<Option<Bft>>,
    /// (to, msg)
    net: Vec<(usize, ConsensusMsgV2)>,
    store: HashMap<Hash, Block>,
    decided: Vec<Option<Hash>>,
    nonce: u64,
    rng: StdRng,
}

impl Sim {
    fn new(n: u8, byz: &[usize], seed: u64) -> Self {
        let (m, keys) = Set::new(n);
        let byz: HashSet<usize> = byz.iter().copied().collect();
        let nodes = (0..n as usize)
            .map(|i| (!byz.contains(&i)).then(|| Bft::new(CHAIN, HEIGHT, Some(keys[i].clone()))))
            .collect();
        Self {
            m,
            keys,
            byz,
            nodes,
            net: Vec::new(),
            store: HashMap::new(),
            decided: vec![None; n as usize],
            nonce: 0,
            rng: StdRng::seed_from_u64(seed),
        }
    }

    fn n(&self) -> usize {
        self.keys.len()
    }

    fn send_all(&mut self, from: usize, msg: ConsensusMsgV2) {
        for to in 0..self.n() {
            if to != from {
                self.net.push((to, msg.clone()));
            }
        }
    }

    fn handle(&mut self, i: usize, out: Vec<BftOutput>) {
        for o in out {
            match o {
                BftOutput::Broadcast(msg) => {
                    if let ConsensusMsgV2::Proposal(p) = &msg {
                        self.store.insert(p.block.hash(), p.block.clone());
                    }
                    self.send_all(i, msg);
                }
                BftOutput::Commit { block_hash, cert }
                | BftOutput::MissingBlock { block_hash, cert } => {
                    assert!(cert.verify(self.m.quorum(), |a| self.m.counts(a)).is_ok());
                    assert_eq!(cert.phase, VotePhase::Commit);
                    if let Some(prev) = self.decided[i] {
                        assert_eq!(prev, block_hash, "node {i} decided twice");
                    }
                    self.decided[i] = Some(block_hash);
                }
                BftOutput::Equivocation(ev) => {
                    assert!(ev.verify().is_ok());
                    assert!(
                        self.byz.contains(
                            &self
                                .m
                                .vals
                                .iter()
                                .position(|a| *a == ev.validator())
                                .unwrap()
                        ),
                        "honest validator reported as equivocating"
                    );
                }
                BftOutput::ProposeNow { reproposal, .. } => self.honest_propose(i, reproposal),
                BftOutput::ReplayProposal(p) => self.net.push((i, ConsensusMsgV2::Proposal(p))),
            }
        }
    }

    fn honest_propose(&mut self, i: usize, reproposal: Option<Hash>) {
        let body = match reproposal {
            // The host fetches the locked body from peers when it lacks it.
            Some(h) => match self.store.get(&h) {
                Some(b) => b.clone(),
                None => return,
            },
            None => {
                self.nonce += 1;
                block(self.m.vals[i], HEIGHT, self.nonce)
            }
        };
        let m = &self.m;
        let Some(node) = self.nodes[i].as_mut() else {
            return;
        };
        if let Some(out) = node.propose(m, body) {
            self.handle(i, out);
        }
    }

    /// Byzantine behaviour on seeing a message: sign prepare and commit votes for every block it
    /// sees, in the message's view, and send them to a random subset; when it leads view 0, send
    /// two different proposals to two halves.
    fn byz_react(&mut self, b: usize, msg: &ConsensusMsgV2) {
        let k = self.keys[b].clone();
        let (view, hash) = match msg {
            ConsensusMsgV2::Proposal(p) => (p.view, p.block.hash()),
            ConsensusMsgV2::Vote(v) => (v.view, v.block_hash),
            ConsensusMsgV2::Timeout(_) | ConsensusMsgV2::TimeoutCert(_) => return,
        };
        for phase in [VotePhase::Prepare, VotePhase::Commit] {
            let v = VoteV2::sign(CHAIN, HEIGHT, view, phase, hash, &k);
            for to in 0..self.n() {
                if to != b && self.rng.gen_bool(0.5) {
                    self.net.push((to, ConsensusMsgV2::Vote(v.clone())));
                }
            }
        }
    }

    fn byz_lead_view_zero(&mut self, b: usize) {
        let k = self.keys[b].clone();
        let x = block(self.m.vals[b], HEIGHT, 1_000_001);
        let y = block(self.m.vals[b], HEIGHT, 1_000_002);
        self.store.insert(x.hash(), x.clone());
        self.store.insert(y.hash(), y.clone());
        let px = ConsensusMsgV2::Proposal(Box::new(ProposalV2::sign(CHAIN, 0, x, None, None, &k)));
        let py = ConsensusMsgV2::Proposal(Box::new(ProposalV2::sign(CHAIN, 0, y, None, None, &k)));
        for to in 0..self.n() {
            if to != b {
                let msg = if self.rng.gen_bool(0.5) {
                    px.clone()
                } else {
                    py.clone()
                };
                self.net.push((to, msg));
            }
        }
    }

    fn deliver_one(&mut self, drop_p: f64) -> bool {
        if self.net.is_empty() {
            return false;
        }
        let idx = self.rng.gen_range(0..self.net.len());
        let (to, msg) = self.net.swap_remove(idx);
        if self.rng.gen_bool(drop_p) {
            return true;
        }
        if self.byz.contains(&to) {
            if self.rng.gen_bool(0.3) {
                self.byz_react(to, &msg);
            }
            return true;
        }
        let m = &self.m;
        let node = self.nodes[to].as_mut().unwrap();
        if let ConsensusMsgV2::Proposal(p) = &msg {
            // Host executes before handing to the engine; every block is valid here.
            if node.precheck_proposal(m, p).is_err() {
                return true;
            }
        }
        let out = node.on_message(m, msg).unwrap_or_default();
        self.handle(to, out);
        true
    }

    fn timeout(&mut self, i: usize) {
        if self.decided[i].is_some() {
            return;
        }
        let m = &self.m;
        let out = self.nodes[i].as_mut().unwrap().on_local_timeout(m);
        self.handle(i, out);
    }

    fn honest(&self) -> Vec<usize> {
        (0..self.n()).filter(|i| !self.byz.contains(i)).collect()
    }

    fn run(&mut self, chaos_steps: usize, drop_p: f64, timeout_p: f64) {
        let l0 = leader_index(&self.m, 0);
        if self.byz.contains(&l0) {
            self.byz_lead_view_zero(l0);
        } else {
            self.honest_propose(l0, None);
        }
        for _ in 0..chaos_steps {
            if self.rng.gen_bool(timeout_p) {
                let h = self.honest();
                let i = h[self.rng.gen_range(0..h.len())];
                self.timeout(i);
            }
            self.deliver_one(drop_p);
        }
        // Network stabilises: no loss, timers fire only when the network is quiet.
        for _round in 0..200 {
            while self.deliver_one(0.0) {}
            if self.honest().iter().any(|&i| self.decided[i].is_some()) {
                break;
            }
            for i in self.honest() {
                self.timeout(i);
            }
        }
    }

    fn check_agreement(&self) -> Option<Hash> {
        let mut seen: Option<Hash> = None;
        for i in self.honest() {
            if let Some(h) = self.decided[i] {
                if let Some(s) = seen {
                    assert_eq!(s, h, "two honest nodes decided different blocks");
                }
                seen = Some(h);
            }
        }
        seen
    }
}

#[test]
fn simulator_all_honest_agrees_and_decides() {
    for seed in 0..seeds(60) {
        let mut s = Sim::new(4, &[], seed);
        s.run(400, 0.2, 0.05);
        assert!(s.check_agreement().is_some(), "seed {seed}: no decision");
    }
}

#[test]
fn simulator_one_byzantine_of_four() {
    for seed in 0..seeds(150) {
        let byz = (seed % 4) as usize;
        let mut s = Sim::new(4, &[byz], seed);
        s.run(600, 0.25, 0.05);
        assert!(s.check_agreement().is_some(), "seed {seed}: no decision");
    }
}

#[test]
fn simulator_two_byzantine_of_seven() {
    for seed in 0..seeds(80) {
        let a = (seed % 7) as usize;
        let b = ((seed / 7 + a as u64 + 1) % 7) as usize;
        let byz: Vec<usize> = if a == b { vec![a] } else { vec![a, b] };
        let mut s = Sim::new(7, &byz, 10_000 + seed);
        s.run(1500, 0.3, 0.03);
        assert!(s.check_agreement().is_some(), "seed {seed}: no decision");
    }
}

/// Public-testnet open-validator shape: one counting anchor, one non-counting open validator,
/// quorum one.
struct AnchorOpen {
    anchor: AccountId,
    open: AccountId,
}

impl BftMembership for AnchorOpen {
    fn is_validator(&self, a: &AccountId) -> bool {
        *a == self.anchor || *a == self.open
    }
    fn counts(&self, a: &AccountId) -> bool {
        *a == self.anchor
    }
    fn quorum(&self) -> usize {
        1
    }
    fn join_threshold(&self) -> usize {
        1
    }
    fn leader(&self, _: u64, _: u64) -> AccountId {
        self.anchor
    }
}

/// GHSA-87m2-hvcj-chg3: a non-counting timeout entry (unsigned or not) carrying an unsigned prepare
/// certificate is ignored: it never becomes a receiver's lock or a proposal's required block.
#[test]
fn timeout_cert_ignores_non_counting_entries() {
    let (anchor, open) = (key(0), key(1));
    let m = AnchorOpen {
        anchor: id(&anchor),
        open: id(&open),
    };
    let fake_qc = QuorumCert {
        chain_id: CHAIN,
        height: HEIGHT,
        view: 99,
        phase: VotePhase::Prepare,
        block_hash: Hash([0xee; 32]),
        signatures: vec![],
    };
    let forged = TimeoutV2 {
        chain_id: CHAIN,
        height: HEIGHT,
        view: 0,
        high_qc: Some(fake_qc.clone()),
        validator: AccountId([0xfa; 32]),
        signature: boing_primitives::Signature([0; 64]),
    };
    let signed_bad_qc = TimeoutV2::sign(CHAIN, HEIGHT, 0, Some(fake_qc), &open);
    for extra in [forged, signed_bad_qc] {
        let tc = TimeoutCert {
            chain_id: CHAIN,
            height: HEIGHT,
            view: 0,
            timeouts: vec![TimeoutV2::sign(CHAIN, HEIGHT, 0, None, &anchor), extra],
        };
        assert!(tc.verify(1, |a| m.counts(a)).is_ok());
        assert!(tc.max_qc(|a| m.counts(a)).is_none());
        let mut n = Bft::new(CHAIN, HEIGHT, None);
        n.on_timeout_cert(&m, tc).unwrap();
        assert!(n.high_qc().is_none(), "no lock from a non-counting entry");
        assert_eq!(n.view(), 1);
    }
}

/// Audit follow-up: a certificate padded with many non-counting entries is rejected or accepted on
/// structure alone, without a signature check per padded entry.
#[test]
fn padded_timeout_cert_is_checked_before_any_signature() {
    let (anchor, open) = (key(0), key(1));
    let m = AnchorOpen {
        anchor: id(&anchor),
        open: id(&open),
    };
    let junk: Vec<TimeoutV2> = (0..1000u32)
        .map(|i| {
            let mut v = [0u8; 32];
            v[..4].copy_from_slice(&i.to_le_bytes());
            TimeoutV2 {
                chain_id: CHAIN,
                height: HEIGHT,
                view: 0,
                high_qc: None,
                validator: AccountId(v),
                signature: boing_primitives::Signature([0; 64]),
            }
        })
        .collect();
    // No counting signer: below quorum before any signature is looked at.
    let tc = TimeoutCert {
        chain_id: CHAIN,
        height: HEIGHT,
        view: 0,
        timeouts: junk.clone(),
    };
    assert!(matches!(
        tc.verify(1, |a| m.counts(a)),
        Err(boing_primitives::ConsensusV2Error::BelowQuorum { got: 0, need: 1 })
    ));
    // One counting signer: only its entry is verified (an invalid junk signature is never reached).
    let mut with_anchor = junk;
    with_anchor.push(TimeoutV2::sign(CHAIN, HEIGHT, 0, None, &anchor));
    let tc = TimeoutCert {
        chain_id: CHAIN,
        height: HEIGHT,
        view: 0,
        timeouts: with_anchor,
    };
    assert!(tc.verify(1, |a| m.counts(a)).is_ok());
}

/// GHSA-h6fm-c9fh-gxm5: future-view spam from a non-counting validator must not stop the anchor's
/// real-view vote from forming a certificate.
#[test]
fn future_view_vote_spam_cannot_block_counting_votes() {
    let (anchor, open) = (key(0), key(1));
    let m = AnchorOpen {
        anchor: id(&anchor),
        open: id(&open),
    };
    let mut n = Bft::new(CHAIN, HEIGHT, Some(anchor.clone()));
    let mut far = 0;
    for i in 0..4096u64 {
        let v = VoteV2::sign(
            CHAIN,
            HEIGHT,
            i + 1,
            VotePhase::Prepare,
            Hash([(i as u8).wrapping_add(1); 32]),
            &open,
        );
        if matches!(n.on_vote(&m, v), Err(BftReject::FarFutureView { .. })) {
            far += 1;
        }
    }
    assert_eq!(far, 4096 - MAX_VIEW_AHEAD as usize);
    let h = Hash([0xa5; 32]);
    n.on_vote(
        &m,
        VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, h, &anchor),
    )
    .unwrap();
    assert_eq!(n.high_qc().map(|q| q.block_hash), Some(h));
}

/// Bucket cap: even when non-counting votes fill every bucket in the view window, a counting vote
/// is still admitted.
#[test]
fn vote_bucket_cap_never_drops_counting_votes() {
    let (anchor, open) = (key(0), key(1));
    let m = AnchorOpen {
        anchor: id(&anchor),
        open: id(&open),
    };
    let mut n = Bft::new(CHAIN, HEIGHT, None);
    // Fill the buckets directly (the view window alone keeps one signer far below the cap).
    for i in 0..MAX_VOTE_BUCKETS as u64 {
        let mut hb = [0u8; 32];
        hb[..8].copy_from_slice(&i.to_le_bytes());
        n.votes
            .entry((1, VotePhase::Prepare, Hash(hb)))
            .or_default();
    }
    let h = Hash([0xa5; 32]);
    n.on_vote(
        &m,
        VoteV2::sign(CHAIN, HEIGHT, 0, VotePhase::Prepare, h, &anchor),
    )
    .unwrap();
    assert_eq!(n.high_qc().map(|q| q.block_hash), Some(h));
}

/// Far-future timeouts are dropped; timeouts within the window still let a node join a view.
#[test]
fn far_future_timeouts_are_dropped() {
    let (anchor, open) = (key(0), key(1));
    let m = AnchorOpen {
        anchor: id(&anchor),
        open: id(&open),
    };
    let mut n = Bft::new(CHAIN, HEIGHT, None);
    let t = TimeoutV2::sign(CHAIN, HEIGHT, MAX_VIEW_AHEAD + 1, None, &open);
    assert!(matches!(
        n.on_timeout(&m, t),
        Err(BftReject::FarFutureView { .. })
    ));
    let t = TimeoutV2::sign(CHAIN, HEIGHT, MAX_VIEW_AHEAD, None, &anchor);
    n.on_timeout(&m, t).unwrap();
    assert!(n.view() > 0);
}
