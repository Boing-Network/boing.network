//! Consensus v2: two-phase, view-based BFT with locking (HotStuff-2 / Tendermint style), one
//! decision per height.
//!
//! Security review 2026-11 replaced the single-phase "commit on 2f+1 votes" protocol, which had no
//! lock across views (two quorums at different views of one height could commit different blocks,
//! finding C2), signed votes without the view (honest re-votes after a timeout looked like
//! equivocation, H1), accepted unsigned proposals (H3) and synced blocks without a certificate (C1).
//!
//! # Protocol (per height `h`)
//!
//! 1. **Propose.** The leader of `(h, v)` signs a [`ProposalV2`]. For `v > 0` it carries a
//!    [`TimeoutCert`] for `v - 1`; if that certificate reports a prepare certificate, the proposal
//!    must re-propose that certificate's block (the highest one reported).
//! 2. **Prepare.** A validator prepare-votes at most once per view, and only if the proposal is
//!    safe for its lock: it has no lock, the block is the locked block, or the justification's
//!    highest certificate is at least as recent as the lock.
//! 3. **Lock.** A quorum of prepare votes forms a prepare [`QuorumCert`]; the highest one seen is
//!    the validator's lock (`high_qc`). In the current view (and before timing out of it) the
//!    validator then commit-votes, at most once per view.
//! 4. **Commit.** A quorum of commit votes is the **commit certificate**: the block is final, and
//!    the certificate travels with the block to syncing nodes.
//! 5. **View change.** On a local timeout a validator stops voting in the view and broadcasts a
//!    signed [`TimeoutV2`] carrying its lock. A quorum of timeouts for view `v` is a timeout
//!    certificate: everyone moves to `v + 1` and its leader proposes. Seeing `f + 1` timeouts for a
//!    view at or above one's own makes a validator time out too, so views stay aligned.
//!
//! **Safety sketch.** If `B` commits at `(h, v)`, a quorum signed commit votes, so a quorum is
//! locked on a prepare certificate for `B` at view `v`. Any later timeout certificate contains at
//! least one honest member of that quorum (quorums intersect in more than `f`), which reports a
//! lock at view `>= v`; by induction no prepare certificate for another block exists at a view
//! `>= v`, so the certificate's highest lock names `B` and the next proposal must re-propose `B`.
//! Locked validators refuse anything else. Within a view, honest validators vote once per phase,
//! so two certificates for different blocks at one `(h, v)` cannot both form.
//!
//! The engine is a pure state machine: it validates and signs consensus messages, but never
//! executes blocks. The host executes a proposal's block **before** calling
//! [`Bft::on_proposal`], and applies a block when it receives [`BftOutput::Commit`].

use std::collections::{BTreeMap, HashMap, VecDeque};

use boing_primitives::{
    AccountId, Block, ConsensusMsgV2, EquivocationEvidenceV2, Hash, ProposalV2, QuorumCert,
    TimeoutCert, TimeoutV2, VotePhase, VoteV2,
};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

/// Validator set view the engine needs for one height.
pub trait BftMembership {
    /// May sign consensus messages at all (a member of the validator set).
    fn is_validator(&self, who: &AccountId) -> bool;
    /// Signature counts toward quorums (all validators, or only active anchors in anchor mode).
    fn counts(&self, who: &AccountId) -> bool;
    /// Signatures needed for any certificate.
    fn quorum(&self) -> usize;
    /// Timeouts that prove at least one honest counted member gave up (`f + 1`).
    fn join_threshold(&self) -> usize;
    /// Proposer of `(height, view)`.
    fn leader(&self, height: u64, view: u64) -> AccountId;
}

/// Something the host must do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BftOutput {
    /// Gossip this message to peers.
    Broadcast(ConsensusMsgV2),
    /// `block_hash` is final at the engine's height; `cert` is its commit certificate. The host
    /// appends the block (which it validated before voting) and calls [`Bft::reset`].
    Commit { block_hash: Hash, cert: QuorumCert },
    /// A commit certificate exists for a block this node never received: fetch it with the cert.
    MissingBlock { block_hash: Hash, cert: QuorumCert },
    /// A validator signed two different blocks at one `(height, view, phase)`.
    Equivocation(Box<EquivocationEvidenceV2>),
    /// This node leads `view` and must propose now: re-propose `reproposal` (stored body available
    /// through [`Bft::block`]) or, when `None`, build a fresh block. Pass `justify` back to
    /// [`Bft::propose`].
    ProposeNow {
        view: u64,
        reproposal: Option<Hash>,
        justify: Option<TimeoutCert>,
    },
    /// A proposal buffered before this height began: the host executes its block and passes it to
    /// [`Bft::on_proposal`] (the engine never accepts a block the host has not executed).
    ReplayProposal(Box<ProposalV2>),
}

/// Why a message was not accepted (diagnostics only; dropping is always safe).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BftReject {
    #[error("wrong chain id")]
    WrongChain,
    #[error("message for height {got}, engine at {want}")]
    WrongHeight { got: u64, want: u64 },
    #[error("stale view {got} < {current}")]
    StaleView { got: u64, current: u64 },
    #[error("signer is not a validator")]
    NotValidator,
    #[error("proposer is not the leader of this view")]
    NotLeader,
    #[error("bad signature or certificate: {0}")]
    Invalid(String),
    #[error("proposal justification missing or for the wrong view")]
    BadJustification,
    #[error("proposal must re-propose the highest locked block")]
    MustRepropose,
    #[error("duplicate message")]
    Duplicate,
    #[error("view {got} too far ahead of {current}")]
    FarFutureView { got: u64, current: u64 },
}

/// What a validator must never forget across restarts for its current height (persist before
/// broadcasting anything the engine emits).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BftSafetyState {
    pub height: u64,
    pub view: u64,
    pub high_qc: Option<QuorumCert>,
    /// `(view, phase) -> block hash` this validator signed.
    pub signed: BTreeMap<(u64, VotePhase), Hash>,
    /// Views this validator timed out of (no more votes there).
    pub timed_out: Vec<u64>,
    /// Views this validator proposed in (never two proposals in one view).
    pub proposed: Vec<u64>,
}

/// Cap on buffered messages for the next height (bounded memory under spam).
const MAX_FUTURE_MSGS: usize = 4096;
/// Cap on the encoded bytes of buffered next-height messages (GHSA-rvrw-jpg8-jgx7): the count cap
/// alone allowed 4,096 frames of up to 17 MiB each. Room for a few full-size proposals plus votes.
const MAX_FUTURE_BYTES: u64 = 64 * 1024 * 1024;
/// Cap on distinct `(view, phase, hash)` vote buckets per height. Applies to signers that do not
/// count toward quorum only (GHSA-h6fm-c9fh-gxm5): a counting signer's vote is always admitted, so
/// non-counting spam can never crowd out the votes that form certificates.
const MAX_VOTE_BUCKETS: usize = 4096;
/// Cap on tracked `(view, phase, validator)` first votes per height (non-counting signers only,
/// as above).
const MAX_FIRST_VOTES: usize = 65_536;
/// Votes and timeouts more than this many views ahead of the engine's view are dropped
/// (GHSA-h6fm-c9fh-gxm5). A node that falls further behind catches up through the timeout
/// certificate its peers re-send every view-timer tick ([`Bft::on_timeout_cert`] has no window:
/// a certificate carries a verified quorum).
pub const MAX_VIEW_AHEAD: u64 = 64;

/// Consensus v2 state for one height.
pub struct Bft {
    chain_id: u64,
    key: Option<SigningKey>,
    me: Option<AccountId>,
    safety: BftSafetyState,
    /// Validated block bodies seen at this height.
    blocks: HashMap<Hash, Block>,
    /// Proposal accepted per view.
    proposal_in_view: HashMap<u64, Hash>,
    votes: HashMap<(u64, VotePhase, Hash), BTreeMap<AccountId, VoteV2>>,
    /// First vote seen per `(view, phase, validator)` for equivocation detection.
    first_vote: HashMap<(u64, VotePhase, AccountId), VoteV2>,
    timeouts: HashMap<u64, BTreeMap<AccountId, TimeoutV2>>,
    /// This node's timeout for its current view (re-sent on every timer tick).
    my_timeout: Option<TimeoutV2>,
    /// Proposal accepted in the current view (re-sent on timer ticks).
    current_proposal: Option<ProposalV2>,
    /// Timeout certificate that moved this node into its current view (justifies a proposal).
    entry_tc: Option<TimeoutCert>,
    /// Buffered next-height messages with their encoded size.
    future: VecDeque<(ConsensusMsgV2, u64)>,
    /// Sum of the sizes in `future`.
    future_bytes: u64,
    committed: bool,
}

impl Bft {
    /// Engine for `height` (view 0). `key` = this node's validator key (None for followers).
    pub fn new(chain_id: u64, height: u64, key: Option<SigningKey>) -> Self {
        let me = key
            .as_ref()
            .map(|k| AccountId(k.verifying_key().to_bytes()));
        Self {
            chain_id,
            key,
            me,
            safety: BftSafetyState {
                height,
                ..Default::default()
            },
            blocks: HashMap::new(),
            proposal_in_view: HashMap::new(),
            votes: HashMap::new(),
            first_vote: HashMap::new(),
            timeouts: HashMap::new(),
            my_timeout: None,
            current_proposal: None,
            entry_tc: None,
            future: VecDeque::new(),
            future_bytes: 0,
            committed: false,
        }
    }

    /// Restore persisted safety state (same height only; otherwise starts fresh at `height`).
    pub fn restore(
        chain_id: u64,
        height: u64,
        key: Option<SigningKey>,
        saved: BftSafetyState,
    ) -> Self {
        let mut b = Self::new(chain_id, height, key);
        if saved.height == height {
            b.safety = saved;
        }
        b
    }

    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }
    pub fn height(&self) -> u64 {
        self.safety.height
    }
    pub fn view(&self) -> u64 {
        self.safety.view
    }
    pub fn high_qc(&self) -> Option<&QuorumCert> {
        self.safety.high_qc.as_ref()
    }
    pub fn safety_state(&self) -> &BftSafetyState {
        &self.safety
    }
    pub fn block(&self, hash: &Hash) -> Option<&Block> {
        self.blocks.get(hash)
    }
    /// Whether this node already accepted a proposal in its current view.
    pub fn has_proposal_in_current_view(&self) -> bool {
        self.proposal_in_view.contains_key(&self.safety.view)
    }
    /// Block hash of the proposal this node accepted in `view`, if any (one per view; a second,
    /// different proposal for the same view is always rejected).
    pub fn proposal_in_view(&self, view: u64) -> Option<Hash> {
        self.proposal_in_view.get(&view).copied()
    }
    /// Whether the engine may still need the executed body of `hash` at this height: its highest
    /// certified block, a block it signed a vote for, or the proposal of its current view.
    pub fn may_need_block(&self, hash: &Hash) -> bool {
        self.safety
            .high_qc
            .as_ref()
            .is_some_and(|q| q.block_hash == *hash)
            || self.safety.signed.values().any(|h| h == hash)
            || self.proposal_in_view.get(&self.safety.view) == Some(hash)
    }
    pub fn local_id(&self) -> Option<AccountId> {
        self.me
    }
    pub fn set_key(&mut self, key: Option<SigningKey>) {
        self.me = key
            .as_ref()
            .map(|k| AccountId(k.verifying_key().to_bytes()));
        self.key = key;
    }

    /// Move to `height` (after a commit or a sync), keeping buffered messages for it.
    pub fn reset<M: BftMembership>(&mut self, m: &M, height: u64) -> Vec<BftOutput> {
        let future: Vec<ConsensusMsgV2> = self.future.drain(..).map(|(msg, _)| msg).collect();
        let key = self.key.take();
        *self = Self::new(self.chain_id, height, key);
        let mut out = Vec::new();
        for msg in future {
            if msg.height() == height {
                match msg {
                    ConsensusMsgV2::Proposal(p) => out.push(BftOutput::ReplayProposal(p)),
                    other => out.extend(self.on_message(m, other).unwrap_or_default()),
                }
            } else if msg.height() > height {
                self.buffer(msg);
            }
        }
        out
    }

    fn buffer(&mut self, msg: ConsensusMsgV2) {
        let size = bincode::serialized_size(&msg).unwrap_or(u64::MAX);
        if size > MAX_FUTURE_BYTES {
            return;
        }
        while self.future.len() >= MAX_FUTURE_MSGS
            || self.future_bytes.saturating_add(size) > MAX_FUTURE_BYTES
        {
            let Some((_, dropped)) = self.future.pop_front() else {
                break;
            };
            self.future_bytes = self.future_bytes.saturating_sub(dropped);
        }
        self.future_bytes = self.future_bytes.saturating_add(size);
        self.future.push_back((msg, size));
    }

    /// Cheap checks a next-height message must pass before it may take buffer space
    /// (GHSA-rvrw-jpg8-jgx7): right chain, and signed by a current validator (a timeout
    /// certificate must carry a quorum of them). Signatures on proposals, votes and timeouts were
    /// already checked by the P2P decoder. A member that joins exactly at the next height is
    /// refused here, but its proposal and timeout are re-sent on every view-timer tick.
    fn future_admissible<M: BftMembership>(&self, m: &M, msg: &ConsensusMsgV2) -> bool {
        match msg {
            ConsensusMsgV2::Proposal(p) => {
                p.chain_id == self.chain_id && m.is_validator(&p.proposer)
            }
            ConsensusMsgV2::Vote(v) => v.chain_id == self.chain_id && m.is_validator(&v.validator),
            ConsensusMsgV2::Timeout(t) => {
                t.chain_id == self.chain_id && m.is_validator(&t.validator)
            }
            ConsensusMsgV2::TimeoutCert(tc) => {
                tc.chain_id == self.chain_id && tc.verify(m.quorum(), |a| m.counts(a)).is_ok()
            }
        }
    }

    /// Encoded bytes currently held for future heights (tests and metrics).
    pub fn future_buffered_bytes(&self) -> u64 {
        self.future_bytes
    }

    /// Route any gossip message. A proposal for this height must already be executed by the host
    /// (see [`Bft::on_proposal`]); proposals for the next heights are buffered.
    pub fn on_message<M: BftMembership>(
        &mut self,
        m: &M,
        msg: ConsensusMsgV2,
    ) -> Result<Vec<BftOutput>, BftReject> {
        let h = msg.height();
        if h > self.safety.height && h <= self.safety.height + 2 {
            if !self.future_admissible(m, &msg) {
                return Err(BftReject::NotValidator);
            }
            self.buffer(msg);
            return Ok(Vec::new());
        }
        match msg {
            ConsensusMsgV2::Proposal(p) => self.on_proposal(m, *p),
            ConsensusMsgV2::Vote(v) => self.on_vote(m, v),
            ConsensusMsgV2::Timeout(t) => self.on_timeout(m, *t),
            ConsensusMsgV2::TimeoutCert(tc) => self.on_timeout_cert(m, *tc),
        }
    }

    fn check_view_window(&self, view: u64) -> Result<(), BftReject> {
        if view > self.safety.view.saturating_add(MAX_VIEW_AHEAD) {
            return Err(BftReject::FarFutureView {
                got: view,
                current: self.safety.view,
            });
        }
        Ok(())
    }

    fn check_height(&self, chain_id: u64, height: u64) -> Result<(), BftReject> {
        if chain_id != self.chain_id {
            return Err(BftReject::WrongChain);
        }
        if height != self.safety.height {
            return Err(BftReject::WrongHeight {
                got: height,
                want: self.safety.height,
            });
        }
        Ok(())
    }

    /// Structural, signature and justification checks for a proposal (no state change). The host
    /// calls this before executing the block, so invalid proposals cost no execution.
    pub fn precheck_proposal<M: BftMembership>(
        &self,
        m: &M,
        p: &ProposalV2,
    ) -> Result<(), BftReject> {
        self.check_height(p.chain_id, p.height())?;
        if p.view < self.safety.view {
            return Err(BftReject::StaleView {
                got: p.view,
                current: self.safety.view,
            });
        }
        if !m.is_validator(&p.proposer) {
            return Err(BftReject::NotValidator);
        }
        if m.leader(p.height(), p.view) != p.proposer {
            return Err(BftReject::NotLeader);
        }
        p.verify_signature()
            .map_err(|e| BftReject::Invalid(e.to_string()))?;
        if p.view == 0 {
            if p.justify.is_some() || p.high_qc.is_some() {
                return Err(BftReject::BadJustification);
            }
        } else {
            let tc = p.justify.as_ref().ok_or(BftReject::BadJustification)?;
            if tc.chain_id != self.chain_id || tc.height != p.height() || tc.view + 1 != p.view {
                return Err(BftReject::BadJustification);
            }
            tc.verify(m.quorum(), |a| m.counts(a))
                .map_err(|e| BftReject::Invalid(e.to_string()))?;
            if let Some(q) = &p.high_qc {
                if q.chain_id != self.chain_id
                    || q.height != p.height()
                    || q.phase != VotePhase::Prepare
                    || q.view >= p.view
                {
                    return Err(BftReject::BadJustification);
                }
                q.verify(m.quorum(), |a| m.counts(a))
                    .map_err(|e| BftReject::Invalid(e.to_string()))?;
            }
        }
        // The block must be the highest certified block the leader can prove, when there is one.
        if let Some(qc) = proposal_evidence(m, p) {
            if qc.block_hash != p.block.hash() {
                return Err(BftReject::MustRepropose);
            }
        } else if p.block.header.proposer != p.proposer {
            // Only a forced re-proposal may carry a block someone else built.
            return Err(BftReject::NotLeader);
        }
        Ok(())
    }

    /// Accept a proposal whose block the host has **already executed and found valid**.
    pub fn on_proposal<M: BftMembership>(
        &mut self,
        m: &M,
        p: ProposalV2,
    ) -> Result<Vec<BftOutput>, BftReject> {
        self.precheck_proposal(m, &p)?;
        let hash = p.block.hash();
        let mut out = Vec::new();
        if p.view > self.safety.view {
            // Justified by a timeout certificate for view - 1 (checked above).
            self.enter_view(p.view, p.justify.clone());
        }
        if let Some(prev) = self.proposal_in_view.get(&p.view) {
            if *prev == hash {
                return Err(BftReject::Duplicate);
            }
            // Leader equivocated: keep the first one we accepted.
            return Err(BftReject::Duplicate);
        }
        self.proposal_in_view.insert(p.view, hash);
        if p.view == self.safety.view {
            self.current_proposal = Some(p.clone());
        }
        self.blocks.insert(hash, p.block.clone());
        // Relay so the proposal reaches everyone even if the leader's gossip was partial.
        out.push(BftOutput::Broadcast(ConsensusMsgV2::Proposal(Box::new(
            p.clone(),
        ))));

        let evidence = proposal_evidence(m, &p).cloned();
        let safe = match &self.safety.high_qc {
            None => true,
            Some(lock) => {
                lock.block_hash == hash || evidence.as_ref().is_some_and(|q| q.view >= lock.view)
            }
        };
        // The evidence is a verified prepare certificate: adopt it as our lock if newer.
        if let Some(q) = evidence {
            self.raise_lock(q);
        }
        if safe {
            out.extend(self.cast_vote(m, p.view, VotePhase::Prepare, hash));
        }
        // Certificates may already be complete from early votes.
        out.extend(self.check_certificates(m, p.view, hash));
        Ok(out)
    }

    fn raise_lock(&mut self, qc: QuorumCert) {
        if self
            .safety
            .high_qc
            .as_ref()
            .is_none_or(|cur| qc.view > cur.view)
        {
            self.safety.high_qc = Some(qc);
        }
    }

    fn enter_view(&mut self, view: u64, tc: Option<TimeoutCert>) {
        if view > self.safety.view {
            self.safety.view = view;
            self.entry_tc = tc;
            self.my_timeout = None;
            self.current_proposal = None;
        }
    }

    fn cast_vote<M: BftMembership>(
        &mut self,
        m: &M,
        view: u64,
        phase: VotePhase,
        hash: Hash,
    ) -> Vec<BftOutput> {
        let (Some(key), Some(me)) = (self.key.clone(), self.me) else {
            return Vec::new();
        };
        if !m.is_validator(&me)
            || view != self.safety.view
            || self.safety.timed_out.contains(&view)
            || self.safety.signed.contains_key(&(view, phase))
        {
            return Vec::new();
        }
        self.safety.signed.insert((view, phase), hash);
        let vote = VoteV2::sign(self.chain_id, self.safety.height, view, phase, hash, &key);
        let mut out = vec![BftOutput::Broadcast(ConsensusMsgV2::Vote(vote.clone()))];
        out.extend(self.on_vote(m, vote).unwrap_or_default());
        out
    }

    /// Accept a signed vote.
    pub fn on_vote<M: BftMembership>(
        &mut self,
        m: &M,
        v: VoteV2,
    ) -> Result<Vec<BftOutput>, BftReject> {
        self.check_height(v.chain_id, v.height)?;
        if !m.is_validator(&v.validator) {
            return Err(BftReject::NotValidator);
        }
        self.check_view_window(v.view)?;
        let key = (v.view, v.phase, v.block_hash);
        if self
            .votes
            .get(&key)
            .is_some_and(|b| b.contains_key(&v.validator))
        {
            return Err(BftReject::Duplicate);
        }
        v.verify().map_err(|e| BftReject::Invalid(e.to_string()))?;
        let mut out = Vec::new();
        let counting = m.counts(&v.validator);
        if !counting
            && self.first_vote.len() >= MAX_FIRST_VOTES
            && !self
                .first_vote
                .contains_key(&(v.view, v.phase, v.validator))
        {
            return Ok(out);
        }
        match self.first_vote.get(&(v.view, v.phase, v.validator)) {
            Some(first) if first.block_hash != v.block_hash => {
                if let Ok(ev) = EquivocationEvidenceV2::try_from_votes(first.clone(), v.clone()) {
                    out.push(BftOutput::Equivocation(Box::new(ev)));
                }
                // An equivocator's second vote never counts.
                return Ok(out);
            }
            Some(_) => {}
            None => {
                self.first_vote
                    .insert((v.view, v.phase, v.validator), v.clone());
            }
        }
        if !counting && !self.votes.contains_key(&key) && self.votes.len() >= MAX_VOTE_BUCKETS {
            return Ok(out);
        }
        let (view, hash) = (v.view, v.block_hash);
        self.votes.entry(key).or_default().insert(v.validator, v);
        out.extend(self.check_certificates(m, view, hash));
        Ok(out)
    }

    fn counted(&self, m: &impl BftMembership, view: u64, phase: VotePhase, hash: Hash) -> usize {
        self.votes
            .get(&(view, phase, hash))
            .map(|b| b.keys().filter(|a| m.counts(a)).count())
            .unwrap_or(0)
    }

    fn cert(
        &self,
        m: &impl BftMembership,
        view: u64,
        phase: VotePhase,
        hash: Hash,
    ) -> Option<QuorumCert> {
        let bucket = self.votes.get(&(view, phase, hash))?;
        let votes: Vec<&VoteV2> = bucket.values().filter(|v| m.counts(&v.validator)).collect();
        if votes.len() < m.quorum() {
            return None;
        }
        QuorumCert::from_votes(votes).ok()
    }

    fn check_certificates<M: BftMembership>(
        &mut self,
        m: &M,
        view: u64,
        hash: Hash,
    ) -> Vec<BftOutput> {
        let mut out = Vec::new();
        if self.committed {
            return out;
        }
        if self.counted(m, view, VotePhase::Prepare, hash) >= m.quorum() {
            if let Some(qc) = self.cert(m, view, VotePhase::Prepare, hash) {
                out.extend(self.on_prepare_qc(m, qc));
            }
        }
        if !self.committed && self.counted(m, view, VotePhase::Commit, hash) >= m.quorum() {
            if let Some(cert) = self.cert(m, view, VotePhase::Commit, hash) {
                self.committed = true;
                if self.blocks.contains_key(&hash) {
                    out.push(BftOutput::Commit {
                        block_hash: hash,
                        cert,
                    });
                } else {
                    out.push(BftOutput::MissingBlock {
                        block_hash: hash,
                        cert,
                    });
                }
            }
        }
        out
    }

    /// A verified prepare certificate: raise the lock, and commit-vote if it is for this view.
    fn on_prepare_qc<M: BftMembership>(&mut self, m: &M, qc: QuorumCert) -> Vec<BftOutput> {
        let (view, hash) = (qc.view, qc.block_hash);
        self.raise_lock(qc);
        if view == self.safety.view && self.blocks.contains_key(&hash) {
            return self.cast_vote(m, view, VotePhase::Commit, hash);
        }
        Vec::new()
    }

    /// The host's view timer expired: stop voting in the current view and broadcast a timeout.
    /// Called again on later ticks in the same view, it re-sends this node's timeout, the
    /// certificate that justified the view and the view's proposal, so message loss cannot stall
    /// the view change.
    pub fn on_local_timeout<M: BftMembership>(&mut self, m: &M) -> Vec<BftOutput> {
        let view = self.safety.view;
        if self.committed {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(tc) = self.entry_tc.clone() {
            out.push(BftOutput::Broadcast(ConsensusMsgV2::TimeoutCert(Box::new(
                tc,
            ))));
        }
        if let Some(p) = self.current_proposal.clone() {
            out.push(BftOutput::Broadcast(ConsensusMsgV2::Proposal(Box::new(p))));
        }
        if self.safety.timed_out.contains(&view) {
            if let Some(t) = self.my_timeout.clone() {
                out.push(BftOutput::Broadcast(ConsensusMsgV2::Timeout(Box::new(t))));
            }
            return out;
        }
        self.safety.timed_out.push(view);
        let (Some(key), Some(me)) = (self.key.clone(), self.me) else {
            return out;
        };
        if !m.is_validator(&me) {
            return out;
        }
        let t = TimeoutV2::sign(
            self.chain_id,
            self.safety.height,
            view,
            self.safety.high_qc.clone(),
            &key,
        );
        self.my_timeout = Some(t.clone());
        out.push(BftOutput::Broadcast(ConsensusMsgV2::Timeout(Box::new(
            t.clone(),
        ))));
        out.extend(self.on_timeout(m, t).unwrap_or_default());
        out
    }

    /// Accept a timeout certificate (catch-up after missed timeouts).
    pub fn on_timeout_cert<M: BftMembership>(
        &mut self,
        m: &M,
        tc: TimeoutCert,
    ) -> Result<Vec<BftOutput>, BftReject> {
        self.check_height(tc.chain_id, tc.height)?;
        if tc.view < self.safety.view {
            return Err(BftReject::StaleView {
                got: tc.view,
                current: self.safety.view,
            });
        }
        tc.verify(m.quorum(), |a| m.counts(a))
            .map_err(|e| BftReject::Invalid(e.to_string()))?;
        Ok(self.advance_with_tc(m, tc))
    }

    fn advance_with_tc<M: BftMembership>(&mut self, m: &M, tc: TimeoutCert) -> Vec<BftOutput> {
        let view = tc.view;
        if view < self.safety.view {
            return Vec::new();
        }
        if let Some(q) = tc.max_qc(|a| m.counts(a)).cloned() {
            self.raise_lock(q);
        }
        self.enter_view(view + 1, Some(tc.clone()));
        if self
            .me
            .is_some_and(|me| m.leader(self.safety.height, view + 1) == me)
            && !self.safety.proposed.contains(&(view + 1))
        {
            return vec![BftOutput::ProposeNow {
                view: view + 1,
                reproposal: self.required_reproposal(),
                justify: Some(tc),
            }];
        }
        Vec::new()
    }

    /// Accept a signed timeout.
    pub fn on_timeout<M: BftMembership>(
        &mut self,
        m: &M,
        t: TimeoutV2,
    ) -> Result<Vec<BftOutput>, BftReject> {
        self.check_height(t.chain_id, t.height)?;
        if !m.is_validator(&t.validator) {
            return Err(BftReject::NotValidator);
        }
        if t.view < self.safety.view {
            // Still learn a newer lock from it, so the next leader re-proposes the right block.
            let newer = t.high_qc.as_ref().is_some_and(|q| {
                self.safety
                    .high_qc
                    .as_ref()
                    .is_none_or(|cur| q.view > cur.view)
            });
            if newer
                && t.verify().is_ok()
                && t.high_qc
                    .as_ref()
                    .is_some_and(|q| q.verify(m.quorum(), |a| m.counts(a)).is_ok())
            {
                self.raise_lock(t.high_qc.clone().unwrap());
            }
            return Err(BftReject::StaleView {
                got: t.view,
                current: self.safety.view,
            });
        }
        self.check_view_window(t.view)?;
        if self
            .timeouts
            .get(&t.view)
            .is_some_and(|b| b.contains_key(&t.validator))
        {
            return Err(BftReject::Duplicate);
        }
        t.verify().map_err(|e| BftReject::Invalid(e.to_string()))?;
        if let Some(q) = &t.high_qc {
            q.verify(m.quorum(), |a| m.counts(a))
                .map_err(|e| BftReject::Invalid(e.to_string()))?;
        }
        let mut out = Vec::new();
        // A reported lock is a valid prepare certificate: adopt it if it is newer.
        if let Some(q) = t.high_qc.clone() {
            self.raise_lock(q);
        }
        let view = t.view;
        if !m.counts(&t.validator)
            && self.timeouts.len() >= MAX_VOTE_BUCKETS
            && !self.timeouts.contains_key(&view)
        {
            return Ok(out);
        }
        self.timeouts
            .entry(view)
            .or_default()
            .insert(t.validator, t);
        let counted: Vec<TimeoutV2> = self.timeouts[&view]
            .values()
            .filter(|x| m.counts(&x.validator))
            .cloned()
            .collect();
        // f + 1 timeouts at or above our view: at least one honest member gave up, so join it.
        // Skipping ahead to a higher view is safe: it only stops this node voting in lower views.
        if counted.len() >= m.join_threshold() && !self.safety.timed_out.contains(&view) {
            if view > self.safety.view {
                self.enter_view(view, None);
            }
            out.extend(self.on_local_timeout(m));
            return Ok(out);
        }
        if counted.len() >= m.quorum() && view >= self.safety.view {
            let tc = TimeoutCert {
                chain_id: self.chain_id,
                height: self.safety.height,
                view,
                timeouts: counted,
            };
            out.extend(self.advance_with_tc(m, tc));
        }
        Ok(out)
    }

    /// Timeout certificate that justifies a proposal in the current view (None in view 0).
    pub fn current_justification(&self) -> Option<TimeoutCert> {
        if self.safety.view == 0 {
            None
        } else {
            self.entry_tc.clone()
        }
    }

    /// Hash the current view's leader must re-propose: the block of its highest prepare
    /// certificate (at least as high as its timeout certificate's), from view 1 on.
    pub fn required_reproposal(&self) -> Option<Hash> {
        if self.safety.view == 0 {
            return None;
        }
        self.safety.high_qc.as_ref().map(|q| q.block_hash)
    }

    /// Sign a proposal for the current view (host built and executed `block`). Returns the outputs
    /// of processing it locally (broadcast + own prepare vote). `None` if this node may not
    /// propose here (not leader, already proposed in this view, or missing justification).
    pub fn propose<M: BftMembership>(&mut self, m: &M, block: Block) -> Option<Vec<BftOutput>> {
        let key = self.key.clone()?;
        let me = self.me?;
        let view = self.safety.view;
        if m.leader(self.safety.height, view) != me
            || self.safety.proposed.contains(&view)
            || self.safety.timed_out.contains(&view)
            || block.header.height != self.safety.height
        {
            return None;
        }
        let justify = self.current_justification();
        if view > 0 && justify.is_none() {
            return None;
        }
        match self.required_reproposal() {
            Some(h) if h != block.hash() => return None,
            None if block.header.proposer != me => return None,
            _ => {}
        }
        self.safety.proposed.push(view);
        let high_qc = if view == 0 {
            None
        } else {
            self.safety.high_qc.clone()
        };
        let p = ProposalV2::sign(self.chain_id, view, block, justify, high_qc, &key);
        self.on_proposal(m, p).ok()
    }
}

/// Highest prepare certificate a proposal proves (its timeout certificate's or its own).
fn proposal_evidence<'a, M: BftMembership>(m: &M, p: &'a ProposalV2) -> Option<&'a QuorumCert> {
    let from_tc = p.justify.as_ref().and_then(|tc| tc.max_qc(|a| m.counts(a)));
    match (from_tc, p.high_qc.as_ref()) {
        (Some(a), Some(b)) => Some(if b.view > a.view { b } else { a }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests;
