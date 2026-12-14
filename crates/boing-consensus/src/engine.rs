//! HotStuff-style **single-round quorum commit** consensus engine (wall-clock pacemaker; not certified HotStuff).
//!
//! Phases: Propose → Vote → Commit (when 2f+1 votes).

use std::collections::HashMap;

use tracing::{debug, info};

use boing_primitives::{
    dummy_vrf_output, leader_from_ecvrf_proofs, leader_from_vrf, verify_ecvrf_output, AccountId,
    Block, Hash, VrfOutput,
};

/// Rounds ahead of the local round for which gossiped VRF proofs are kept (see
/// [`ConsensusEngine::vrf_round_in_window`]).
pub const VRF_PROOF_LOOKAHEAD: u64 = 16;

/// How the round leader is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeaderElection {
    /// `validators[round % n]` (default).
    #[default]
    RoundRobin,
    /// Prefer [`leader_from_ecvrf_proofs`] when a full set of verified per-validator ECVRF proofs
    /// for the round is present; otherwise fall back to shared BLAKE3 [`dummy_vrf_output`] so all
    /// nodes stay aligned while proofs are still gossiping.
    Vrf,
}

/// Consensus engine — orchestrates BFT consensus rounds.
pub struct ConsensusEngine {
    /// Validator set (AccountIds). Must have at least 1.
    validators: Vec<AccountId>,
    /// Current round number.
    round: u64,
    /// Pacemaker view within [`Self::round`]. Increments on proposal timeout so a different
    /// validator can propose at the same height (view-change). Reset to 0 on commit / sync.
    view: u64,
    /// Pending block awaiting votes.
    pending_block: Option<Block>,
    /// Votes for pending block: validator → block_hash (to detect equivocation).
    votes: HashMap<AccountId, Hash>,
    /// Leader selection policy.
    leader_election: LeaderElection,
    /// Validators that voted in the most recently committed round (for liveness accounting).
    last_committed_voters: Vec<AccountId>,
    /// Verified ECVRF outputs keyed by round → validator (VRF leader mode).
    vrf_proofs: HashMap<u64, HashMap<AccountId, VrfOutput>>,
    /// Anchor validators (open validator-set mode), sorted. When non-empty:
    /// - the commit quorum is a BFT quorum over **active** anchors only (`floor((a+f_a)/2)+1` of the
    ///   `a` anchors in the current validator set, `f_a = (a-1)/3`), so open validators can never
    ///   stall commits however many are offline;
    /// - if anchors are configured but none remain in the validator set, quorum falls back to the
    ///   classic 2f+1 over all validators (avoids a fabricated quorum of 1 with zero countable votes);
    /// - the designated fallback anchor for a round (`anchors[(round+view) % a]`) may propose in place
    ///   of the scheduled leader (exactly one fallback proposer per height+view, so anchors never compete);
    /// - that fallback proposal supersedes a pending non-anchor proposal at the same height.
    anchors: Vec<AccountId>,
}

impl ConsensusEngine {
    pub fn new(validators: Vec<AccountId>) -> Self {
        assert!(
            !validators.is_empty(),
            "Consensus requires at least 1 validator"
        );
        Self {
            validators,
            round: 0,
            view: 0,
            pending_block: None,
            votes: HashMap::new(),
            leader_election: LeaderElection::RoundRobin,
            last_committed_voters: Vec::new(),
            vrf_proofs: HashMap::new(),
            anchors: Vec::new(),
        }
    }

    /// Configure anchor validators (empty = classic 2f+1 over all validators).
    pub fn set_anchors(&mut self, mut anchors: Vec<AccountId>) {
        anchors.sort();
        anchors.dedup();
        self.anchors = anchors;
        self.votes.clear();
    }

    /// Anchors that are members of the current validator set.
    fn active_anchors(&self) -> Vec<AccountId> {
        self.anchors
            .iter()
            .filter(|a| self.validators.contains(a))
            .copied()
            .collect()
    }

    /// Pacemaker view within the current round/height.
    pub fn view(&self) -> u64 {
        self.view
    }

    /// Round-robin index for `round` at pacemaker `view`.
    fn round_robin_index_at(&self, round: u64, view: u64) -> usize {
        let n = self.validators.len().max(1);
        ((round as usize).wrapping_add(view as usize)) % n
    }

    /// Leader at a specific pacemaker view (does not mutate engine state).
    fn leader_at(&self, round: u64, view: u64) -> AccountId {
        match self.leader_election {
            LeaderElection::RoundRobin => self.validators[self.round_robin_index_at(round, view)],
            LeaderElection::Vrf => {
                // View 0 uses VRF / dummy-VRF; after a timeout, rotate round-robin so progress does
                // not depend on a fresh full ECVRF proof set for the new view.
                if view == 0 {
                    if let Some(map) = self.vrf_proofs.get(&round) {
                        let proofs: Vec<(AccountId, VrfOutput)> =
                            map.iter().map(|(id, v)| (*id, v.clone())).collect();
                        if let Some(leader) =
                            leader_from_ecvrf_proofs(&self.validators, round, &proofs)
                        {
                            return leader;
                        }
                    }
                    let vrf = dummy_vrf_output(round);
                    leader_from_vrf(&self.validators, &vrf).expect("non-empty validator set")
                } else {
                    self.validators[self.round_robin_index_at(round, view)]
                }
            }
        }
    }

    /// Fallback anchor at a specific pacemaker view.
    fn fallback_anchor_at(&self, round: u64, view: u64) -> Option<AccountId> {
        let a = self.active_anchors();
        if a.is_empty() {
            return None;
        }
        Some(a[((round as usize).wrapping_add(view as usize)) % a.len()])
    }

    /// Whether `who` may propose at `round` for the given view.
    fn may_propose_at(&self, round: u64, view: u64, who: &AccountId) -> bool {
        if !self.validators.contains(who) {
            return false;
        }
        self.leader_at(round, view) == *who || self.fallback_anchor_at(round, view) == Some(*who)
    }

    /// Smallest view `>= self.view` at which `who` is an eligible proposer for `round`.
    fn earliest_eligible_view(&self, round: u64, who: &AccountId) -> Option<u64> {
        if !self.validators.contains(who) {
            return None;
        }
        let bound = (self.validators.len().max(1) as u64)
            .saturating_mul(2)
            .max(8);
        for delta in 0..bound {
            let v = self.view.saturating_add(delta);
            if self.may_propose_at(round, v, who) {
                return Some(v);
            }
        }
        None
    }

    /// Whether `who` is an eligible proposer for `round` at **some** pacemaker view (from view 0),
    /// independent of this node's current view. For blocks that are already committed (catch-up
    /// sync): the importer does not know the view the block was decided in, and its own view may
    /// have advanced after a local proposal timeout (audit 2026-12-13).
    pub fn may_propose_in_some_view(&self, round: u64, who: &AccountId) -> bool {
        if !self.validators.contains(who) {
            return false;
        }
        let bound = (self.validators.len().max(1) as u64)
            .saturating_mul(2)
            .max(8);
        (0..bound).any(|v| self.may_propose_at(round, v, who))
    }

    /// The single anchor allowed to propose at `round` when the scheduled leader does not.
    pub fn fallback_anchor(&self, round: u64) -> Option<AccountId> {
        self.fallback_anchor_at(round, self.view)
    }

    pub fn anchors(&self) -> &[AccountId] {
        &self.anchors
    }

    pub fn is_anchor(&self, id: &AccountId) -> bool {
        self.anchors.contains(id)
    }

    /// Whether `who` may propose at `round`: the scheduled leader, or (anchor mode) the round's fallback anchor.
    pub fn may_propose(&self, round: u64, who: &AccountId) -> bool {
        self.may_propose_at(round, self.view, who)
    }

    /// Count of current votes that count toward the quorum.
    ///
    /// Only votes matching the pending block hash count (wrong-hash votes are retained for
    /// equivocation detection). In anchor mode, only votes from anchors still in the set count;
    /// if the anchor list is empty or none remain active, every matching validator vote counts.
    fn counted_votes(&self) -> usize {
        let Some(pending) = &self.pending_block else {
            return 0;
        };
        let want = pending.hash();
        let matching = self.votes.iter().filter(|(_, h)| **h == want);
        let active = self.active_anchors();
        if self.anchors.is_empty() || active.is_empty() {
            matching.count()
        } else {
            matching.filter(|(v, _)| active.contains(v)).count()
        }
    }

    /// Abandon the pending proposal and advance the pacemaker view (proposal timeout / view-change).
    ///
    /// Does not advance [`Self::round`] (height). Callers clear any local pending-commit state and
    /// may re-propose or accept a proposal from the new view's leader.
    pub fn abandon_proposal(&mut self) {
        self.pending_block = None;
        self.votes.clear();
        self.view = self.view.saturating_add(1);
        info!(
            "Consensus: abandoned proposal at round {} → view {}",
            self.round, self.view
        );
    }

    /// Consensus v2 membership snapshot for the next height (see [`V2Membership`]).
    pub fn v2_membership(&self) -> V2Membership {
        let active = self.active_anchors();
        let counting = if active.is_empty() {
            self.validators.clone()
        } else {
            active.clone()
        };
        V2Membership {
            validators: self.validators.clone(),
            anchors: active,
            counting,
            leader_election: self.leader_election,
        }
    }

    /// Create a single-validator engine for local testing.
    pub fn single_validator(validator: AccountId) -> Self {
        Self::new(vec![validator])
    }

    /// Number of validators.
    pub fn num_validators(&self) -> usize {
        self.validators.len()
    }

    /// Validator set (for block import validation).
    pub fn validators(&self) -> &[AccountId] {
        &self.validators
    }

    pub fn leader_election(&self) -> LeaderElection {
        self.leader_election
    }

    pub fn set_leader_election(&mut self, mode: LeaderElection) {
        self.leader_election = mode;
        if mode != LeaderElection::Vrf {
            self.vrf_proofs.clear();
        }
    }

    /// Replace the validator set (e.g. stake-derived epoch refresh).
    ///
    /// Clears any pending proposal/votes so a mid-round set change cannot mix voters.
    /// Caller must ensure `new_validators` is non-empty and that the local node identity
    /// (if any) remains a member when continuing to produce/vote.
    pub fn set_validators(&mut self, new_validators: Vec<AccountId>) {
        assert!(
            !new_validators.is_empty(),
            "Consensus requires at least 1 validator"
        );
        self.validators = new_validators;
        self.pending_block = None;
        self.votes.clear();
        self.view = 0;
        self.last_committed_voters.clear();
        self.vrf_proofs.clear();
    }

    /// Whether a VRF proof for `round` is worth keeping: the previous round, the current one, or
    /// at most [`VRF_PROOF_LOOKAHEAD`] rounds ahead (peers that committed a little earlier already
    /// publish for their next round). Anything else is dropped before any signature check.
    pub fn vrf_round_in_window(&self, round: u64) -> bool {
        round >= self.round.saturating_sub(1)
            && round <= self.round.saturating_add(VRF_PROOF_LOOKAHEAD)
    }

    /// Insert a verified ECVRF proof for VRF leader election. Returns `true` if stored.
    pub fn insert_vrf_proof(&mut self, validator: AccountId, round: u64, vrf: VrfOutput) -> bool {
        if self.leader_election != LeaderElection::Vrf {
            return false;
        }
        if !self.vrf_round_in_window(round) {
            return false;
        }
        if !self.validators.contains(&validator) {
            return false;
        }
        if !verify_ecvrf_output(&validator, round, &vrf) {
            return false;
        }
        self.vrf_proofs
            .entry(round)
            .or_default()
            .insert(validator, vrf);
        // Keep current round and a small lookahead/history window.
        let keep_from = self.round.saturating_sub(1);
        self.vrf_proofs.retain(|r, _| *r >= keep_from);
        true
    }

    /// Whether a full set of ECVRF proofs for `round` is available (all validators).
    pub fn has_full_vrf_proofs(&self, round: u64) -> bool {
        let Some(map) = self.vrf_proofs.get(&round) else {
            return false;
        };
        self.validators.iter().all(|v| map.contains_key(v))
    }

    /// Quorum size: `floor((n + f) / 2) + 1` with `f = (n - 1) / 3`.
    ///
    /// Equals the classic `2f+1` when `n = 3f+1`, but unlike a bare `2f+1` it keeps any two quorums
    /// intersecting in more than `f` members for **every** `n`. With `2f+1`, `n = 2` and `n = 3` had
    /// a quorum of **1** (any single validator could commit a block on its own, so two honest
    /// validators that missed each other's proposal committed conflicting blocks at one height), and
    /// `n = 5` / `n = 6` quorums could overlap only in a single possibly-faulty validator
    /// (n → quorum: 1→1, 2→2, 3→2, 4→3, 5→4, 6→4, 7→5).
    ///
    /// In anchor mode the same formula is applied over the `a` anchors in the set. When anchors are
    /// configured but none are in the current validator set, falls back to all validators —
    /// otherwise `.max(1)` would invent a quorum of 1 while [`Self::counted_votes`] could never
    /// reach it.
    fn quorum(&self) -> usize {
        if self.anchors.is_empty() {
            return bft_quorum(self.validators.len());
        }
        let a = self.active_anchors().len();
        if a == 0 {
            return bft_quorum(self.validators.len());
        }
        bft_quorum(a)
    }

    /// Leader for round `r` at the current pacemaker [`Self::view`].
    pub fn leader(&self, round: u64) -> AccountId {
        self.leader_at(round, self.view)
    }

    /// VRF **output** bytes used for leader election at `round` (Phase 9 DAS LC wiring).
    ///
    /// - [`LeaderElection::Vrf`]: winning ECVRF output when a full verified set is present;
    ///   otherwise [`dummy_vrf_output`]`.output` (same fallback as [`Self::leader`]).
    /// - [`LeaderElection::RoundRobin`]: `None` — LC clients should use height-bound seeds.
    pub fn leader_vrf_output(&self, round: u64) -> Option<[u8; 32]> {
        match self.leader_election {
            LeaderElection::RoundRobin => None,
            LeaderElection::Vrf => {
                if let Some(map) = self.vrf_proofs.get(&round) {
                    let proofs: Vec<(AccountId, VrfOutput)> =
                        map.iter().map(|(id, v)| (*id, v.clone())).collect();
                    if let Some(leader) = leader_from_ecvrf_proofs(&self.validators, round, &proofs)
                    {
                        if let Some((_, vrf)) = proofs.iter().find(|(id, _)| *id == leader) {
                            return Some(vrf.output);
                        }
                    }
                }
                Some(dummy_vrf_output(round).output)
            }
        }
    }

    /// Shared proposal checks for the **current** view: height, eligible proposer, membership.
    fn validate_proposal_current_view(&self, block: &Block) -> Result<(), ConsensusError> {
        if block.header.height != self.round {
            return Err(ConsensusError::InvalidBlock(format!(
                "Block height {} != expected round {}",
                block.header.height, self.round
            )));
        }
        if !self.validators.contains(&block.header.proposer) {
            return Err(ConsensusError::InvalidBlock(
                "Proposer not in validator set".into(),
            ));
        }
        if !self.may_propose(self.round, &block.header.proposer) {
            return Err(ConsensusError::InvalidBlock(format!(
                "Proposer {:?} is not eligible at round {} view {}",
                block.header.proposer, self.round, self.view
            )));
        }
        Ok(())
    }

    fn enter_voting_phase(&mut self, block: Block) {
        self.pending_block = Some(block.clone());
        self.votes.clear();
        info!(
            "Consensus: round {} view {} propose block {}",
            self.round,
            self.view,
            block.hash()
        );
    }

    /// Propose a block. Enters voting phase. Only an eligible proposer for the current view may.
    pub fn propose(&mut self, block: Block) -> Result<(), ConsensusError> {
        self.validate_proposal_current_view(&block)?;
        self.enter_voting_phase(block);
        Ok(())
    }

    /// Accept a proposal from the round leader (follower path).
    ///
    /// Same height / proposer-in-set checks as [`Self::propose`], but also accepts a proposal from a
    /// **later** pacemaker view (view-change): advances [`Self::view`] and replaces any stuck
    /// pending block. Same-view competing proposals are rejected unless an anchor fallback
    /// supersedes a non-anchor leader's proposal.
    pub fn accept_proposal(&mut self, block: Block) -> Result<(), ConsensusError> {
        if block.header.height != self.round {
            return Err(ConsensusError::InvalidBlock(format!(
                "Block height {} != expected round {}",
                block.header.height, self.round
            )));
        }
        if !self.validators.contains(&block.header.proposer) {
            return Err(ConsensusError::InvalidBlock(
                "Proposer not in validator set".into(),
            ));
        }
        let Some(eligible_view) = self.earliest_eligible_view(self.round, &block.header.proposer)
        else {
            return Err(ConsensusError::InvalidBlock(format!(
                "Proposer {:?} is not eligible at round {} (view≥{})",
                block.header.proposer, self.round, self.view
            )));
        };

        // Pacemaker: only follow the *next* view without a local timeout. Jumping further would
        // let any validator who leads a distant view interrupt the current one immediately.
        if eligible_view > self.view.saturating_add(1) {
            return Err(ConsensusError::InvalidBlock(format!(
                "Proposal view {eligible_view} is ahead of local view {} (accept view+1 only)",
                self.view
            )));
        }

        if let Some(pending) = &self.pending_block {
            if pending.hash() == block.hash() {
                if eligible_view > self.view {
                    self.view = eligible_view;
                }
                return Ok(());
            }
            if eligible_view < self.view {
                return Err(ConsensusError::InvalidBlock(
                    "Stale-view proposal while a newer view is pending".into(),
                ));
            }
            if eligible_view == self.view {
                // Same view: only anchor fallback may replace a non-anchor leader's proposal.
                if self.fallback_anchor_at(self.round, self.view) == Some(block.header.proposer)
                    && !self.is_anchor(&pending.header.proposer)
                {
                    self.enter_voting_phase(block);
                    return Ok(());
                }
                return Err(ConsensusError::InvalidBlock(
                    "Different pending block already in voting phase".into(),
                ));
            }
            // eligible_view == self.view + 1: view-change supersede of the stuck proposal.
            self.view = eligible_view;
            self.enter_voting_phase(block);
            return Ok(());
        }

        self.view = eligible_view;
        self.enter_voting_phase(block);
        Ok(())
    }

    /// Pending block awaiting quorum (if any).
    pub fn pending_block(&self) -> Option<&Block> {
        self.pending_block.as_ref()
    }

    /// Current consensus round (equals next block height to propose).
    pub fn round(&self) -> u64 {
        self.round
    }

    /// Quorum size (2f+1). Exposed for tests and operator diagnostics.
    pub fn quorum_size(&self) -> usize {
        self.quorum()
    }

    /// Submit a vote from a validator. Returns Some(block_hash) when committed.
    /// Detects equivocation: validator voting for different blocks in same round.
    ///
    /// Wrong-hash votes are still recorded so a later conflicting vote (any order) raises
    /// [`ConsensusError::Equivocation`]; only votes matching the pending block count toward quorum.
    pub fn vote(
        &mut self,
        block_hash: Hash,
        validator: AccountId,
    ) -> Result<Option<Hash>, ConsensusError> {
        if !self.validators.contains(&validator) {
            return Err(ConsensusError::InvalidBlock(
                "Voter not in validator set".into(),
            ));
        }
        let block = self
            .pending_block
            .as_ref()
            .ok_or_else(|| ConsensusError::InvalidBlock("No pending block to vote on".into()))?;
        let pending_hash = block.hash();
        if let Some(prev) = self.votes.get(&validator) {
            if *prev != block_hash {
                boing_telemetry::component_warn(
                    "boing_consensus::engine",
                    "consensus",
                    "equivocation",
                    format!("validator={validator:?} round={}", self.round),
                );
                return Err(ConsensusError::Equivocation {
                    validator,
                    round: self.round,
                });
            }
            // Idempotent re-gossip of the same vote.
            return Ok(None);
        }
        self.votes.insert(validator, block_hash);
        if pending_hash != block_hash {
            return Err(ConsensusError::InvalidBlock(
                "Vote for wrong block hash".into(),
            ));
        }

        debug!(
            "Consensus: vote from {:?}, {}/{}",
            validator,
            self.counted_votes(),
            self.quorum()
        );

        if self.counted_votes() >= self.quorum() {
            let h = pending_hash;
            info!(
                "Consensus: committed block {} at round {} view {}",
                h, self.round, self.view
            );
            self.last_committed_voters = self
                .votes
                .iter()
                .filter(|(_, vh)| **vh == h)
                .map(|(v, _)| *v)
                .collect();
            self.round += 1;
            self.view = 0;
            self.pending_block = None;
            self.votes.clear();
            return Ok(Some(h));
        }
        Ok(None)
    }

    /// Validators that cast a vote in the last round that reached quorum (empty if none yet).
    pub fn last_committed_voters(&self) -> &[AccountId] {
        &self.last_committed_voters
    }

    /// Align consensus `round` with the next block to propose.
    ///
    /// [`Self::propose`] requires `block.header.height == self.round`. After the chain tip is at height
    /// `H`, the next block has height `H + 1`, so pass **`H + 1`** (e.g. `chain.height() + 1` after load
    /// or `block.header.height + 1` right after appending that block).
    pub fn sync_round(&mut self, next_block_height: u64) {
        self.round = next_block_height;
        self.view = 0;
        self.pending_block = None;
        self.votes.clear();
        // Catch-up / sync does not preserve live vote sets — clear so liveness is not inferred.
        self.last_committed_voters.clear();
    }

    /// Propose and immediately collect votes from all validators (for single-process testing).
    pub fn propose_and_commit(&mut self, block: Block) -> Result<Hash, ConsensusError> {
        self.propose(block.clone())?;
        let block_hash = block.hash();
        for v in &self.validators.clone() {
            if let Ok(Some(h)) = self.vote(block_hash, *v) {
                return Ok(h);
            }
        }
        Err(ConsensusError::InsufficientVotes)
    }
}

/// Intersecting BFT quorum over `n` members: `floor((n + f) / 2) + 1`, `f = (n - 1) / 3`.
///
/// Guarantees `2·q − n > f` (two quorums share at least one honest member) and `q ≤ n − f` (the
/// honest members alone can still form a quorum) for every `n ≥ 1`.
pub fn bft_quorum(n: usize) -> usize {
    let n = n.max(1);
    let f = (n - 1) / 3;
    (n + f) / 2 + 1
}

impl Default for ConsensusEngine {
    fn default() -> Self {
        let default_validator = AccountId([1u8; 32]);
        Self::single_validator(default_validator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{Block, BlockHeader};

    fn mk_block(height: u64, proposer: AccountId, parent: Hash) -> Block {
        Block {
            header: BlockHeader {
                parent_hash: parent,
                height,
                timestamp: 0,
                proposer,
                tx_root: Hash::ZERO,
                receipts_root: Hash::ZERO,
                state_root: Hash::ZERO,
                blobs_root: None,
            },
            transactions: vec![],
            signatures: vec![],
            priority_tips: vec![],
            gas_limits: Vec::new(),
        }
    }

    #[test]
    fn test_propose_and_commit_single_validator() {
        let v = AccountId::from_bytes([1u8; 32]);
        let mut engine = ConsensusEngine::single_validator(v);
        let block = mk_block(0, v, Hash::ZERO);
        let h = engine.propose_and_commit(block.clone()).unwrap();
        assert_eq!(h, block.hash());
    }

    #[test]
    fn test_equivocation_detected() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let validators = vec![v1, v2, v3, v4];
        let mut engine = ConsensusEngine::new(validators);
        let block_a = mk_block(0, v1, Hash::ZERO);
        let block_b = mk_block(0, v1, Hash([1u8; 32])); // different parent -> different hash
        engine.propose(block_a.clone()).unwrap();
        let hash_a = block_a.hash();
        engine.vote(hash_a, v1).unwrap();
        let result = engine.vote(block_b.hash(), v1); // v1 votes for different block
        assert!(matches!(result, Err(ConsensusError::Equivocation { .. })));
    }

    /// Wrong-hash vote first must still be retained so a later correct vote is slashable.
    #[test]
    fn test_equivocation_detected_wrong_hash_first() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let mut engine = ConsensusEngine::new(vec![v1, v2, v3, v4]);
        let block_a = mk_block(0, v1, Hash::ZERO);
        let wrong = Hash([9u8; 32]);
        engine.propose(block_a.clone()).unwrap();
        assert!(matches!(
            engine.vote(wrong, v2),
            Err(ConsensusError::InvalidBlock(_))
        ));
        let result = engine.vote(block_a.hash(), v2);
        assert!(matches!(result, Err(ConsensusError::Equivocation { .. })));
        assert_eq!(engine.counted_votes(), 0, "wrong-hash vote must not count");
    }

    #[test]
    fn test_leader_rotation() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let validators = vec![v1, v2, v3];
        let engine = ConsensusEngine::new(validators);
        assert_eq!(engine.leader(0), v1);
        assert_eq!(engine.leader(1), v2);
        assert_eq!(engine.leader(2), v3);
        assert_eq!(engine.leader(3), v1);
    }

    #[test]
    fn test_only_leader_can_propose() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let validators = vec![v1, v2];
        let mut engine = ConsensusEngine::new(validators);
        let block = mk_block(0, v2, Hash::ZERO); // v2 proposes but v1 is leader for round 0
        let result = engine.propose(block);
        assert!(matches!(result, Err(ConsensusError::InvalidBlock(_))));
    }

    #[test]
    fn test_propose_then_vote_commits() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let validators = vec![v1, v2, v3, v4]; // n=4, f=1, quorum=3
        let mut engine = ConsensusEngine::new(validators);
        let block = mk_block(0, v1, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        let block_hash = block.hash();
        assert!(engine.vote(block_hash, v1).unwrap().is_none());
        assert!(engine.vote(block_hash, v2).unwrap().is_none());
        let committed = engine.vote(block_hash, v3).unwrap();
        assert_eq!(committed, Some(block_hash));
    }

    /// Simulate 4 nodes, 1 Byzantine (v4 never votes). 3 honest nodes reach quorum.
    #[test]
    fn test_simulate_4_nodes_1_byzantine() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]); // Byzantine: does not vote
        let validators = vec![v1, v2, v3, v4]; // n=4, f=1, quorum=3
        let mut engine = ConsensusEngine::new(validators);

        let block = mk_block(0, v1, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        let block_hash = block.hash();

        // Honest: v1, v2, v3 vote. Byzantine v4 never votes.
        assert!(engine.vote(block_hash, v1).unwrap().is_none());
        assert!(engine.vote(block_hash, v2).unwrap().is_none());
        let committed = engine.vote(block_hash, v3).unwrap();
        assert_eq!(
            committed,
            Some(block_hash),
            "3 honest nodes should commit despite 1 Byzantine"
        );
    }

    /// Follower accepts leader proposal, then three votes commit (n=4, quorum=3).
    #[test]
    fn test_accept_proposal_follower_then_quorum() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let validators = vec![v1, v2, v3, v4];
        let mut engine = ConsensusEngine::new(validators);
        let block = mk_block(0, v1, Hash::ZERO);
        engine.accept_proposal(block.clone()).unwrap();
        assert_eq!(engine.pending_block().map(|b| b.hash()), Some(block.hash()));
        let block_hash = block.hash();
        assert!(engine.vote(block_hash, v2).unwrap().is_none());
        assert!(engine.vote(block_hash, v3).unwrap().is_none());
        let committed = engine.vote(block_hash, v4).unwrap();
        assert_eq!(committed, Some(block_hash));
        assert!(engine.pending_block().is_none());
    }

    #[test]
    fn test_accept_proposal_rejects_non_leader() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let validators = vec![v1, v2, v3];
        let mut engine = ConsensusEngine::new(validators);
        // v1 leads view 0; v2 would be view+1 (allowed as view-change). v3 is view+2 — reject.
        let block = mk_block(0, v3, Hash::ZERO);
        let result = engine.accept_proposal(block);
        assert!(matches!(result, Err(ConsensusError::InvalidBlock(_))));
        assert_eq!(engine.view(), 0);
        assert!(engine.pending_block().is_none());
    }

    #[test]
    fn test_accept_proposal_idempotent_same_block() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let mut engine = ConsensusEngine::single_validator(v1);
        let block = mk_block(0, v1, Hash::ZERO);
        engine.accept_proposal(block.clone()).unwrap();
        engine.accept_proposal(block).unwrap(); // same hash — ok
    }

    #[test]
    fn test_set_validators_clears_pending() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let mut engine = ConsensusEngine::new(vec![v1, v2]);
        let block = mk_block(0, v1, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        assert!(engine.pending_block().is_some());
        engine.set_validators(vec![v1, v2, v3]);
        assert!(engine.pending_block().is_none());
        assert_eq!(engine.num_validators(), 3);
        assert_eq!(engine.leader(0), v1);
    }

    #[test]
    fn anchor_quorum_ignores_offline_open_majority() {
        let anchor = AccountId::from_bytes([1u8; 32]);
        let opens: Vec<AccountId> = (2u8..=7).map(|i| AccountId::from_bytes([i; 32])).collect();
        let mut set = vec![anchor];
        set.extend(opens.iter().copied());
        let mut engine = ConsensusEngine::new(set);
        engine.set_anchors(vec![anchor]);
        assert_eq!(engine.quorum_size(), 1);
        // Round 1's leader is an (offline) open validator; the anchor proposes as fallback.
        assert_ne!(engine.leader(1), anchor);
        engine.sync_round(1);
        let block = mk_block(1, anchor, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        assert_eq!(
            engine.vote(block.hash(), anchor).unwrap(),
            Some(block.hash())
        );
    }

    /// Testnet shape (one anchor plus one open validator), as consensus v2 sees it: only the
    /// anchor's signature counts toward a certificate, so the open validator can never certify a
    /// block alone, and from view 1 the leader is the anchor (an offline open leader costs one view).
    #[test]
    fn v2_membership_counts_only_the_anchor_in_testnet_shape() {
        use crate::bft::BftMembership;
        let anchor = AccountId::from_bytes([1u8; 32]);
        let open = AccountId::from_bytes([2u8; 32]);
        let mut engine = ConsensusEngine::new(vec![anchor, open]);
        engine.set_anchors(vec![anchor]);
        let m = engine.v2_membership();
        assert!(m.is_validator(&open));
        assert!(m.counts(&anchor));
        assert!(!m.counts(&open));
        assert_eq!(m.quorum(), 1);
        for h in 0..4u64 {
            assert_eq!(m.leader(h, 1), anchor);
        }
    }

    #[test]
    fn open_votes_alone_never_commit_in_anchor_mode() {
        let anchors = vec![
            AccountId::from_bytes([1u8; 32]),
            AccountId::from_bytes([2u8; 32]),
        ];
        let opens: Vec<AccountId> = (3u8..=9).map(|i| AccountId::from_bytes([i; 32])).collect();
        let mut set = anchors.clone();
        set.extend(opens.iter().copied());
        let mut engine = ConsensusEngine::new(set);
        engine.set_anchors(anchors.clone());
        assert_eq!(engine.quorum_size(), 2); // a=2 → both anchors (quorums must intersect)
        engine.sync_round(0);
        let leader = engine.leader(0);
        let block = mk_block(0, leader, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        for o in &opens {
            assert_eq!(engine.vote(block.hash(), *o).unwrap(), None);
        }
        assert_eq!(engine.vote(block.hash(), anchors[1]).unwrap(), None);
        assert_eq!(
            engine.vote(block.hash(), anchors[0]).unwrap(),
            Some(block.hash())
        );
    }

    #[test]
    fn anchor_quorum_sizes_and_single_fallback_proposer() {
        let ids: Vec<AccountId> = (1u8..=12).map(|i| AccountId::from_bytes([i; 32])).collect();
        for (a, q) in [(1usize, 1usize), (2, 2), (3, 2), (4, 3), (7, 5)] {
            let mut e = ConsensusEngine::new(ids.clone());
            e.set_anchors(ids[..a].to_vec());
            assert_eq!(e.quorum_size(), q, "a={a}");
            // Exactly one fallback anchor per round, rotating over the anchors.
            for r in 0..20u64 {
                let fb = e.fallback_anchor(r).unwrap();
                assert!(ids[..a].contains(&fb));
                let others = ids[..a].iter().filter(|x| **x != fb && **x != e.leader(r));
                for o in others {
                    assert!(!e.may_propose(r, o));
                }
            }
        }
    }

    #[test]
    fn anchor_proposal_supersedes_open_pending() {
        let anchor = AccountId::from_bytes([1u8; 32]);
        let open = AccountId::from_bytes([2u8; 32]);
        let mut engine = ConsensusEngine::new(vec![anchor, open]);
        engine.set_anchors(vec![anchor]);
        engine.sync_round(1); // leader(1) = open
        assert_eq!(engine.leader(1), open);
        let open_block = mk_block(1, open, Hash::ZERO);
        engine.accept_proposal(open_block).unwrap();
        let anchor_block = mk_block(1, anchor, Hash([3u8; 32]));
        engine.accept_proposal(anchor_block.clone()).unwrap();
        assert_eq!(engine.pending_block().unwrap().hash(), anchor_block.hash());
        // A non-anchor proposal cannot replace an anchor's.
        let stranger = mk_block(1, open, Hash([4u8; 32]));
        assert!(engine.accept_proposal(stranger).is_err());
        // Non-leader, non-anchor proposers are still rejected.
        let mut e2 = ConsensusEngine::new(vec![anchor, open]);
        e2.set_anchors(vec![anchor]);
        e2.sync_round(0); // leader(0) = anchor
        assert!(e2.propose(mk_block(0, open, Hash::ZERO)).is_err());
    }

    /// Audit #61 item 5: anchors configured but none in the validator set must not invent quorum=1.
    #[test]
    fn orphan_anchors_fall_back_to_classic_quorum() {
        let orphan = AccountId::from_bytes([9u8; 32]);
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let mut engine = ConsensusEngine::new(vec![v1, v2, v3, v4]);
        engine.set_anchors(vec![orphan]);
        // n=4 → classic quorum 3 (not the bogus `.max(1)` → quorum 1).
        assert_eq!(engine.quorum_size(), 3);
        assert!(engine.fallback_anchor(0).is_none());
        let block = mk_block(0, v1, Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        let h = block.hash();
        assert!(engine.vote(h, v1).unwrap().is_none());
        assert!(engine.vote(h, v2).unwrap().is_none());
        assert_eq!(engine.vote(h, v3).unwrap(), Some(h));
    }

    /// Audit #61 item 4: abandoning a stuck proposal advances the view and rotates the leader.
    #[test]
    fn abandon_proposal_advances_view_and_rotates_leader() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let mut engine = ConsensusEngine::new(vec![v1, v2, v3, v4]);
        assert_eq!(engine.view(), 0);
        assert_eq!(engine.leader(0), v1);
        let stuck = mk_block(0, v1, Hash::ZERO);
        engine.propose(stuck).unwrap();
        assert!(engine.pending_block().is_some());
        engine.abandon_proposal();
        assert_eq!(engine.view(), 1);
        assert!(engine.pending_block().is_none());
        assert_eq!(engine.leader(0), v2);
        let next = mk_block(0, v2, Hash::ZERO);
        engine.propose(next.clone()).unwrap();
        let h = next.hash();
        assert!(engine.vote(h, v2).unwrap().is_none());
        assert!(engine.vote(h, v3).unwrap().is_none());
        assert_eq!(engine.vote(h, v4).unwrap(), Some(h));
        assert_eq!(engine.view(), 0); // reset on commit
        assert_eq!(engine.round(), 1);
    }

    /// Audit #61 item 4: a later-view proposal replaces a stuck same-height pending block.
    #[test]
    fn accept_proposal_higher_view_supersedes_stuck() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let v3 = AccountId::from_bytes([3u8; 32]);
        let v4 = AccountId::from_bytes([4u8; 32]);
        let mut follower = ConsensusEngine::new(vec![v1, v2, v3, v4]);
        let stuck = mk_block(0, v1, Hash::ZERO);
        follower.accept_proposal(stuck).unwrap();
        assert_eq!(follower.view(), 0);
        // Leader of view 1 proposes without the follower having timed out locally.
        let replacement = mk_block(0, v2, Hash([7u8; 32]));
        follower.accept_proposal(replacement.clone()).unwrap();
        assert_eq!(follower.view(), 1);
        assert_eq!(
            follower.pending_block().map(|b| b.hash()),
            Some(replacement.hash())
        );
    }

    #[test]
    fn test_vrf_leader_uses_dummy_vrf_index() {
        let validators: Vec<_> = (1u8..=4).map(|i| AccountId::from_bytes([i; 32])).collect();
        let mut engine = ConsensusEngine::new(validators.clone());
        engine.set_leader_election(LeaderElection::Vrf);
        let vrf1 = boing_primitives::dummy_vrf_output(1);
        let expected1 = boing_primitives::leader_from_vrf(&validators, &vrf1).unwrap();
        assert_eq!(engine.leader(1), expected1);
        let vrf0 = boing_primitives::dummy_vrf_output(0);
        let expected0 = boing_primitives::leader_from_vrf(&validators, &vrf0).unwrap();
        assert_eq!(engine.leader(0), expected0);
        // Stub verify is deny-by-default outside BOING_RATE_PROFILE=dev (audit L3).
        std::env::set_var("BOING_ALLOW_STUB_VRF", "1");
        assert!(boing_primitives::verify_vrf_output(1, &vrf1, None));
        std::env::remove_var("BOING_ALLOW_STUB_VRF");
    }

    /// Proofs for rounds far from the local round are dropped before verification and never
    /// stored, so a validator cannot grow the proof map without bound.
    #[test]
    fn vrf_proofs_outside_the_round_window_are_not_kept() {
        use ed25519_dalek::SigningKey;

        let keys: Vec<SigningKey> = (1u8..=3)
            .map(|i| SigningKey::from_bytes(&[i; 32]))
            .collect();
        let validators: Vec<AccountId> = keys
            .iter()
            .map(|k| AccountId(k.verifying_key().to_bytes()))
            .collect();
        let mut engine = ConsensusEngine::new(validators);
        engine.set_leader_election(LeaderElection::Vrf);
        engine.sync_round(100);
        for r in [0u64, 98, 100 + VRF_PROOF_LOOKAHEAD + 1, 10_000, u64::MAX] {
            let g = boing_primitives::VrfProofGossip::prove(r, &keys[0]).unwrap();
            assert!(
                !engine.insert_vrf_proof(g.validator, g.round, g.vrf),
                "round {r}"
            );
        }
        assert!(engine.vrf_proofs.is_empty());
        for r in [99u64, 100, 101, 100 + VRF_PROOF_LOOKAHEAD] {
            let g = boing_primitives::VrfProofGossip::prove(r, &keys[0]).unwrap();
            assert!(
                engine.insert_vrf_proof(g.validator, g.round, g.vrf),
                "round {r}"
            );
        }
        assert_eq!(engine.vrf_proofs.len(), 4);
    }

    #[test]
    fn test_vrf_leader_prefers_ecvrf_when_full_set() {
        use ed25519_dalek::SigningKey;

        let keys: Vec<SigningKey> = (1u8..=3)
            .map(|i| SigningKey::from_bytes(&[i; 32]))
            .collect();
        let validators: Vec<AccountId> = keys
            .iter()
            .map(|k| AccountId(k.verifying_key().to_bytes()))
            .collect();
        let mut engine = ConsensusEngine::new(validators.clone());
        engine.set_leader_election(LeaderElection::Vrf);

        let round = 7u64;
        let stub = boing_primitives::dummy_vrf_output(round);
        let stub_leader = boing_primitives::leader_from_vrf(&validators, &stub).unwrap();
        assert_eq!(engine.leader(round), stub_leader);

        let mut proofs = Vec::new();
        for k in &keys {
            let g = boing_primitives::VrfProofGossip::prove(round, k).unwrap();
            assert!(engine.insert_vrf_proof(g.validator, g.round, g.vrf.clone()));
            proofs.push((g.validator, g.vrf));
        }
        assert!(engine.has_full_vrf_proofs(round));
        let expected =
            boing_primitives::leader_from_ecvrf_proofs(&validators, round, &proofs).unwrap();
        assert_eq!(engine.leader(round), expected);
    }
    /// Security review 2026-11: any two quorums must share more than `f` members for every `n`,
    /// and the `n - f` honest members must still be able to form a quorum.
    #[test]
    fn quorum_intersects_beyond_f_for_every_n() {
        for n in 1usize..=200 {
            let f = (n - 1) / 3;
            let q = bft_quorum(n);
            assert!(
                2 * q > n + f,
                "n={n} q={q}: two quorums may overlap only in faulty members"
            );
            assert!(
                q <= n - f,
                "n={n} q={q}: honest members alone cannot reach quorum"
            );
            if n % 3 == 1 {
                assert_eq!(q, 2 * f + 1, "n=3f+1 keeps the classic 2f+1");
            }
        }
    }

    /// Two static validators: a lone vote must not commit (it used to: quorum was 1, so two honest
    /// validators that each self-voted a different block at one height forked the chain).
    #[test]
    fn two_validators_need_both_votes() {
        let v1 = AccountId::from_bytes([1u8; 32]);
        let v2 = AccountId::from_bytes([2u8; 32]);
        let mut engine = ConsensusEngine::new(vec![v1, v2]);
        assert_eq!(engine.quorum_size(), 2);
        let block = mk_block(0, engine.leader(0), Hash::ZERO);
        engine.propose(block.clone()).unwrap();
        assert_eq!(engine.vote(block.hash(), v1).unwrap(), None);
        assert_eq!(engine.vote(block.hash(), v2).unwrap(), Some(block.hash()));
    }

    #[test]
    fn static_quorum_sizes() {
        let ids: Vec<AccountId> = (1u8..=10).map(|i| AccountId::from_bytes([i; 32])).collect();
        for (n, q) in [
            (1usize, 1usize),
            (2, 2),
            (3, 2),
            (4, 3),
            (5, 4),
            (6, 4),
            (7, 5),
            (10, 7),
        ] {
            assert_eq!(
                ConsensusEngine::new(ids[..n].to_vec()).quorum_size(),
                q,
                "n={n}"
            );
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConsensusError {
    #[error("Invalid block: {0}")]
    InvalidBlock(String),
    #[error("Not enough votes")]
    InsufficientVotes,
    #[error("Equivocation: validator {validator:?} voted for different blocks at round {round}")]
    Equivocation { validator: AccountId, round: u64 },
}

/// Validator set as consensus v2 ([`crate::bft`]) sees it for one height.
///
/// * **Counting set:** active anchors in open validator-set mode, otherwise every validator. Only
///   their signatures count toward certificates; quorum is [`bft_quorum`] of its size.
/// * **Leader of `(height, view)`:** a pure function of the set, so every node agrees without
///   gossip. View 0 keeps the legacy schedule (`validators[height % n]`, or the shared dummy VRF in
///   VRF mode; per-node ECVRF proof sets are not used because nodes may hold different sets). From
///   view 1 the leader rotates over the counting set, so an offline non-anchor leader in open mode
///   costs one view.
#[derive(Clone, Debug)]
pub struct V2Membership {
    validators: Vec<AccountId>,
    anchors: Vec<AccountId>,
    counting: Vec<AccountId>,
    leader_election: LeaderElection,
}

impl V2Membership {
    pub fn counting_set(&self) -> &[AccountId] {
        &self.counting
    }
    pub fn validators(&self) -> &[AccountId] {
        &self.validators
    }
}

impl crate::bft::BftMembership for V2Membership {
    fn is_validator(&self, who: &AccountId) -> bool {
        self.validators.contains(who)
    }
    fn counts(&self, who: &AccountId) -> bool {
        self.counting.contains(who)
    }
    fn quorum(&self) -> usize {
        bft_quorum(self.counting.len().max(1))
    }
    fn join_threshold(&self) -> usize {
        let n = self.counting.len().max(1);
        (n - 1) / 3 + 1
    }
    fn leader(&self, height: u64, view: u64) -> AccountId {
        if view == 0 {
            let n = self.validators.len().max(1);
            return match self.leader_election {
                LeaderElection::RoundRobin => self.validators[(height as usize) % n],
                LeaderElection::Vrf => leader_from_vrf(&self.validators, &dummy_vrf_output(height))
                    .expect("non-empty validator set"),
            };
        }
        let set = if self.anchors.is_empty() {
            &self.validators
        } else {
            &self.anchors
        };
        set[((height.wrapping_add(view)) % set.len().max(1) as u64) as usize]
    }
}
