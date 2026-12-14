//! Consensus v2 host: runs the [`boing_consensus::Bft`] engine for the node (security review
//! 2026-11, findings C1 / C2 / H1 / H3).
//!
//! From the activation height (`BOING_CONSENSUS_V2_FROM`, see `network_preset::consensus_v2_from`)
//! the node stops using the legacy single-round path (block gossip + `(round, hash)` votes) and:
//!
//! * executes every v2 proposal **before** handing it to the engine (the engine votes only for
//!   blocks the host found valid), keeping each executed candidate until the height commits;
//! * persists the engine's safety state (`bft_safety.bin`, fsynced) **before** broadcasting
//!   anything the engine signed, so a crash cannot make it sign a conflicting message;
//! * appends a block only with a **commit certificate** (a quorum of commit votes), stores the
//!   certificate next to the block and serves it to syncing peers (`/boing/commit-cert/1`);
//! * imports a synced block only together with a commit certificate that verifies against its own
//!   validator set: block-sync no longer trusts the serving peer;
//! * drives view changes from a per-view timer with exponential backoff;
//! * turns v2 equivocation evidence into a consensus-ordered `ReportEquivocationV2` transaction.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use boing_consensus::{Bft, BftMembership, BftOutput, V2Membership};
use boing_primitives::{
    AccessList, AccountId, Block, ConsensusMsgV2, EquivocationEvidenceV2, Hash, LivenessEvidenceV2,
    QuorumCert, SignedTransaction, TimeoutCert, Transaction, TransactionPayload, VotePhase,
};
use ed25519_dalek::SigningKey;
use tracing::info;

use super::{BoingNode, PendingCommit};
use crate::block_validation::{import_block_v2, BlockValidationError};
use crate::logging;
use crate::mempool::MempoolError;

/// Synced blocks / certificates held while waiting for their partner (heights above the tip).
const SYNC_WINDOW: u64 = 64;
/// Executed candidate blocks kept per height (one per view at most, bounded against spam).
const MAX_EXECUTED_CANDIDATES: usize = 32;
/// Longest view timer (base doubles per view up to this many doublings).
/// With v2 liveness reports on, an idle view-0 leader proposes an empty block after
/// `base_timeout / EMPTY_BLOCK_DIVISOR` (one block time; the timeout is three), well before the
/// replicas' view timers fire.
const EMPTY_BLOCK_DIVISOR: u32 = 3;
const MAX_BACKOFF_DOUBLINGS: u32 = 5;

/// Consensus v2 state held by the node.
pub struct ConsensusV2State {
    /// First height decided by consensus v2 (`None` = legacy consensus only).
    pub from: Option<u64>,
    /// Chain id bound into every v2 signature (0 when the node has none: local dev).
    pub chain_id: u64,
    pub bft: Option<Bft>,
    /// Blocks executed at the current height, by hash (proposals and re-proposals).
    executed: HashMap<Hash, PendingCommit>,
    /// `(height, view, started)` of the current view timer.
    view_timer: Option<(u64, u64, Instant)>,
    /// Base view timeout (doubles per view).
    pub base_timeout: Duration,
    /// Synced blocks waiting for a certificate, by height.
    sync_blocks: BTreeMap<u64, Block>,
    /// Certificates waiting for their block (verified when the block is imported), by height.
    sync_certs: BTreeMap<u64, QuorumCert>,
    /// Block bodies this node needs by hash (a lock or commit for a block it never received).
    wanted_bodies: HashSet<Hash>,
    /// v2 equivocations already reported `(validator, height)`.
    reported: HashSet<(AccountId, u64)>,
    /// Verified timeout certificates by the leader of the view that timed out (liveness evidence).
    missed_views: BTreeMap<AccountId, Vec<TimeoutCert>>,
    /// Highest certificate height already put into a queued liveness report, per validator.
    liveness_reported: HashMap<AccountId, u64>,
    /// Test hook: when set, every broadcast is also recorded here (in-process network tests).
    pub outbox: Option<Vec<ConsensusMsgV2>>,
    /// Safety state found on disk for a height above the chain tip (the commit before it was
    /// lost in a crash). This node may already have signed there, so it does not sign below that
    /// height and restores this state when the engine reaches it.
    sign_floor: Option<boing_consensus::BftSafetyState>,
    /// The safety file exists but could not be read. Signing from a blank state could equivocate,
    /// so this node follows the chain without signing until an operator repairs or removes it.
    safety_unreadable: bool,
}

impl Default for ConsensusV2State {
    fn default() -> Self {
        Self {
            from: None,
            chain_id: 0,
            bft: None,
            executed: HashMap::new(),
            view_timer: None,
            base_timeout: super::DEFAULT_PROPOSAL_TIMEOUT,
            sync_blocks: BTreeMap::new(),
            sync_certs: BTreeMap::new(),
            wanted_bodies: HashSet::new(),
            reported: HashSet::new(),
            missed_views: BTreeMap::new(),
            liveness_reported: HashMap::new(),
            outbox: None,
            sign_floor: None,
            safety_unreadable: false,
        }
    }
}

impl BoingNode {
    /// Turn on consensus v2 from `from` (blocks at heights `>= from` are decided by v2).
    /// `chain_id` is bound into every v2 signature.
    pub fn enable_consensus_v2(&mut self, from: u64, chain_id: u64) {
        self.v2.from = Some(from);
        self.v2.chain_id = chain_id;
        self.executor.set_consensus_v2_from(Some(from));
        self.vm.set_consensus_v2_from(Some(from));
    }

    /// Record outgoing consensus v2 messages (in-process tests drive delivery themselves).
    pub fn capture_consensus_v2_outbox(&mut self) {
        self.v2.outbox = Some(Vec::new());
    }

    pub fn take_consensus_v2_outbox(&mut self) -> Vec<ConsensusMsgV2> {
        self.v2
            .outbox
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Candidate blocks executed and held at the current height (bounded; diagnostics and tests).
    pub fn consensus_v2_candidate_count(&self) -> usize {
        self.v2.executed.len()
    }

    pub fn consensus_v2_from(&self) -> Option<u64> {
        self.v2.from
    }

    /// Whether the block at `height` is decided by consensus v2.
    pub fn consensus_v2_active_for(&self, height: u64) -> bool {
        self.v2.from.is_some_and(|f| height >= f)
    }

    /// Whether the next block is decided by consensus v2.
    pub fn consensus_v2_active(&self) -> bool {
        self.consensus_v2_active_for(self.chain.height().saturating_add(1))
    }

    fn v2_membership(&self) -> V2Membership {
        self.consensus.v2_membership()
    }

    /// Commit certificate of the block at `height` (memory, then disk).
    pub fn commit_cert(&self, height: u64) -> Option<QuorumCert> {
        let p = self.persistence.as_ref()?;
        match p.load_commit_cert(height) {
            Ok(c) => c,
            Err(e) => {
                logging::log_persistence_warn("load_commit_cert", &e);
                None
            }
        }
    }

    /// Make sure the engine runs at the next height; returns outputs of messages buffered for it.
    fn v2_ensure(&mut self) -> Vec<BftOutput> {
        let h = self.chain.height().saturating_add(1);
        let m = self.v2_membership();
        if self.v2.bft.as_ref().is_some_and(|b| b.height() == h) {
            return Vec::new();
        }
        if self.v2.bft.is_none() {
            self.v2_load_safety_floor();
        }
        let key = self.v2_signing_key_for(h);
        // Reached the height of a safety state saved before a crash: resume from it.
        if self.v2.sign_floor.as_ref().is_some_and(|f| f.height == h) {
            let saved = self.v2.sign_floor.take().expect("checked above");
            self.v2.executed.clear();
            self.v2.view_timer = None;
            self.v2.bft = Some(Bft::restore(self.v2.chain_id, h, key, saved));
            return Vec::new();
        }
        match self.v2.bft.as_mut() {
            Some(b) => {
                self.v2.executed.clear();
                self.v2.view_timer = None;
                b.set_key(key);
                b.reset(&m, h)
            }
            None => {
                self.v2.bft = Some(Bft::new(self.v2.chain_id, h, key));
                Vec::new()
            }
        }
    }

    /// Handle a consensus v2 gossip message. Returns the hash of a block this committed, if any.
    pub fn on_consensus_v2_message(&mut self, msg: ConsensusMsgV2) -> Option<Hash> {
        if !self.consensus_v2_active() {
            return None;
        }
        let mut outs = self.v2_ensure();
        outs.extend(self.v2_route(msg));
        self.v2_process(outs)
    }

    fn v2_route(&mut self, msg: ConsensusMsgV2) -> Vec<BftOutput> {
        match &msg {
            ConsensusMsgV2::TimeoutCert(tc) => self.note_timeout_cert(tc),
            ConsensusMsgV2::Proposal(p) => {
                if let Some(tc) = &p.justify {
                    self.note_timeout_cert(tc);
                }
            }
            _ => {}
        }
        let m = self.v2_membership();
        let tip = self.chain.height();
        if let ConsensusMsgV2::Proposal(p) = &msg {
            if p.height() == tip + 1 {
                let Some(bft) = self.v2.bft.as_ref() else {
                    return Vec::new();
                };
                if let Err(e) = bft.precheck_proposal(&m, p) {
                    tracing::debug!("consensus v2: proposal rejected: {e}");
                    return Vec::new();
                }
                // The engine keeps one proposal per view; a different one for a view it already
                // has is dropped there, so never spend execution (or a cache slot) on it.
                if bft
                    .proposal_in_view(p.view)
                    .is_some_and(|h| h != p.block.hash())
                {
                    tracing::debug!("consensus v2: second proposal for view {} dropped", p.view);
                    return Vec::new();
                }
                if self.v2_execute(&p.block).is_err() {
                    return Vec::new();
                }
            }
        }
        let Some(bft) = self.v2.bft.as_mut() else {
            return Vec::new();
        };
        match bft.on_message(&m, msg) {
            Ok(o) => o,
            Err(e) => {
                tracing::trace!("consensus v2: message dropped: {e}");
                Vec::new()
            }
        }
    }

    /// Execute a candidate block on the tip state and keep it for commit.
    fn v2_execute(&mut self, block: &Block) -> Result<(), BlockValidationError> {
        let hash = block.hash();
        if self.v2.executed.contains_key(&hash) {
            return Ok(());
        }
        if self.v2.executed.len() >= MAX_EXECUTED_CANDIDATES {
            // Make room by dropping a candidate the engine can no longer use (not its certified
            // block, not one it voted for, not its current view's proposal), so stale candidates
            // from earlier views cannot keep later views from executing. A dropped body that a
            // certificate later names is fetched again like any missing block.
            let stale = self.v2.bft.as_ref().and_then(|b| {
                self.v2
                    .executed
                    .keys()
                    .find(|h| !b.may_need_block(h))
                    .copied()
            });
            match stale {
                Some(h) => {
                    self.v2.executed.remove(&h);
                }
                None => {
                    return Err(BlockValidationError::ExecutionFailed(
                        "too many candidate blocks at this height".into(),
                    ));
                }
            }
        }
        let (new_state, receipts) = import_block_v2(
            block,
            self.chain.latest_hash(),
            self.chain.height(),
            &self.state,
            &self.consensus,
            &self.executor,
            self.chain.tip_timestamp(),
        )
        .inspect_err(|e| {
            boing_telemetry::component_warn(
                "boing_node::consensus_v2",
                "consensus",
                "proposal_invalid",
                format!("height={} hash={hash:?}: {e}", block.header.height),
            );
        })?;
        self.v2.wanted_bodies.remove(&hash);
        self.v2.executed.insert(
            hash,
            PendingCommit {
                block: block.clone(),
                receipts,
                new_state,
            },
        );
        Ok(())
    }

    /// Read the saved safety state once, at startup. A state for a height above the tip becomes
    /// the signing floor; an unreadable file stops this node signing (fail closed).
    fn v2_load_safety_floor(&mut self) {
        let Some(p) = self.persistence.as_ref() else {
            return;
        };
        let tip_next = self.chain.height().saturating_add(1);
        match p.load_bft_safety_state() {
            Ok(Some(s)) if s.height >= tip_next => self.v2.sign_floor = Some(s),
            Ok(_) => {}
            Err(e) => {
                tracing::error!(
                    "consensus v2: the saved safety state could not be read ({e}); this node \
                     will follow the chain but not sign. Repair or remove the bft safety file \
                     only once you are sure this validator has not signed at the current height."
                );
                self.v2.safety_unreadable = true;
            }
        }
    }

    /// Signing key for height `h`: none while the safety file is unreadable or below a saved
    /// signing floor.
    fn v2_signing_key_for(&self, h: u64) -> Option<SigningKey> {
        if self.v2.safety_unreadable || self.v2.sign_floor.as_ref().is_some_and(|f| f.height > h) {
            return None;
        }
        self.validator_signing_key.clone()
    }

    /// Persist the engine's safety state. `false` when it could not be written: the caller must
    /// not broadcast a message this node signed, or a restart could sign a conflicting one.
    fn v2_persist_safety(&self) -> bool {
        if let (Some(p), Some(b)) = (self.persistence.as_ref(), self.v2.bft.as_ref()) {
            if let Err(e) = p.save_bft_safety_state(b.safety_state()) {
                tracing::error!(
                    "consensus v2: could not save safety state ({e}); not broadcasting this \
                     node's signature"
                );
                return false;
            }
        }
        true
    }

    /// Apply engine outputs (and the outputs they cause) in order.
    fn v2_process(&mut self, outs: Vec<BftOutput>) -> Option<Hash> {
        let mut queue: std::collections::VecDeque<BftOutput> = outs.into();
        let mut committed = None;
        // Safety state as last written in this batch. Any output (a proposal, a re-routed
        // proposal, a timeout) can make the engine sign again, so compare before every broadcast
        // instead of saving only once per batch.
        let mut persisted: Option<boing_consensus::BftSafetyState> = None;
        while let Some(o) = queue.pop_front() {
            match o {
                BftOutput::Broadcast(msg) => {
                    let now = self.v2.bft.as_ref().map(|b| b.safety_state());
                    if now.is_some() && persisted.as_ref() != now {
                        // Persist before broadcasting: the message may carry this node's own
                        // signature, which must survive a restart. If the write fails, drop the
                        // message (a stall is recoverable; an equivocation after restart is not).
                        if !self.v2_persist_safety() {
                            continue;
                        }
                        persisted = now.cloned();
                    }
                    if let ConsensusMsgV2::TimeoutCert(tc) = &msg {
                        self.note_timeout_cert(tc);
                    }
                    if let Some(o) = self.v2.outbox.as_mut() {
                        o.push(msg.clone());
                    }
                    let _ = self.p2p.broadcast_consensus_v2(&msg);
                }
                BftOutput::Commit { block_hash, cert } => {
                    if let Some(h) = self.v2_commit(block_hash, cert) {
                        committed = Some(h);
                        persisted = None;
                        queue.extend(self.v2_ensure());
                    }
                }
                BftOutput::MissingBlock { block_hash, cert } => {
                    self.v2.wanted_bodies.insert(block_hash);
                    self.v2.sync_certs.insert(cert.height, cert);
                }
                BftOutput::Equivocation(ev) => {
                    let _ = self.p2p.broadcast_equivocation_v2(&ev);
                    self.queue_equivocation_v2_report(*ev);
                }
                BftOutput::ProposeNow { reproposal, .. } => {
                    queue.extend(self.v2_propose(reproposal, false));
                }
                BftOutput::ReplayProposal(p) => {
                    queue.extend(self.v2_route(ConsensusMsgV2::Proposal(p)));
                }
            }
        }
        committed
    }

    /// Append the executed block `hash` with its commit certificate.
    fn v2_commit(&mut self, hash: Hash, cert: QuorumCert) -> Option<Hash> {
        let Some(pending) = self.v2.executed.remove(&hash) else {
            self.v2.wanted_bodies.insert(hash);
            self.v2.sync_certs.insert(cert.height, cert);
            return None;
        };
        let height = pending.block.header.height;
        if let Some(p) = self.persistence.as_ref() {
            if let Err(e) = p.save_commit_cert(height, &cert) {
                logging::log_persistence_warn("save_commit_cert", &e);
            }
        }
        let h = self.commit_pending(pending);
        if h == Hash::ZERO {
            return None;
        }
        self.consensus.sync_round(height.saturating_add(1));
        self.v2.sync_blocks.retain(|k, _| *k > height);
        self.v2.sync_certs.retain(|k, _| *k > height);
        info!(
            "consensus v2: committed height={} view={} hash={:?}",
            height, cert.view, h
        );
        Some(h)
    }

    /// Propose at the current view if this node leads it. An empty block is allowed from view 1
    /// on, or in view 0 when `empty_ok` (the liveness-report "always propose" rule).
    fn v2_propose(&mut self, reproposal: Option<Hash>, empty_ok: bool) -> Vec<BftOutput> {
        let m = self.v2_membership();
        let me = self.producer.proposer();
        let Some(bft) = self.v2.bft.as_ref() else {
            return Vec::new();
        };
        let (h, view) = (bft.height(), bft.view());
        if m.leader(h, view) != me || bft.safety_state().proposed.contains(&view) {
            return Vec::new();
        }
        let block = match reproposal.or_else(|| bft.required_reproposal()) {
            Some(hash) => match self.v2.executed.get(&hash) {
                Some(p) => p.block.clone(),
                None => {
                    // Locked on a block this node never received: fetch it, propose next tick.
                    self.v2.wanted_bodies.insert(hash);
                    return Vec::new();
                }
            },
            None => {
                let Some(proposal) = self.producer.build_block(
                    &self.chain,
                    &self.mempool,
                    &mut self.state,
                    &self.executor,
                    &self.consensus,
                    view > 0 || empty_ok,
                ) else {
                    return Vec::new();
                };
                let block = proposal.block.clone();
                self.v2.executed.insert(
                    block.hash(),
                    PendingCommit {
                        block: proposal.block,
                        receipts: proposal.receipts,
                        new_state: proposal.new_state,
                    },
                );
                block
            }
        };
        let bft = self.v2.bft.as_mut().expect("checked above");
        bft.propose(&m, block).unwrap_or_default()
    }

    /// Validator loop tick (every block time): propose when leading, and run the view timer.
    /// Returns the hash of a block committed by this tick, if any.
    /// Whether this node runs the "always propose" rule at `height`: v2 liveness reports are on
    /// there (schedule set, liveness slashing and consensus v2 both active).
    pub fn liveness_v2_always_propose(&self, height: u64) -> bool {
        let vm = self.executor.vm();
        vm.liveness_v2_schedule().is_some()
            && vm.liveness_slash_active(height)
            && self.consensus_v2_active_for(height)
    }

    pub fn consensus_v2_tick(&mut self) -> Option<Hash> {
        if !self.consensus_v2_active() {
            return None;
        }
        self.apply_qa_pool_expirations();
        let mut outs = self.v2_ensure();
        let m = self.v2_membership();
        let me = self.producer.proposer();
        let (h, view, proposed, has_proposal) = {
            let b = self.v2.bft.as_ref()?;
            (
                b.height(),
                b.view(),
                b.safety_state().proposed.contains(&b.view()),
                b.has_proposal_in_current_view(),
            )
        };
        // Where v2 liveness reports run, every view is timed and a view-0 leader proposes even
        // an empty block once a block time has passed, so a view-0 timeout proves the leader
        // didn't propose (decided 2026-12-12; see `boing_primitives::liveness_v2`).
        let always = self.liveness_v2_always_propose(h);
        let now = Instant::now();
        let started = match self.v2.view_timer {
            Some((th, tv, t)) if th == h && tv == view => t,
            _ => {
                self.v2.view_timer = Some((h, view, now));
                now
            }
        };
        let empty_block_due =
            always && now.duration_since(started) >= self.v2.base_timeout / EMPTY_BLOCK_DIVISOR;
        if m.leader(h, view) == me
            && !proposed
            && (view > 0 || !self.mempool.is_empty() || empty_block_due)
        {
            outs.extend(self.v2_propose(None, empty_block_due));
        }
        // View timer: runs while there is something to decide, so an idle chain does not spin
        // through views (unless liveness reports run, see above). After it fires, every further
        // expiry re-sends this node's timeout.
        let busy = always
            || view > 0
            || has_proposal
            || !self.mempool.is_empty()
            || !self.v2.wanted_bodies.is_empty();
        if !busy {
            self.v2.view_timer = Some((h, view, now));
        } else {
            let timeout = self
                .v2
                .base_timeout
                .saturating_mul(1u32 << (view.min(MAX_BACKOFF_DOUBLINGS as u64) as u32));
            if now.duration_since(started) >= timeout {
                self.v2.view_timer = Some((h, view, now));
                if let Some(b) = self.v2.bft.as_mut() {
                    outs.extend(b.on_local_timeout(&m));
                }
            }
        }
        self.v2_process(outs)
    }

    /// Hashes of block bodies this node needs (request them by hash from peers).
    pub fn consensus_v2_wanted_bodies(&self) -> Vec<Hash> {
        self.v2.wanted_bodies.iter().copied().collect()
    }

    /// A block arrived through block-sync. Under v2 it is held until its commit certificate is
    /// known, then imported. Returns the new tip height when anything was imported.
    pub fn on_synced_block_v2(
        &mut self,
        block: Block,
    ) -> Result<Option<u64>, BlockValidationError> {
        let hash = block.hash();
        let tip = self.chain.height();
        let height = block.header.height;
        if self.v2.wanted_bodies.contains(&hash) && height == tip + 1 {
            // A body this node is locked on or saw certified: execute it as a candidate.
            let _ = self.v2_execute(&block);
            let cert = self.v2.sync_certs.get(&height).cloned();
            if let Some(cert) = cert.filter(|c| c.block_hash == hash) {
                let outs = self.v2_commit_with_cert(hash, cert);
                return Ok(outs);
            }
            return Ok(None);
        }
        if height <= tip || height > tip + SYNC_WINDOW {
            return Ok(None);
        }
        self.v2.sync_blocks.insert(height, block);
        self.v2_try_import_synced()
    }

    /// A commit certificate arrived through block-sync.
    pub fn on_synced_commit_cert(
        &mut self,
        cert: QuorumCert,
    ) -> Result<Option<u64>, BlockValidationError> {
        let tip = self.chain.height();
        if cert.chain_id != self.v2.chain_id
            || cert.phase != VotePhase::Commit
            || cert.height <= tip
            || cert.height > tip + SYNC_WINDOW
        {
            return Ok(None);
        }
        self.v2.sync_certs.insert(cert.height, cert);
        self.v2_try_import_synced()
    }

    fn v2_commit_with_cert(&mut self, hash: Hash, cert: QuorumCert) -> Option<u64> {
        if self.v2_verify_cert(&cert).is_err() || cert.block_hash != hash {
            return None;
        }
        self.v2_commit(hash, cert)?;
        let outs = self.v2_ensure();
        self.v2_process(outs);
        Some(self.chain.height())
    }

    /// Check a commit certificate for the next height against this node's validator set.
    fn v2_verify_cert(&self, cert: &QuorumCert) -> Result<(), BlockValidationError> {
        let m = self.v2_membership();
        if cert.chain_id != self.v2.chain_id
            || cert.phase != VotePhase::Commit
            || cert.height != self.chain.height().saturating_add(1)
        {
            return Err(BlockValidationError::InvalidCommitCert(
                "wrong chain, phase or height".into(),
            ));
        }
        cert.verify(m.quorum(), |a| m.counts(a))
            .map_err(|e| BlockValidationError::InvalidCommitCert(e.to_string()))
    }

    /// Import consecutive synced blocks whose certificates are known and valid.
    fn v2_try_import_synced(&mut self) -> Result<Option<u64>, BlockValidationError> {
        let mut imported = None;
        loop {
            let next = self.chain.height().saturating_add(1);
            if !self.consensus_v2_active_for(next) {
                break;
            }
            let (Some(block), Some(cert)) = (
                self.v2.sync_blocks.get(&next).cloned(),
                self.v2.sync_certs.get(&next).cloned(),
            ) else {
                break;
            };
            let hash = block.hash();
            if cert.block_hash != hash {
                // One of the two is wrong; drop both and let sync fetch again.
                self.v2.sync_blocks.remove(&next);
                self.v2.sync_certs.remove(&next);
                return Err(BlockValidationError::InvalidCommitCert(
                    "certificate is for another block".into(),
                ));
            }
            if let Err(e) = self.v2_verify_cert(&cert) {
                self.v2.sync_certs.remove(&next);
                return Err(e);
            }
            self.v2_ensure();
            if let Err(e) = self.v2_execute(&block) {
                self.v2.sync_blocks.remove(&next);
                return Err(e);
            }
            if self.v2_commit(hash, cert).is_none() {
                break;
            }
            imported = Some(next);
        }
        if imported.is_some() {
            let outs = self.v2_ensure();
            self.v2_process(outs);
        }
        Ok(imported)
    }

    /// Keep a verified timeout certificate as liveness evidence against the leader of its view,
    /// and queue a `ReportLivenessV2` once that leader has enough timed-out views (only when v2
    /// liveness reports are on). Certificates older than the report window are dropped.
    pub fn note_timeout_cert(&mut self, tc: &TimeoutCert) {
        let next = self.chain.height().saturating_add(1);
        if self.executor.vm().liveness_v2_schedule().is_none() {
            return;
        }
        if !self.executor.vm().liveness_slash_active(next) || !self.consensus_v2_active_for(next) {
            return;
        }
        // A certificate for the height being decided arrives before that height commits.
        if tc.chain_id != self.v2.chain_id || tc.height > next {
            return;
        }
        let m = self.v2_membership();
        if tc.verify(m.quorum(), |v| m.counts(v)).is_err() {
            return;
        }
        let leader = m.leader(tc.height, tc.view);
        let window = boing_primitives::LIVENESS_V2_WINDOW_BLOCKS;
        let floor = next.saturating_sub(window);
        let list = self.v2.missed_views.entry(leader).or_default();
        if list
            .iter()
            .any(|c| c.height == tc.height && c.view == tc.view)
        {
            return;
        }
        list.push(tc.clone());
        list.sort_by_key(|c| (c.height, c.view));
        list.retain(|c| c.height >= floor);
        self.maybe_queue_liveness_v2_report(leader);
    }

    /// Build and queue a `ReportLivenessV2` against `offender` from kept certificates: the oldest
    /// usable ones above its last liveness slash (or last queued report), all in the next block's
    /// stake-set epoch. Returns true when a report was queued.
    pub fn maybe_queue_liveness_v2_report(&mut self, offender: AccountId) -> bool {
        let next = self.chain.height().saturating_add(1);
        let Some(schedule) = self.executor.vm().liveness_v2_schedule() else {
            return false;
        };
        let Some(ref sk) = self.validator_signing_key else {
            return false;
        };
        let sender = AccountId(sk.verifying_key().to_bytes());
        if sender == offender {
            return false;
        }
        let prev = self
            .state
            .slash_appeals()
            .latest_liveness_height(&offender)
            .max(self.v2.liveness_reported.get(&offender).copied());
        let epoch = |h: u64| {
            h.saturating_sub(1)
                .checked_div(schedule.epoch_len)
                .unwrap_or(0)
        };
        let window = boing_primitives::LIVENESS_V2_WINDOW_BLOCKS;
        let certs: Vec<TimeoutCert> = self
            .v2
            .missed_views
            .get(&offender)
            .map(|l| {
                l.iter()
                    .filter(|c| c.height < next)
                    .filter(|c| prev.is_none_or(|p| c.height > p))
                    .filter(|c| epoch(c.height) == epoch(next))
                    .filter(|c| next - c.height <= window)
                    .take(boing_primitives::LIVENESS_V2_REQUIRED_TIMEOUTS)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let evidence = LivenessEvidenceV2 { offender, certs };
        if evidence.check_shape().is_err() {
            return false;
        }
        let up_to = evidence.max_height();
        let chain_nonce = self.state.get(&sender).map(|s| s.nonce).unwrap_or(0);
        let nonce = self.mempool.suggested_next_nonce(sender, chain_nonce);
        let slash_id = self.state.slash_appeals().peek_next_slash_id();
        let escrow = boing_tokenomics::slash_escrow_account(slash_id);
        let tx = Transaction {
            nonce,
            sender,
            payload: TransactionPayload::ReportLivenessV2 { evidence },
            access_list: AccessList::new(
                vec![sender, offender, escrow],
                vec![sender, offender, escrow],
            ),
        };
        // Sign the way this node's own admission policy expects (its configured chain id).
        let policy = self.refresh_tx_sig_policy();
        let signed: SignedTransaction =
            crate::network_preset::sign_for_chain(tx, sk, policy.chain_id);
        match self.mempool.insert_with_policy(signed, policy) {
            Ok(()) | Err(MempoolError::Duplicate) => {
                self.v2.liveness_reported.insert(offender, up_to);
                info!(
                    "consensus v2: liveness report queued validator={} up to height {}",
                    hex::encode(offender.0),
                    up_to
                );
                true
            }
            Err(e) => {
                boing_telemetry::component_warn(
                    "boing_node::consensus_v2",
                    "consensus",
                    "liveness_v2_report_mempool",
                    e,
                );
                false
            }
        }
    }

    /// Queue a consensus-ordered `ReportEquivocationV2` for the next block (deduped per
    /// `(validator, height)`). Returns true when newly queued.
    pub fn queue_equivocation_v2_report(&mut self, ev: EquivocationEvidenceV2) -> bool {
        let next = self.chain.height().saturating_add(1);
        if !self.executor.vm().equivocation_slash_active(next)
            || !self.consensus_v2_active_for(next)
            || ev.verify().is_err()
            || ev.chain_id() != self.v2.chain_id
        {
            return false;
        }
        let offender = ev.validator();
        let height = ev.height();
        if !self.v2.reported.insert((offender, height)) {
            return false;
        }
        if self
            .state
            .slash_appeals()
            .find_equivocation_at_round(&offender, height)
            .is_some()
        {
            return false;
        }
        let Some(ref sk) = self.validator_signing_key else {
            return true;
        };
        let sender = AccountId(sk.verifying_key().to_bytes());
        let chain_nonce = self.state.get(&sender).map(|s| s.nonce).unwrap_or(0);
        let nonce = self.mempool.suggested_next_nonce(sender, chain_nonce);
        let slash_id = self.state.slash_appeals().peek_next_slash_id();
        let escrow = boing_tokenomics::slash_escrow_account(slash_id);
        let tx = Transaction {
            nonce,
            sender,
            payload: TransactionPayload::ReportEquivocationV2 { evidence: ev },
            access_list: AccessList::new(
                vec![sender, offender, escrow],
                vec![sender, offender, escrow],
            ),
        };
        let chain_id = (self.v2.chain_id != 0).then_some(self.v2.chain_id);
        let signed: SignedTransaction = crate::network_preset::sign_for_chain(tx, sk, chain_id);
        let policy = self.refresh_tx_sig_policy();
        match self.mempool.insert_with_policy(signed, policy) {
            Ok(()) | Err(MempoolError::Duplicate) => {
                info!(
                    "consensus v2: equivocation report queued validator={} height={}",
                    hex::encode(offender.0),
                    height
                );
                true
            }
            Err(e) => {
                self.v2.reported.remove(&(offender, height));
                boing_telemetry::component_warn(
                    "boing_node::consensus_v2",
                    "consensus",
                    "equivocation_v2_report_mempool",
                    e,
                );
                false
            }
        }
    }
}
