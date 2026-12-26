//! Consensus v2 in the node (security review 2026-11, C1 / C2 / H1 / H3): four in-process
//! validators exchange `ConsensusMsgV2` messages by hand.
//!
//! * a block commits only with a commit certificate, and every validator appends the same block;
//! * a view change after an offline leader still commits, with an empty block if need be;
//! * block-sync imports a block only together with a commit certificate that verifies against the
//!   importer's validator set; a block alone, a forged certificate or a certificate for another
//!   block are refused.

use std::collections::HashMap;
use std::time::Duration;

use boing_node::block_validation::BlockValidationError;
use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_node::persistence::Persistence;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, Block, ConsensusMsgV2, QuorumCert,
    SignedTransaction, Transaction, TransactionPayload, VotePhase, VoteV2,
};
use ed25519_dalek::SigningKey;

const FUNDS: u128 = 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING;
const CHAIN: u64 = 4242;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i + 11; 32])
}

fn id(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn validator(keys: &[SigningKey], local: usize, genesis: &Block, user: AccountId) -> BoingNode {
    let validators: Vec<AccountId> = keys.iter().map(id).collect();
    let mut consensus = boing_consensus::ConsensusEngine::new(validators.clone());
    let _ = consensus.propose_and_commit(genesis.clone());
    consensus.sync_round(1);
    let mut state = boing_state::StateStore::new();
    for a in validators.iter().copied().chain(std::iter::once(user)) {
        state.insert(Account {
            id: a,
            state: AccountState {
                balance: FUNDS,
                ..Default::default()
            },
        });
    }
    let native_aggregates = state.compute_native_aggregates();
    let mut n = BoingNode {
        chain: ChainState::from_genesis(genesis.clone()),
        consensus,
        state,
        executor: boing_execution::BlockExecutor::new(),
        producer: boing_node::block_producer::BlockProducer::new(validators[local])
            .with_max_txs(100),
        vm: boing_execution::Vm::new(),
        scheduler: boing_execution::TransactionScheduler::new(),
        mempool: boing_node::mempool::Mempool::new(),
        p2p: boing_p2p::P2pNode::default(),
        dapp_registry: boing_node::dapp_registry::DappRegistry::new(),
        intent_pool: boing_node::intent_pool::IntentPool::new(),
        qa_pool: boing_node::node::pending_qa_pool_default(),
        persistence: None,
        receipts: HashMap::new(),
        native_aggregates,
        head_broadcast: None,
        validator_signing_key: Some(keys[local].clone()),
        pending_commit: None,
        early_votes: HashMap::new(),
        stake_validator_set: None,
        slashed_equivocations: HashMap::new(),
        observed_votes: HashMap::new(),
        slash_registry: boing_governance::SlashRegistry::new(),
        governance: boing_governance::Governance::default(),
        liveness_miss_streak: HashMap::new(),
        leader_wait_started: None,
        open_validator_params: None,
        anchor_fallback_timeout: boing_node::node::DEFAULT_ANCHOR_FALLBACK_TIMEOUT,
        anchor_fallback_wait: None,
        last_local_vote_round: None,
        pending_since: None,
        proposal_timeout: boing_node::node::DEFAULT_PROPOSAL_TIMEOUT,
        media_blob_store: None,
        bls_dual_key_registry: boing_primitives::BlsDualKeyRegistry::new(),
        account_tx_cache_key: boing_node::account_tx_index::alloc_cache_key(),
        v2: Default::default(),
    };
    n.enable_consensus_v2(1, CHAIN);
    n.capture_consensus_v2_outbox();
    n
}

fn transfer(k: &SigningKey, nonce: u64) -> SignedTransaction {
    let sender = id(k);
    let to = AccountId([0xee; 32]);
    SignedTransaction::new(
        Transaction {
            nonce,
            sender,
            payload: TransactionPayload::Transfer { to, amount: 1 },
            access_list: AccessList::new(vec![sender, to], vec![sender, to]),
        },
        k,
    )
}

struct Net {
    nodes: Vec<BoingNode>,
    /// Nodes that receive nothing (partitioned / offline).
    down: Vec<bool>,
}

impl Net {
    fn new(n: u8, persist_dir: Option<&std::path::Path>) -> (Self, SigningKey) {
        let keys: Vec<SigningKey> = (0..n).map(key).collect();
        let user = key(99);
        let genesis = ChainState::genesis(id(&keys[0]));
        let nodes = (0..n as usize)
            .map(|i| {
                let mut v = validator(&keys, i, &genesis, id(&user));
                if let Some(d) = persist_dir {
                    v.persistence = Some(Persistence::new(d.join(format!("n{i}"))));
                }
                v
            })
            .collect();
        (
            Self {
                nodes,
                down: vec![false; n as usize],
            },
            user,
        )
    }

    fn leader(&self, height: u64, view: u64) -> usize {
        use boing_consensus::BftMembership;
        let m = self.nodes[0].consensus.v2_membership();
        let l = m.leader(height, view);
        self.nodes
            .iter()
            .position(|n| n.producer.proposer() == l)
            .unwrap()
    }

    /// Deliver every outgoing message to every other live node until the network is quiet.
    fn flood(&mut self) {
        for _ in 0..64 {
            let mut msgs: Vec<(usize, ConsensusMsgV2)> = Vec::new();
            for (i, n) in self.nodes.iter_mut().enumerate() {
                if !self.down[i] {
                    msgs.extend(n.take_consensus_v2_outbox().into_iter().map(|m| (i, m)));
                } else {
                    n.take_consensus_v2_outbox();
                }
            }
            if msgs.is_empty() {
                return;
            }
            for (from, m) in msgs {
                for (i, n) in self.nodes.iter_mut().enumerate() {
                    if i != from && !self.down[i] {
                        n.on_consensus_v2_message(m.clone());
                    }
                }
            }
        }
        panic!("network did not quiesce");
    }

    fn submit_everywhere(&mut self, tx: &SignedTransaction) {
        for n in &mut self.nodes {
            n.submit_transaction(tx.clone()).expect("tx admitted");
        }
    }
}

#[test]
fn four_validators_commit_with_certificate() {
    let (mut net, user) = Net::new(4, None);
    for height in 1..=3u64 {
        net.submit_everywhere(&transfer(&user, height - 1));
        let l = net.leader(height, 0);
        assert!(net.nodes[l].consensus_v2_tick().is_none(), "needs votes");
        net.flood();
        let tip = net.nodes[0].chain.latest_hash();
        for n in &net.nodes {
            assert_eq!(n.chain.height(), height);
            assert_eq!(n.chain.latest_hash(), tip);
            assert!(
                n.mempool.is_empty(),
                "committed tx pruned from every mempool"
            );
        }
    }
}

#[test]
fn offline_leader_view_change_commits() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l0 = net.leader(1, 0);
    net.down[l0] = true;
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    // Ticks: first arms the timer, second fires the timeout; the view-1 leader then proposes.
    for _ in 0..4 {
        for i in 0..4 {
            if !net.down[i] {
                net.nodes[i].consensus_v2_tick();
            }
        }
        net.flood();
    }
    let live: Vec<usize> = (0..4).filter(|&i| i != l0).collect();
    let tip = net.nodes[live[0]].chain.latest_hash();
    for &i in &live {
        assert_eq!(net.nodes[i].chain.height(), 1, "node {i}");
        assert_eq!(net.nodes[i].chain.latest_hash(), tip);
    }
    assert_eq!(net.nodes[l0].chain.height(), 0);
}

#[test]
fn sync_requires_a_valid_commit_certificate() {
    let dir = std::env::temp_dir().join(format!("boing-v2-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    // Node 3 is partitioned while the others commit height 1.
    let lag = 3;
    net.down[lag] = true;
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    assert_ne!(l, lag);
    net.nodes[l].consensus_v2_tick();
    net.flood();
    assert_eq!(net.nodes[0].chain.height(), 1);
    let block = net.nodes[0].chain.get_block_by_height(1).unwrap();
    let cert = net.nodes[0].commit_cert(1).expect("certificate persisted");
    assert_eq!(cert.phase, VotePhase::Commit);
    assert_eq!(cert.block_hash, block.hash());

    let lagging = &mut net.nodes[lag];
    // The legacy catch-up path refuses v2 heights outright.
    assert!(matches!(
        lagging.import_network_block_catchup(&block),
        Err(BlockValidationError::MissingCommitCert)
    ));
    // A block alone is held, not imported.
    assert_eq!(lagging.on_synced_block_v2(block.clone()).unwrap(), None);
    assert_eq!(lagging.chain.height(), 0);
    // A certificate signed by keys outside the validator set is refused.
    let outsiders: Vec<SigningKey> = (50..54).map(key).collect();
    let votes: Vec<VoteV2> = outsiders
        .iter()
        .map(|k| VoteV2::sign(CHAIN, 1, 0, VotePhase::Commit, block.hash(), k))
        .collect();
    let forged = QuorumCert::from_votes(votes.iter()).unwrap();
    assert!(lagging.on_synced_commit_cert(forged).is_err());
    assert_eq!(lagging.chain.height(), 0);
    // A genuine certificate for a different block is refused too.
    let mut other = cert.clone();
    other.block_hash = boing_primitives::Hash([7; 32]);
    assert!(lagging.on_synced_commit_cert(other).is_err());
    assert_eq!(lagging.chain.height(), 0);
    // The real certificate imports the held block (re-delivered after the mismatch cleared it).
    assert_eq!(lagging.on_synced_block_v2(block.clone()).unwrap(), None);
    assert_eq!(lagging.on_synced_commit_cert(cert).unwrap(), Some(1));
    assert_eq!(lagging.chain.latest_hash(), block.hash());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_paths_are_closed_at_v2_heights() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    // The legacy producer path now runs the v2 tick (no legacy block gossip).
    net.nodes[l].produce_block_if_ready();
    let out = net.nodes[l].take_consensus_v2_outbox();
    let proposal = out
        .iter()
        .find_map(|m| match m {
            ConsensusMsgV2::Proposal(p) => Some(p.block.clone()),
            _ => None,
        })
        .expect("v2 proposal");
    // A bare block on the legacy gossip path is refused.
    let other = (l + 1) % 4;
    assert!(net.nodes[other].handle_network_block(&proposal).is_err());
    // Legacy votes decide nothing.
    let v = boing_primitives::ConsensusVote::sign(1, proposal.hash(), &key(0));
    assert!(net.nodes[other].on_consensus_vote(v).is_none());
}

/// H1 regression: a validator that prepare-voted the view-0 proposal and then votes for a
/// different block in view 1 is honest. Nobody reports it (the legacy `(round, hash)` votes made
/// this valid equivocation evidence, and the node even queued a slash against itself).
#[test]
fn revote_after_view_change_is_not_reported() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l0 = net.leader(1, 0);
    let x = (l0 + 1) % 4;
    net.nodes[l0].consensus_v2_tick();
    // Only `x` sees the view-0 proposal (and votes for it); everything else is lost.
    for m in net.nodes[l0].take_consensus_v2_outbox() {
        net.nodes[x].on_consensus_v2_message(m);
    }
    let x_out = net.nodes[x].take_consensus_v2_outbox();
    assert!(x_out
        .iter()
        .any(|m| matches!(m, ConsensusMsgV2::Vote(v) if v.view == 0)));
    net.down[l0] = true;
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    for _ in 0..4 {
        for i in 0..4 {
            if !net.down[i] {
                net.nodes[i].consensus_v2_tick();
            }
        }
        net.flood();
    }
    for i in (0..4).filter(|&i| i != l0) {
        let n = &net.nodes[i];
        assert_eq!(n.chain.height(), 1, "node {i}");
        assert!(n.mempool.is_empty(), "node {i} queued a report");
        let block = n.chain.get_block_by_height(1).unwrap();
        assert!(!block.transactions.iter().any(|t| matches!(
            t.payload,
            TransactionPayload::ReportEquivocationV2 { .. }
                | TransactionPayload::ReportEquivocation { .. }
        )));
    }
}

/// Public-testnet upgrade path: a running single-validator chain switches to consensus v2 at a
/// scheduled height. Blocks below it stay legacy (no certificate), blocks from it on carry one, and
/// a fresh follower syncs across the boundary: legacy catch-up below, block + certificate above.
#[test]
fn single_validator_switches_to_v2_at_scheduled_height() {
    const FROM: u64 = 4;
    let dir = std::env::temp_dir().join(format!("boing-v2-switch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let keys = vec![key(0)];
    let user = key(99);
    let genesis = ChainState::genesis(id(&keys[0]));
    let mut v = validator(&keys, 0, &genesis, id(&user));
    v.persistence = Some(Persistence::new(dir.join("validator")));
    v.enable_consensus_v2(FROM, CHAIN);
    let mut follower = validator(&keys, 0, &genesis, id(&user));
    follower.validator_signing_key = None;
    follower.enable_consensus_v2(FROM, CHAIN);

    for height in 1..=7u64 {
        v.submit_transaction(transfer(&user, height - 1))
            .expect("tx admitted");
        assert_eq!(v.consensus_v2_active(), height >= FROM, "height {height}");
        // Legacy: one call proposes and (n = 1) commits. v2: the tick proposes, self-votes both
        // phases and commits with a one-vote certificate; a second tick is harmless.
        for _ in 0..3 {
            if v.chain.height() == height {
                break;
            }
            v.produce_block_if_ready();
        }
        assert_eq!(v.chain.height(), height, "validator stuck at {height}");
        assert_eq!(
            v.commit_cert(height).is_some(),
            height >= FROM,
            "cert at {height}"
        );
    }

    for height in 1..=7u64 {
        let block = v.chain.get_block_by_height(height).unwrap();
        if height < FROM {
            follower
                .import_network_block_catchup(&block)
                .unwrap_or_else(|e| panic!("legacy import {height}: {e:?}"));
        } else {
            assert!(matches!(
                follower.import_network_block_catchup(&block),
                Err(BlockValidationError::MissingCommitCert)
            ));
            assert_eq!(follower.on_synced_block_v2(block.clone()).unwrap(), None);
            let cert = v.commit_cert(height).unwrap();
            assert_eq!(follower.on_synced_commit_cert(cert).unwrap(), Some(height));
        }
        assert_eq!(
            follower.chain.latest_hash(),
            block.hash(),
            "height {height}"
        );
    }
    assert_eq!(
        follower.state.state_root(),
        v.state.state_root(),
        "same state after sync"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Node-level soak: four validators run consensus v2 through real block execution while messages
/// are dropped at random, nodes go offline and come back, and lagging nodes catch up through
/// block + certificate sync. Every height must be committed to the same block everywhere (safety)
/// and the network must keep committing once it heals (liveness).
#[test]
fn soak_with_message_loss_and_restarts() {
    use rand::{rngs::StdRng, Rng, SeedableRng};
    let seeds: u64 = if cfg!(debug_assertions) { 3 } else { 12 };
    for seed in 0..seeds {
        let dir = std::env::temp_dir().join(format!("boing-v2-soak-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mut net, user) = Net::new(4, Some(&dir));
        for n in &mut net.nodes {
            n.v2.base_timeout = Duration::ZERO;
        }
        let mut rng = StdRng::seed_from_u64(0xb01_6000 + seed);
        let mut nonce = 0u64;
        for step in 0..400 {
            let healing = step >= 300;
            // Keep the mempools fed so most blocks carry a transaction.
            if rng.gen_bool(0.3) {
                let tx = transfer(&user, nonce);
                let mut ok = false;
                for (i, n) in net.nodes.iter_mut().enumerate() {
                    if !net.down[i] && n.submit_transaction(tx.clone()).is_ok() {
                        ok = true;
                    }
                }
                if ok {
                    nonce += 1;
                }
            }
            // At most one node offline at a time (f = 1); everyone up while healing.
            if healing {
                net.down = vec![false; 4];
            } else if rng.gen_bool(0.05) {
                let i = rng.gen_range(0..4);
                let others_down = (0..4).any(|j| j != i && net.down[j]);
                if net.down[i] || !others_down {
                    net.down[i] = !net.down[i];
                }
            }
            let i = rng.gen_range(0..4);
            if !net.down[i] {
                net.nodes[i].consensus_v2_tick();
            }
            // Deliver this round's messages, each copy dropped with 25% probability (none while healing).
            let mut msgs = Vec::new();
            for (j, n) in net.nodes.iter_mut().enumerate() {
                let out = n.take_consensus_v2_outbox();
                if !net.down[j] {
                    msgs.extend(out.into_iter().map(|m| (j, m)));
                }
            }
            for (from, m) in msgs {
                for j in 0..4 {
                    if j != from && !net.down[j] && (healing || !rng.gen_bool(0.25)) {
                        net.nodes[j].on_consensus_v2_message(m.clone());
                    }
                }
            }
            // Block sync: a live node behind the best live tip fetches block + certificate.
            let best = (0..4)
                .filter(|&j| !net.down[j])
                .max_by_key(|&j| net.nodes[j].chain.height())
                .unwrap();
            let tip = net.nodes[best].chain.height();
            for j in (0..4).filter(|&j| !net.down[j] && j != best) {
                while net.nodes[j].chain.height() < tip {
                    let h = net.nodes[j].chain.height() + 1;
                    let block = net.nodes[best].chain.get_block_by_height(h).unwrap();
                    let cert = net.nodes[best]
                        .commit_cert(h)
                        .expect("cert for committed block");
                    let _ = net.nodes[j].on_synced_block_v2(block);
                    match net.nodes[j].on_synced_commit_cert(cert) {
                        Ok(_) => {}
                        Err(e) => panic!("seed {seed} step {step}: node {j} sync {h}: {e:?}"),
                    }
                    assert_eq!(
                        net.nodes[j].chain.height(),
                        h,
                        "seed {seed}: sync made no progress"
                    );
                }
            }
        }
        // Safety: every committed height has one block across all nodes.
        let top = net.nodes.iter().map(|n| n.chain.height()).max().unwrap();
        assert!(top >= 10, "seed {seed}: only {top} heights committed");
        for h in 1..=top {
            let mut hashes: Vec<_> = net
                .nodes
                .iter()
                .filter_map(|n| n.chain.get_block_by_height(h).map(|b| b.hash()))
                .collect();
            hashes.dedup();
            assert_eq!(hashes.len(), 1, "seed {seed}: fork at height {h}");
        }
        // Liveness after healing: all nodes at the same tip.
        for n in &net.nodes {
            assert_eq!(
                n.chain.height(),
                top,
                "seed {seed}: node behind after healing"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Consensus v2 liveness slashing (decided 2026-12-12: 1% + jail): a validator that stays
/// offline leads views that time out; once five timeout certificates name it as leader, a live
/// validator queues `ReportLivenessV2`, which executes everywhere and burns 1% of its stake.
/// Honest leaders always propose (empty blocks too), so nobody else is reported.
#[test]
fn offline_validator_is_reported_from_timeout_certificates() {
    const STAKE: u128 = 1_000_000;
    let (mut net, user) = Net::new(4, None);
    let validators: Vec<AccountId> = net.nodes[0].consensus.validators().to_vec();
    for n in &mut net.nodes {
        // A real timeout: with liveness reports on, timers always run and idle leaders propose
        // empty blocks after a third of it, so a zero timeout would time out honest leaders.
        n.v2.base_timeout = Duration::from_millis(150);
        n.enable_liveness_slash(1);
        n.enable_liveness_v2_schedule(0, false);
        for v in &validators {
            n.state.get_mut(v).unwrap().stake = STAKE;
        }
    }
    // The validator leading view 0 at height 2 stays offline for the whole run.
    let off = net.leader(2, 0);
    let offender = validators
        .iter()
        .copied()
        .find(|v| net.nodes[off].producer.proposer() == *v)
        .unwrap();
    net.down[off] = true;
    let live: Vec<usize> = (0..4).filter(|&i| i != off).collect();
    let mut nonce = 0u64;
    for height in 1..=28u64 {
        let tx = transfer(&user, nonce);
        nonce += 1;
        for &i in &live {
            net.nodes[i]
                .submit_transaction(tx.clone())
                .expect("tx admitted");
        }
        for _ in 0..200 {
            if live.iter().all(|&i| net.nodes[i].chain.height() >= height) {
                break;
            }
            for &i in &live {
                net.nodes[i].consensus_v2_tick();
            }
            net.flood();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            live.iter().all(|&i| net.nodes[i].chain.height() == height),
            "live nodes stuck at {height}"
        );
    }
    let book = net.nodes[live[0]].state.slash_appeals().list_slashes();
    let liveness: Vec<_> = book
        .iter()
        .filter(|s| matches!(s.reason, boing_state::ConsensusSlashReason::Liveness))
        .collect();
    assert_eq!(liveness.len(), 1, "exactly one report executed: {book:?}");
    assert_eq!(liveness[0].account, offender);
    assert_eq!(liveness[0].amount, STAKE / 100, "1% burned");
    for &i in &live {
        assert_eq!(
            net.nodes[i].state.get(&offender).unwrap().stake,
            STAKE - STAKE / 100
        );
        assert_eq!(
            net.nodes[i].state.state_root(),
            net.nodes[live[0]].state.state_root()
        );
    }
    // Nobody else was reported.
    for v in validators.iter().filter(|v| **v != offender) {
        assert_eq!(net.nodes[live[0]].state.get(v).unwrap().stake, STAKE);
    }
}

/// The framing the audit found (2026-12-12): a view-0 leader with nothing in its mempool used to
/// stay silent, so its view could time out against it. With liveness reports on, an idle leader
/// proposes an empty block after a block time, the chain keeps moving, and nobody is reported.
#[test]
fn idle_leaders_propose_empty_blocks_and_are_not_reported() {
    let (mut net, _user) = Net::new(4, None);
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::from_millis(150);
        n.enable_liveness_slash(1);
        n.enable_liveness_v2_schedule(0, false);
    }
    for _ in 0..400 {
        if net.nodes.iter().all(|n| n.chain.height() >= 8) {
            break;
        }
        for i in 0..4 {
            net.nodes[i].consensus_v2_tick();
        }
        net.flood();
        std::thread::sleep(Duration::from_millis(5));
    }
    for n in &net.nodes {
        assert!(
            n.chain.height() >= 8,
            "idle chain stalled at {}",
            n.chain.height()
        );
        assert!(
            n.state.slash_appeals().list_slashes().is_empty(),
            "no one was reported"
        );
    }
}

/// 2026-12 testnet upgrade: a chain already on consensus v2 crosses the `blobs_root` header height
/// (with the Blake3 opcode switching on at the same block). Blocks below it omit the field, blocks
/// from it carry `blobs_root_of_transactions`, every v2 certificate still verifies, and a fresh
/// follower syncs across the boundary to the same state root.
#[test]
fn v2_chain_crosses_blobs_root_header_height() {
    const V2_FROM: u64 = 2;
    const UPGRADE: u64 = 5;
    let dir = std::env::temp_dir().join(format!("boing-v2-blobs-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let keys = vec![key(0)];
    let user = key(99);
    let genesis = ChainState::genesis(id(&keys[0]));
    let mut v = validator(&keys, 0, &genesis, id(&user));
    v.persistence = Some(Persistence::new(dir.join("validator")));
    v.enable_consensus_v2(V2_FROM, CHAIN);
    v.enable_blobs_root_header(UPGRADE);
    v.enable_blake3_opcode(UPGRADE);
    let mut follower = validator(&keys, 0, &genesis, id(&user));
    follower.validator_signing_key = None;
    follower.enable_consensus_v2(V2_FROM, CHAIN);
    follower.enable_blobs_root_header(UPGRADE);
    follower.enable_blake3_opcode(UPGRADE);

    for height in 1..=8u64 {
        v.submit_transaction(transfer(&user, height - 1))
            .expect("tx admitted");
        for _ in 0..3 {
            if v.chain.height() == height {
                break;
            }
            v.produce_block_if_ready();
        }
        assert_eq!(v.chain.height(), height, "validator stuck at {height}");
        let block = v.chain.get_block_by_height(height).unwrap();
        let expected = (height >= UPGRADE)
            .then(|| boing_primitives::blobs_root_of_transactions(&block.transactions));
        assert_eq!(block.header.blobs_root, expected, "blobs_root at {height}");
        assert_eq!(
            v.commit_cert(height).is_some(),
            height >= V2_FROM,
            "cert at {height}"
        );
    }

    for height in 1..=8u64 {
        let block = v.chain.get_block_by_height(height).unwrap();
        if height < V2_FROM {
            follower
                .import_network_block_catchup(&block)
                .unwrap_or_else(|e| panic!("legacy import {height}: {e:?}"));
        } else {
            assert_eq!(follower.on_synced_block_v2(block.clone()).unwrap(), None);
            let cert = v.commit_cert(height).unwrap();
            assert_eq!(follower.on_synced_commit_cert(cert).unwrap(), Some(height));
        }
        assert_eq!(
            follower.chain.latest_hash(),
            block.hash(),
            "height {height}"
        );
    }
    assert_eq!(follower.state.state_root(), v.state.state_root());

    // A follower that missed the upgrade (no blobs_root gate) must refuse the first upgraded block
    // instead of silently forking.
    let mut stale = validator(&keys, 0, &genesis, id(&user));
    stale.validator_signing_key = None;
    stale.enable_consensus_v2(V2_FROM, CHAIN);
    for height in 1..UPGRADE {
        let block = v.chain.get_block_by_height(height).unwrap();
        if height < V2_FROM {
            stale.import_network_block_catchup(&block).unwrap();
        } else {
            stale.on_synced_block_v2(block).unwrap();
            stale
                .on_synced_commit_cert(v.commit_cert(height).unwrap())
                .unwrap();
        }
    }
    let first = v.chain.get_block_by_height(UPGRADE).unwrap();
    let _ = stale.on_synced_block_v2(first);
    let _ = stale.on_synced_commit_cert(v.commit_cert(UPGRADE).unwrap());
    assert_eq!(
        stale.chain.height(),
        UPGRADE - 1,
        "stale node must not import"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Four validators on consensus v2 commit across the `blobs_root` header height.
#[test]
fn four_validators_cross_blobs_root_header_height() {
    const UPGRADE: u64 = 3;
    let (mut net, user) = Net::new(4, None);
    for n in &mut net.nodes {
        n.enable_blobs_root_header(UPGRADE);
        n.enable_blake3_opcode(UPGRADE);
    }
    for height in 1..=5u64 {
        net.submit_everywhere(&transfer(&user, height - 1));
        let l = net.leader(height, 0);
        let _ = net.nodes[l].consensus_v2_tick();
        net.flood();
        let tip = net.nodes[0].chain.latest_hash();
        for n in &net.nodes {
            assert_eq!(n.chain.height(), height, "height {height}");
            assert_eq!(n.chain.latest_hash(), tip);
        }
        let block = net.nodes[0].chain.get_block_by_height(height).unwrap();
        assert_eq!(block.header.blobs_root.is_some(), height >= UPGRADE);
    }
}

/// The public testnet's shape on 2026-12-12: open validator mode whose only anchor is the keyless
/// bootstrap account. Returns (old anchor node, new-anchor node, user key).
fn keyless_anchor_net(
    tag: &str,
    rotation: Option<(u64, AccountId)>,
    v2_from: u64,
) -> (BoingNode, BoingNode, SigningKey) {
    let dir = std::env::temp_dir().join(format!("boing-anchor-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    const OLD: AccountId = AccountId([1u8; 32]);
    let new_key = key(5);
    let user = key(99);
    let genesis = ChainState::genesis(OLD);
    let params = boing_state::OpenValidatorParams {
        activation_height: 0,
        anchors: vec![OLD],
        epoch_len: 5,
        anchor_rotation: rotation.map(|(from_height, a)| boing_state::AnchorRotation {
            from_height,
            anchors: vec![a],
        }),
        ..Default::default()
    };
    let mk = |local: AccountId, key: Option<SigningKey>, name: &str| {
        let mut n = validator(&[new_key.clone()], 0, &genesis, id(&user));
        n.persistence = Some(Persistence::new(dir.join(name)));
        let mut consensus = boing_consensus::ConsensusEngine::new(vec![OLD]);
        let _ = consensus.propose_and_commit(genesis.clone());
        consensus.sync_round(1);
        n.consensus = consensus;
        n.producer = boing_node::block_producer::BlockProducer::new(local).with_max_txs(100);
        n.validator_signing_key = key;
        n.enable_open_validator_set(params.clone());
        n.enable_consensus_v2(v2_from, CHAIN);
        n
    };
    let old = mk(OLD, None, "old");
    let new = mk(id(&new_key), Some(new_key.clone()), "new");
    (old, new, user)
}

/// Produce the next block on `p` (with one user transfer pending) and hand it to `f` through
/// legacy catch-up or, under v2, block + commit certificate. Returns whether `p` committed.
fn step_and_sync(p: &mut BoingNode, f: &mut BoingNode, user: &SigningKey, nonce: u64) -> bool {
    let h = p.chain.height() + 1;
    let tx = transfer(user, nonce);
    p.submit_transaction(tx.clone()).expect("tx admitted");
    let _ = f.submit_transaction(tx);
    for _ in 0..3 {
        if p.chain.height() == h {
            break;
        }
        p.produce_block_if_ready();
        p.take_consensus_v2_outbox();
    }
    if p.chain.height() != h {
        return false;
    }
    let block = p.chain.get_block_by_height(h).unwrap();
    if p.consensus_v2_active_for(h) {
        assert_eq!(f.on_synced_block_v2(block.clone()).unwrap(), None);
        let cert = p.commit_cert(h).expect("v2 block has a certificate");
        assert_eq!(f.on_synced_commit_cert(cert).unwrap(), Some(h));
    } else {
        f.import_network_block_catchup(&block)
            .unwrap_or_else(|e| panic!("catch-up {h}: {e:?}"));
    }
    assert_eq!(f.chain.latest_hash(), block.hash(), "height {h}");
    true
}

/// Regression for the 2026-12-12 testnet stall: with the keyless bootstrap account as the only
/// anchor, consensus v2 can never commit (the anchor cannot sign).
#[test]
fn keyless_anchor_cannot_commit_under_v2() {
    const V2_FROM: u64 = 8;
    let (mut old, mut new, user) = keyless_anchor_net("keyless", None, V2_FROM);
    for nonce in 0..V2_FROM - 1 {
        assert!(
            step_and_sync(&mut old, &mut new, &user, nonce),
            "legacy {}",
            nonce + 1
        );
    }
    assert!(!step_and_sync(&mut old, &mut new, &user, V2_FROM - 1));
    assert_eq!(
        old.chain.height(),
        V2_FROM - 1,
        "stalls below the v2 height"
    );
}

/// The fix: rotate the anchor set to a keyed validator, then consensus v2 commits with a
/// certificate signed by the new anchor, and the old (keyless) node follows by certificate.
#[test]
fn rotated_keyed_anchor_commits_under_v2() {
    const ROTATE: u64 = 8;
    const V2_FROM: u64 = 12;
    let new_id = id(&key(5));
    let (mut old, mut new, user) = keyless_anchor_net("rotated", Some((ROTATE, new_id)), V2_FROM);
    let mut nonce = 0;
    // Legacy, old anchor proposes.
    while old.chain.height() < ROTATE - 1 {
        assert!(step_and_sync(&mut old, &mut new, &user, nonce));
        nonce += 1;
    }
    // From ROTATE the new anchor proposes (legacy until V2_FROM, then v2 with certificates).
    while new.chain.height() < V2_FROM + 4 {
        assert!(
            step_and_sync(&mut new, &mut old, &user, nonce),
            "new anchor stuck at {}",
            new.chain.height()
        );
        nonce += 1;
    }
    for h in ROTATE..=V2_FROM + 4 {
        let b = new.chain.get_block_by_height(h).unwrap();
        assert_eq!(b.header.proposer, new_id, "height {h}");
        assert_eq!(new.commit_cert(h).is_some(), h >= V2_FROM, "cert at {h}");
    }
    assert_eq!(old.state.state_root(), new.state.state_root());
    assert_eq!(new.consensus.anchors(), &[new_id]);
}

/// A leader that sends many different proposals for one view gets one of them executed and
/// held; the rest are dropped before execution, so later views still have room.
#[test]
fn conflicting_same_view_proposals_are_not_executed() {
    let (mut net, user) = Net::new(4, None);
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    net.nodes[l].consensus_v2_tick();
    let proposal = net.nodes[l]
        .take_consensus_v2_outbox()
        .into_iter()
        .find_map(|m| match m {
            ConsensusMsgV2::Proposal(p) => Some(p),
            _ => None,
        })
        .expect("leader proposes");
    let r = (0..4).find(|&i| i != l).unwrap();
    net.nodes[r].on_consensus_v2_message(ConsensusMsgV2::Proposal(proposal.clone()));
    assert_eq!(net.nodes[r].consensus_v2_candidate_count(), 1);
    let leader_key = key(l as u8);
    for i in 1..=40u64 {
        let mut block = proposal.block.clone();
        block.header.timestamp += i;
        let p = boing_primitives::ProposalV2::sign(CHAIN, 0, block, None, None, &leader_key);
        net.nodes[r].on_consensus_v2_message(ConsensusMsgV2::Proposal(Box::new(p)));
    }
    assert_eq!(
        net.nodes[r].consensus_v2_candidate_count(),
        1,
        "second proposals for the same view must not be executed"
    );
}

/// Every signature a validator broadcasts is in its persisted safety state, also when one batch
/// of engine outputs signs more than once (a timeout that completes a certificate, then this
/// node's own proposal and vote for the next view).
#[test]
fn safety_state_on_disk_covers_every_broadcast_signature() {
    let dir = std::env::temp_dir().join(format!("boing-v2-persist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    net.submit_everywhere(&transfer(&user, 0));
    let l0 = net.leader(1, 0);
    let l1 = net.leader(1, 1);
    assert_ne!(l0, l1);
    net.down[l0] = true;
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    // The two other live validators time out of view 0 first; only l1 hears them.
    let others: Vec<usize> = (0..4).filter(|&i| i != l0 && i != l1).collect();
    let mut timeouts = Vec::new();
    for &i in &others {
        net.nodes[i].consensus_v2_tick();
        net.nodes[i].consensus_v2_tick();
        timeouts.extend(net.nodes[i].take_consensus_v2_outbox());
    }
    assert!(!timeouts.is_empty(), "replicas time out");
    // After every step, what l1 has broadcast so far must be covered by its saved state.
    fn check(n: &BoingNode, step: &str) {
        let live = n.v2.bft.as_ref().unwrap().safety_state().clone();
        let saved = n
            .persistence
            .as_ref()
            .unwrap()
            .load_bft_safety_state()
            .unwrap()
            .unwrap_or_default();
        assert_eq!(
            saved, live,
            "persisted safety state lags the broadcasts after {step}"
        );
    }
    let mut sent = Vec::new();
    for m in timeouts {
        net.nodes[l1].on_consensus_v2_message(m);
        let out = net.nodes[l1].take_consensus_v2_outbox();
        if !out.is_empty() {
            check(&net.nodes[l1], "a peer timeout");
        }
        sent.extend(out);
    }
    for _ in 0..2 {
        net.nodes[l1].consensus_v2_tick();
        let out = net.nodes[l1].take_consensus_v2_outbox();
        if !out.is_empty() {
            check(&net.nodes[l1], "a tick");
        }
        sent.extend(out);
    }
    assert!(
        sent.iter()
            .any(|m| matches!(m, ConsensusMsgV2::Proposal(p) if p.view == 1)),
        "view-1 leader proposed: {sent:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Path of a test node's consensus v2 safety file (`<base>/<CHAIN_DIR>/bft_safety.bin`).
fn safety_file(dir: &std::path::Path, i: usize) -> std::path::PathBuf {
    dir.join(format!("n{i}"))
        .join("chain")
        .join("bft_safety.bin")
}

/// If the safety state cannot be written, the node must not broadcast its own signature: after
/// a restart it would not know it had signed, and could sign a conflicting message.
#[test]
fn unsaved_safety_state_blocks_own_signatures() {
    let dir = std::env::temp_dir().join(format!("boing-v2-nosave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    net.submit_everywhere(&transfer(&user, 0));
    let l = net.leader(1, 0);
    // A non-empty directory where the safety file goes: the atomic rename fails.
    let path = safety_file(&dir, l);
    std::fs::create_dir_all(path.join("blocker")).unwrap();
    assert!(net.nodes[l].consensus_v2_tick().is_none());
    let sent = net.nodes[l].take_consensus_v2_outbox();
    assert!(
        !sent
            .iter()
            .any(|m| matches!(m, ConsensusMsgV2::Proposal(_))),
        "proposal broadcast although its safety state was not saved: {sent:?}"
    );
    // Once the disk works again the node signs normally.
    std::fs::remove_dir_all(&path).unwrap();
    for n in &mut net.nodes {
        n.v2.base_timeout = Duration::ZERO;
    }
    for _ in 0..4 {
        for i in 0..4 {
            net.nodes[i].consensus_v2_tick();
        }
        net.flood();
    }
    assert_eq!(net.nodes[0].chain.height(), 1, "network recovers");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An unreadable safety file is not a blank state: the node follows the chain but does not sign.
#[test]
fn unreadable_safety_state_stops_signing_not_following() {
    let dir = std::env::temp_dir().join(format!("boing-v2-badsafety-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    let l = net.leader(1, 0);
    let bad = (0..4).find(|&i| i != l).unwrap();
    let path = safety_file(&dir, bad);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"\xff\xff not a safety state").unwrap();
    net.submit_everywhere(&transfer(&user, 0));
    assert!(net.nodes[l].consensus_v2_tick().is_none());
    let mut from_bad = Vec::new();
    for _ in 0..64 {
        let mut msgs: Vec<(usize, ConsensusMsgV2)> = Vec::new();
        for (i, n) in net.nodes.iter_mut().enumerate() {
            let out = n.take_consensus_v2_outbox();
            if i == bad {
                from_bad.extend(out.iter().cloned());
            }
            msgs.extend(out.into_iter().map(|m| (i, m)));
        }
        if msgs.is_empty() {
            break;
        }
        for (from, m) in msgs {
            for (i, n) in net.nodes.iter_mut().enumerate() {
                if i != from {
                    n.on_consensus_v2_message(m.clone());
                }
            }
        }
    }
    let bad_id = net.nodes[bad].producer.proposer();
    assert!(
        !from_bad.iter().any(|m| match m {
            ConsensusMsgV2::Vote(v) => v.validator == bad_id,
            ConsensusMsgV2::Proposal(p) => p.proposer == bad_id,
            ConsensusMsgV2::Timeout(t) => t.validator == bad_id,
            _ => false,
        }),
        "node with an unreadable safety file signed: {from_bad:?}"
    );
    // The other three are a quorum; the bad node still follows the committed chain.
    for n in &net.nodes {
        assert_eq!(n.chain.height(), 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A safety state saved for a height above the tip (the commit before it was lost in a crash):
/// the node does not sign below that height, and resumes from the saved state when it gets there.
#[test]
fn safety_state_above_the_tip_is_a_signing_floor() {
    let dir = std::env::temp_dir().join(format!("boing-v2-floor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut net, user) = Net::new(4, Some(&dir));
    let l = net.leader(1, 0);
    let f = (0..4).find(|&i| i != l).unwrap();
    let floor = boing_consensus::BftSafetyState {
        height: 2,
        ..Default::default()
    };
    net.nodes[f]
        .persistence
        .as_ref()
        .unwrap()
        .save_bft_safety_state(&floor)
        .unwrap();
    let f_id = net.nodes[f].producer.proposer();
    let signed_by_f = |m: &ConsensusMsgV2| match m {
        ConsensusMsgV2::Vote(v) => v.validator == f_id,
        ConsensusMsgV2::Proposal(p) => p.proposer == f_id,
        ConsensusMsgV2::Timeout(t) => t.validator == f_id,
        _ => false,
    };
    let run = |net: &mut Net| -> Vec<ConsensusMsgV2> {
        let mut from_f = Vec::new();
        for _ in 0..64 {
            let mut msgs: Vec<(usize, ConsensusMsgV2)> = Vec::new();
            for (i, n) in net.nodes.iter_mut().enumerate() {
                let out = n.take_consensus_v2_outbox();
                if i == f {
                    from_f.extend(out.iter().cloned());
                }
                msgs.extend(out.into_iter().map(|m| (i, m)));
            }
            if msgs.is_empty() {
                break;
            }
            for (from, m) in msgs {
                for (i, n) in net.nodes.iter_mut().enumerate() {
                    if i != from {
                        n.on_consensus_v2_message(m.clone());
                    }
                }
            }
        }
        from_f
    };
    net.submit_everywhere(&transfer(&user, 0));
    assert!(net.nodes[l].consensus_v2_tick().is_none());
    let h1 = run(&mut net);
    assert!(
        !h1.iter().any(signed_by_f),
        "signed below the floor: {h1:?}"
    );
    assert!(net.nodes.iter().all(|n| n.chain.height() == 1));
    net.submit_everywhere(&transfer(&user, 1));
    let l2 = net.leader(2, 0);
    assert!(net.nodes[l2].consensus_v2_tick().is_none());
    let h2 = run(&mut net);
    assert!(
        h2.iter().any(signed_by_f),
        "signs again at the floor height"
    );
    assert!(net.nodes.iter().all(|n| n.chain.height() == 2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Install the gate one replica at a time. All five validators must agree
/// throughout the rollout, then a fresh non-voting replica must replay it.
#[test]
fn rolling_execution_safety_activation_and_certified_replay() {
    // Signature policy is process-wide. Keep this chain separate from legacy fixtures.
    if std::env::var_os("BOING_REHEARSAL_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "rolling_execution_safety_activation_and_certified_replay",
                "--nocapture",
            ])
            .env("BOING_REHEARSAL_CHILD", "1")
            .env("BOING_CHAIN_ID", CHAIN.to_string())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    const GATE: u64 = 6;
    let dir = std::env::temp_dir().join(format!(
        "boing-safety-rehearsal-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let history = |gate| boing_execution::ExecutionHistory {
        chain_id: CHAIN,
        strict_nonce_from: Some(0),
        execution_safety_from: gate,
        ..Default::default()
    };
    let (mut net, user) = Net::new(5, Some(&dir));
    for n in &mut net.nodes {
        n.executor.set_execution_history(Some(history(None)));
    }
    let (mut fresh, _) = Net::new(5, None);
    let replay = &mut fresh.nodes[0];
    replay.validator_signing_key = None;
    replay
        .executor
        .set_execution_history(Some(history(Some(GATE))));
    for h in 1..=GATE + 2 {
        if h < GATE {
            net.nodes[(h - 1) as usize]
                .executor
                .set_execution_history(Some(history(Some(GATE))));
        }
        net.submit_everywhere(&SignedTransaction::new_for_chain(
            transfer(&user, h - 1).tx,
            &user,
            CHAIN,
        ));
        let leader = net.leader(h, 0);
        net.nodes[leader].consensus_v2_tick();
        net.flood();
        let block = net.nodes[0]
            .chain
            .get_block_by_height(h)
            .expect("committed block");
        let cert = net.nodes[0].commit_cert(h).expect("persistent certificate");
        assert_eq!(cert.block_hash, block.hash());
        for n in &net.nodes {
            assert_eq!(n.executor.vm().execution_safety_active(h), h >= GATE);
            assert_eq!(n.chain.height(), h);
            assert_eq!(n.chain.latest_hash(), block.hash());
            assert_eq!(n.state.get(&id(&user)).unwrap().nonce, h);
        }
        assert_eq!(replay.on_synced_block_v2(block.clone()).unwrap(), None);
        assert_eq!(replay.on_synced_commit_cert(cert).unwrap(), Some(h));
        assert_eq!(replay.chain.latest_hash(), block.hash());
        assert_eq!(replay.state.get(&id(&user)).unwrap().nonce, h);
    }
    drop(net);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn testnet_execution_safety_boundary() {
    let history = boing_node::network_preset::boing_testnet_history();
    let mut executor = boing_execution::BlockExecutor::new();
    executor.set_execution_history(Some(history));
    for (height, expected) in [(419_999, false), (420_000, true), (420_001, true)] {
        assert!(executor.strict_nonce_active(height));
        assert_eq!(executor.vm().execution_safety_active(height), expected);
    }
}
