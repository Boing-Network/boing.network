//! Boing node — wires consensus, execution, state, and P2P together.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use boing_consensus::ConsensusEngine;
use boing_execution::{BlockExecutor, TransactionScheduler, Vm};
use boing_governance::{
    Governance, GovernanceError, Proposal, ProposalPhase, SlashReason, SlashRegistry, SlashingError,
};
use boing_p2p::{P2pEvent, P2pNode};
use boing_primitives::{
    phase28_register_with_pop, AccessList, Account, AccountId, AccountState, Block,
    BlsDualKeyRegistry, BlsPublicKeyG1, BlsSignatureG2, ConsensusVote, EquivocationEvidence,
    ExecutionReceipt, Hash, Phase27BlsError, Phase28BlsError, QaPoolVoteKind, SignedTransaction,
    Transaction, TransactionPayload, VrfProofGossip,
};
use boing_qa::pool::{PendingQaQueue, PoolError, PoolResolution, QaPoolVote};
use boing_qa::{QaPoolGovernanceConfig, RuleRegistry};
use boing_state::{ChainNativeAggregates, StateStore};
use boing_tokenomics::NetworkFeePolicy;
use ed25519_dalek::SigningKey;
use tokio::sync::{broadcast, mpsc};
use tracing::info;

use crate::block_producer::BlockProducer;
use crate::block_validation::{import_block, BlockValidationError};
use crate::chain::ChainState;
use crate::dapp_registry::DappRegistry;
use crate::intent_pool::IntentPool;
use crate::logging;
use crate::media_blob_store::MediaBlobStore;
use crate::mempool::{Mempool, MempoolError};
use crate::persistence::{Persistence, PersistenceError};

#[path = "consensus_v2_host.rs"]
mod consensus_v2_host;
pub use consensus_v2_host::ConsensusV2State;

/// Wraps ChainState to implement BlockProvider for P2P block requests.
///
/// The in-memory chain only keeps the most recent [`crate::chain::DEFAULT_IN_MEMORY_BLOCK_WINDOW`]
/// heights. With persistence attached, older heights are read from disk, so a long-running node
/// (e.g. the hosted bootnode) can still serve block-sync from height 1 to a fresh node.
pub struct ChainBlockProvider {
    chain: ChainState,
    persistence: Option<Persistence>,
}

impl ChainBlockProvider {
    /// Serve only blocks held in the in-memory window.
    pub fn new(chain: ChainState) -> Self {
        Self {
            chain,
            persistence: None,
        }
    }

    /// Serve from the in-memory window, falling back to on-disk blocks for pruned heights.
    pub fn with_persistence(chain: ChainState, persistence: Option<Persistence>) -> Self {
        Self { chain, persistence }
    }
}

impl boing_p2p::BlockProvider for ChainBlockProvider {
    fn get_block_by_hash(&self, hash: &Hash) -> Option<Block> {
        self.chain.get_block_by_hash(hash)
    }
    fn get_block_by_height(&self, height: u64) -> Option<Block> {
        if let Some(b) = self.chain.get_block_by_height(height) {
            return Some(b);
        }
        if height > self.chain.height() {
            return None;
        }
        let p = self.persistence.as_ref()?;
        match p.load_block(height) {
            Ok(b) => b,
            Err(e) => {
                logging::log_persistence_warn("block_sync_load_block", &e);
                None
            }
        }
    }
    fn get_commit_cert(&self, height: u64) -> Option<boing_primitives::QuorumCert> {
        let p = self.persistence.as_ref()?;
        p.load_commit_cert(height).ok().flatten()
    }
}

/// Executed proposal awaiting consensus quorum before chain append.
pub struct PendingCommit {
    pub block: Block,
    pub receipts: Vec<ExecutionReceipt>,
    pub new_state: StateStore,
}

/// Whether this node's mempool admits `ResolveSlashAppealBlsAggregate` (tx 33). Off until BLS
/// keys are registered on chain with a proof of possession (docs/PENDING-FEATURE-GAPS.md).
const BLS_AGGREGATE_RESOLVE_ADMITTED: bool = false;

/// Full Boing node.
#[allow(dead_code)]
pub struct BoingNode {
    pub chain: ChainState,
    pub consensus: ConsensusEngine,
    pub state: StateStore,
    pub executor: BlockExecutor,
    pub producer: BlockProducer,
    pub vm: Vm,
    pub scheduler: TransactionScheduler,
    pub mempool: Mempool,
    pub p2p: P2pNode,
    pub dapp_registry: DappRegistry,
    pub intent_pool: IntentPool,
    /// Community QA pool for deploys that return Unsure from automation.
    pub qa_pool: PendingQaQueue,
    /// Persistence backend; None for in-memory only (e.g. tests).
    pub persistence: Option<Persistence>,
    /// Execution receipts by transaction id (`tx.id()`), for RPC.
    pub receipts: HashMap<Hash, ExecutionReceipt>,
    /// Chain-wide sums over committed accounts; refreshed after state commits (see [`Self::refresh_native_aggregates`]).
    pub native_aggregates: ChainNativeAggregates,
    /// Optional broadcast of committed tip updates for WebSocket **`newHeads`** subscribers (`/ws`).
    pub head_broadcast: Option<Arc<broadcast::Sender<serde_json::Value>>>,
    /// Optional Ed25519 key for signing consensus votes (multi-validator). Local single-validator
    /// mode can omit this and still self-vote by AccountId.
    pub validator_signing_key: Option<SigningKey>,
    /// Block + post-execution state waiting for quorum.
    pub pending_commit: Option<PendingCommit>,
    /// Votes that arrived before the matching proposal (round, block_hash) → voters.
    pub early_votes: HashMap<(u64, Hash), Vec<AccountId>>,
    /// When set, refresh the consensus validator set from `top_stakers(n)` every `epoch_len` blocks.
    pub stake_validator_set: Option<StakeValidatorSetConfig>,
    /// Rounds already slashed for a validator → slash registry id (dedupe local + gossiped evidence).
    pub slashed_equivocations: HashMap<(AccountId, u64), u64>,
    /// Last accepted signed vote per (round, validator) — used to build gossip evidence on conflict.
    pub observed_votes: HashMap<(u64, AccountId), ConsensusVote>,
    /// Auditable slash / appeal registry (persisted as `slash_registry.json`).
    pub slash_registry: SlashRegistry,
    /// Phased governance engine (fee / QA allowlisted keys; persisted as `governance.json`).
    pub governance: Governance,
    /// Consecutive leader-timeout observations per validator (multi-validator liveness).
    pub liveness_miss_streak: HashMap<AccountId, u32>,
    /// When the local node started waiting for the current round's leader (non-leader path).
    pub leader_wait_started: Option<(u64, Instant)>,
    /// Open validator-set mode config (`None` = static/stake modes). See [`Self::enable_open_validator_set`].
    pub open_validator_params: Option<boing_state::OpenValidatorParams>,
    /// Open mode: how long an anchor waits for an offline scheduled leader before proposing itself.
    pub anchor_fallback_timeout: Duration,
    /// Open mode: (height, since) the local anchor has been waiting on a non-anchor leader.
    pub anchor_fallback_wait: Option<(u64, Instant)>,
    /// Round in which this node last cast its own vote (never vote twice in one round).
    pub last_local_vote_round: Option<u64>,
    /// When the current [`Self::pending_commit`] was installed (proposal-timeout pacemaker).
    pub pending_since: Option<Instant>,
    /// Abandon a non-committing proposal after this duration and advance the consensus view.
    pub proposal_timeout: Duration,
    /// Sidecar for L1 media blob bytes (`data/blobs/`). Required for `boing_getBlob` serving.
    pub media_blob_store: Option<MediaBlobStore>,
    /// Phase 27 host-local BLS dual-key registry (`bls_dual_key_registry.bin`; not slash V5).
    pub bls_dual_key_registry: BlsDualKeyRegistry,
    /// Stable key for [`crate::account_tx_index`] (not a pointer; audit #61 item 20).
    pub account_tx_cache_key: u64,
    /// Consensus v2 (view-based BFT with locking and commit certificates) state.
    pub v2: ConsensusV2State,
}

/// Default wait before an anchor proposes in place of an offline open-validator leader.
pub const DEFAULT_ANCHOR_FALLBACK_TIMEOUT: Duration = Duration::from_secs(3);

/// Default wait before abandoning a stuck proposal and advancing the consensus view.
///
/// Matches [`boing_tokenomics::LIVENESS_LEADER_TIMEOUT_SECS`] (3× block time) so a non-quorum
/// proposal does not block `produce_block_if_ready` indefinitely (audit #61 item 4).
pub const DEFAULT_PROPOSAL_TIMEOUT: Duration =
    Duration::from_secs(boing_tokenomics::LIVENESS_LEADER_TIMEOUT_SECS);

/// Result of recording a vote and resolving the pool item when possible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QaPoolVoteResult {
    Pending,
    Rejected,
    /// Pool allowed; transaction was inserted into the mempool.
    AllowedAdmitted,
    /// Pool allowed but the tx was already in the mempool (duplicate).
    AllowedAlreadyInMempool,
    /// Pool allowed but mempool rejected insertion (e.g. pending limit).
    AllowedMempoolFailed(String),
}

/// Default QA pool for tests / dev node (open voting, generous caps). Production uses [`QaPoolGovernanceConfig::production_default`] via governance.
pub fn pending_qa_pool_default() -> PendingQaQueue {
    PendingQaQueue::from_governance_config(QaPoolGovernanceConfig::development_default())
}

pub use crate::stake_validator_set::StakeValidatorSetConfig;

impl BoingNode {
    /// Create a node with inert P2P (for tests). Single-validator default.
    pub fn new() -> Self {
        Self::with_validators(vec![AccountId([1u8; 32])], AccountId([1u8; 32]), None)
    }

    /// Create a node with a static validator set and local proposer identity.
    pub fn with_validators(
        validators: Vec<AccountId>,
        local_validator: AccountId,
        signing_key: Option<SigningKey>,
    ) -> Self {
        assert!(!validators.is_empty(), "validator set must be non-empty");
        // The local identity may be outside the set (open-mode candidate / follower): it then only
        // follows the chain until the on-chain registry admits it.
        if let Some(ref key) = signing_key {
            let derived = AccountId(key.verifying_key().to_bytes());
            assert_eq!(
                derived, local_validator,
                "validator signing key must match local_validator AccountId"
            );
        }

        let genesis = ChainState::genesis(local_validator);
        let chain = ChainState::from_genesis(genesis.clone());
        let mut consensus = ConsensusEngine::new(validators);
        let _ = consensus.propose_and_commit(genesis);
        // Genesis commit only succeeds when `local` leads round 0; either way the next block is height 1.
        consensus.sync_round(1);

        let mut state = StateStore::new();
        state.insert(Account {
            id: local_validator,
            state: AccountState {
                // Local-identity dev genesis: 1,000,000 BOING in base units (chains without a network
                // history use base units from genesis).
                balance: 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let native_aggregates = state.compute_native_aggregates();

        let qa_registry = RuleRegistry::new();

        Self {
            chain,
            consensus,
            state,
            executor: with_chain_id_rules(BlockExecutor::with_qa_registry(qa_registry.clone())),
            producer: BlockProducer::new(local_validator).with_max_txs(100),
            vm: Vm::with_qa_registry(qa_registry.clone()),
            scheduler: TransactionScheduler::new(),
            mempool: Mempool::new().with_qa_registry(qa_registry),
            p2p: P2pNode::default(),
            dapp_registry: DappRegistry::new(),
            intent_pool: IntentPool::new(),
            qa_pool: pending_qa_pool_default(),
            persistence: None,
            receipts: HashMap::new(),
            native_aggregates,
            head_broadcast: None,
            validator_signing_key: signing_key,
            pending_commit: None,
            early_votes: HashMap::new(),
            stake_validator_set: None,
            slashed_equivocations: HashMap::new(),
            observed_votes: HashMap::new(),
            slash_registry: SlashRegistry::new(),
            governance: Governance::default(),
            liveness_miss_streak: HashMap::new(),
            leader_wait_started: None,
            open_validator_params: None,
            anchor_fallback_timeout: DEFAULT_ANCHOR_FALLBACK_TIMEOUT,
            anchor_fallback_wait: None,
            last_local_vote_round: None,
            pending_since: None,
            proposal_timeout: DEFAULT_PROPOSAL_TIMEOUT,
            media_blob_store: None,
            bls_dual_key_registry: BlsDualKeyRegistry::new(),
            account_tx_cache_key: crate::account_tx_index::alloc_cache_key(),
            v2: ConsensusV2State::default(),
        }
    }

    /// Turn on the `open` validator-set mode. `params.anchors` must be the static validator list all
    /// nodes were started with. Nothing changes on-chain before `params.activation_height`; the
    /// on-chain set takes over at the first epoch boundary at/after it. Call after loading persisted
    /// state (it re-applies the persisted registry to consensus, so restarts are deterministic).
    pub fn enable_open_validator_set(&mut self, params: boing_state::OpenValidatorParams) {
        self.state.set_open_validator_params(Some(params.clone()));
        self.open_validator_params = Some(params);
        self.sync_open_validator_set();
    }

    /// Apply the on-chain open validator set (anchors ∪ active) and anchor quorum to consensus.
    /// No-op before activation or when open mode is off.
    pub fn sync_open_validator_set(&mut self) {
        let Some(params) = self.open_validator_params.clone() else {
            return;
        };
        // Committed state must carry the params (they are not persisted with state).
        if self.state.open_validator_params().is_none() {
            self.state.set_open_validator_params(Some(params.clone()));
        }
        // The engine decides the next block, so it takes the set (and anchors) for that height.
        let next = self.chain.height().saturating_add(1);
        let Some(set) = self.state.open_validators().consensus_set(&params, next) else {
            return;
        };
        if set.as_slice() != self.consensus.validators() {
            info!(
                "Open validator set: n={} (anchors={}, open={}) local_in_set={}",
                set.len(),
                params.anchors.len(),
                self.state.open_validators().active.len(),
                set.contains(&self.producer.proposer())
            );
            self.consensus.set_validators(set);
        }
        let anchors = params.anchors_at(next);
        if self.consensus.anchors() != anchors {
            if !params.anchors.is_empty() && anchors != params.anchors.as_slice() {
                info!(
                    "Anchor rotation: anchors from height {next} are {:?}",
                    anchors.iter().map(|a| hex::encode(a.0)).collect::<Vec<_>>()
                );
            }
            self.consensus.set_anchors(anchors.to_vec());
        }
    }

    /// JSON report for `boing_getValidators`: every validator with status, uptime and bond.
    pub fn validators_report(&self) -> serde_json::Value {
        let hex = |a: &AccountId| format!("0x{}", hex::encode(a.0));
        let reg = self.state.open_validators();
        let mode = if self.open_validator_params.is_some() {
            "open"
        } else if self.stake_validator_set.is_some() {
            "stake"
        } else {
            "static"
        };
        let set = self.consensus.validators();
        let mut out = Vec::new();
        let anchors: Vec<AccountId> = self
            .open_validator_params
            .as_ref()
            .map(|p| p.anchors_at(self.chain.height().saturating_add(1)).to_vec())
            .unwrap_or_default();
        for v in set {
            if reg.records.contains_key(v) {
                continue;
            }
            let s = reg.stats(v);
            out.push(serde_json::json!({
                "id": hex(v),
                "kind": if anchors.contains(v) || self.open_validator_params.is_none() { "anchor" } else { "static" },
                "status": "active",
                "in_set": true,
                "owner": null,
                "last_jail": null,
                "bond": "0",
                "registered_at": null,
                "jailed_until": null,
                "jail_count": 0,
                "scheduled_proposals": s.scheduled,
                "missed_proposals": s.missed,
                "uptime_pct": s.uptime_pct(),
            }));
        }
        for (id, r) in &reg.records {
            let s = reg.stats(id);
            let jailed_until = match r.status {
                boing_state::ValidatorStatus::Jailed { until } => Some(until),
                _ => None,
            };
            out.push(serde_json::json!({
                "id": hex(id),
                "kind": "open",
                // Liveness at the most recent jailing (the live window is reset on jailing). Node-local
                // display data; null if this node never observed a jailing (e.g. jailed before upgrade).
                "last_jail": reg.last_jail.get(id).map(|j| serde_json::json!({
                    "jailed_at": j.jailed_at,
                    "scheduled_proposals": j.scheduled,
                    "missed_proposals": j.missed,
                    "uptime_pct": j.stats().uptime_pct(),
                })),
                "status": r.status.as_str(),
                "in_set": set.contains(id),
                "owner": hex(&r.owner),
                "bond": r.bond.to_string(),
                "bond_boing": match self.executor.denomination_at(self.chain.height()) {
                    boing_primitives::Denomination::BaseUnits => boing_primitives::format_boing(r.bond),
                    boing_primitives::Denomination::WholeBoing => r.bond.to_string(),
                },
                "registered_at": r.registered_at,
                "jailed_until": jailed_until,
                "jail_count": r.jail_count,
                "scheduled_proposals": s.scheduled,
                "missed_proposals": s.missed,
                "uptime_pct": s.uptime_pct(),
            }));
        }
        let height = self.chain.height();
        let params = self.open_validator_params.as_ref().map(|p| {
            let next_epoch = height
                .checked_div(p.epoch_len)
                .map(|e| (e + 1) * p.epoch_len);
            serde_json::json!({
                "activation_height": p.activation_height,
                "activated_at": reg.activated_at,
                // Ledger units a registration in the next block debits; `bond_boing` is the whole-BOING
                // configured price.
                "bond": self.executor.denomination_at(height.saturating_add(1)).scale(p.bond).to_string(),
                "bond_boing": p.bond.to_string(),
                "deregister_delay": p.deregister_delay,
                "epoch_len": p.epoch_len,
                "next_epoch_height": next_epoch,
                "max_open_validators": p.max_open_validators,
                "liveness_window": p.liveness_window,
                "miss_threshold_bps": p.miss_threshold_bps,
                "min_liveness_samples": p.min_liveness_samples,
                "jail_cooldown": p.jail_cooldown,
                "anchors": p.anchors_at(height.saturating_add(1)).iter().map(hex).collect::<Vec<_>>(),
                "anchor_rotation": p.anchor_rotation.as_ref().map(|r| serde_json::json!({
                    "from_height": r.from_height,
                    "anchors": r.anchors.iter().map(hex).collect::<Vec<_>>(),
                })),
            })
        });
        serde_json::json!({
            "mode": mode,
            "height": height,
            "quorum": self.consensus.quorum_size(),
            "validator_count": set.len(),
            "open": params,
            "liveness_note": "Uptime counts scheduled proposals over the last liveness_window produced blocks (idle time is not counted). Votes are not recorded on-chain and do not affect jailing.",
            "validators": out,
        })
    }

    /// Open mode: whether the local anchor should now propose in place of the scheduled leader.
    fn anchor_fallback_due(&mut self) -> bool {
        let local = self.producer.proposer();
        let next_height = self.chain.height().saturating_add(1);
        if self.consensus.fallback_anchor(next_height) != Some(local) {
            self.anchor_fallback_wait = None;
            return false;
        }
        if self.consensus.leader(next_height) == local || self.mempool.is_empty() {
            self.anchor_fallback_wait = None;
            return false;
        }
        let now = Instant::now();
        match self.anchor_fallback_wait {
            Some((h, since)) if h == next_height => {
                now.duration_since(since) >= self.anchor_fallback_timeout
            }
            _ => {
                self.anchor_fallback_wait = Some((next_height, now));
                self.anchor_fallback_timeout.is_zero()
            }
        }
    }

    /// Notify WebSocket **`newHeads`** subscribers of the current committed tip (no-op if [`Self::head_broadcast`] is unset).
    pub fn emit_head_subscriber_event(&self) {
        let Some(tx) = &self.head_broadcast else {
            return;
        };
        let height = self.chain.height();
        let hash = self.chain.latest_hash();
        let _ = tx.send(serde_json::json!({
            "type": "newHead",
            "height": height,
            "hash": format!("0x{}", hex::encode(hash.0)),
        }));
    }

    /// Recompute [`ChainNativeAggregates`] from committed `state` (O(account count); call after state commits).
    pub fn refresh_native_aggregates(&mut self) {
        self.native_aggregates = self.state.compute_native_aggregates();
    }

    /// Create a node with optional data directory for persistence.
    /// If data_dir is Some and contains persisted data, loads from disk. Otherwise starts fresh.
    pub fn with_data_dir(
        data_dir: Option<impl AsRef<std::path::Path>>,
    ) -> Result<Self, PersistenceError> {
        Self::with_data_dir_and_validators(
            data_dir,
            vec![AccountId([1u8; 32])],
            AccountId([1u8; 32]),
            None,
        )
    }

    /// Like [`Self::with_data_dir`] with an explicit validator set / local identity.
    pub fn with_data_dir_and_validators(
        data_dir: Option<impl AsRef<std::path::Path>>,
        validators: Vec<AccountId>,
        local_validator: AccountId,
        signing_key: Option<SigningKey>,
    ) -> Result<Self, PersistenceError> {
        let mut node = Self::with_validators(validators, local_validator, signing_key);

        if let Some(ref path) = data_dir {
            let path = path.as_ref();
            let persistence = Persistence::new(path);
            if let Some(genesis) = node.chain.get_block_by_height(0) {
                if persistence.save_genesis_if_missing(&genesis)? {
                    tracing::info!(
                        "Persistence: wrote missing genesis 0.bin so restarts can reload the chain"
                    );
                }
            }

            if persistence.has_persisted_data() {
                if let Some(chain) = persistence.load_chain()? {
                    node.chain = chain;
                }
                if let Some(state) = persistence.load_state()? {
                    node.state = state;
                }
                let height = node.chain.height();
                node.consensus.sync_round(height.saturating_add(1));
                // Only the retention window is kept resident (older receipts stay on disk).
                let first_receipt_height = crate::receipt_retention::first_retained_height(
                    height,
                    crate::receipt_retention::retention_blocks(),
                );
                let receipts = &mut node.receipts;
                persistence.load_receipts_range(first_receipt_height, height, |list| {
                    for r in list {
                        crate::receipt_retention::index_receipt(receipts, r);
                    }
                })?;
            }

            node.persistence = Some(persistence);
            match MediaBlobStore::open(path) {
                Ok(store) => node.media_blob_store = Some(store),
                Err(e) => tracing::warn!("media blob store: could not open: {e}"),
            }

            let (load_reg, load_pool, load_slash, load_fee, load_gov) = {
                let p = node.persistence.as_ref().expect("just set");
                (
                    p.load_qa_registry()?,
                    p.load_qa_pool_config()?,
                    p.load_slash_registry()?,
                    p.load_network_fee_config()?,
                    p.load_governance()?,
                )
            };
            if load_reg.is_some() || load_pool.is_some() {
                let reg = load_reg.unwrap_or_else(|| node.mempool.qa_registry().clone());
                let pool = load_pool.unwrap_or_else(QaPoolGovernanceConfig::development_default);
                node.apply_qa_policy_without_persist(reg, pool);
            }
            if let Some(fee) = load_fee {
                node.apply_fee_policy_without_persist(fee);
            }
            if let Some(ref p) = node.persistence {
                if let Ok(Some(pending)) = p.load_qa_pending() {
                    node.state.load_qa_pending(pending);
                }
            }
            if let Some(slash_reg) = load_slash {
                node.slash_registry = slash_reg;
                node.rebuild_slashed_equivocations_from_registry();
            }
            if let Some(gov) = load_gov {
                node.governance = gov;
            }
            if let Some(ref p) = node.persistence {
                match p.load_bls_dual_key_registry() {
                    Ok(Some(reg)) => node.bls_dual_key_registry = reg,
                    Ok(None) => {}
                    Err(e) => logging::log_persistence_warn("load_bls_dual_key_registry", &e),
                }
                match p.load_last_local_vote_round() {
                    Ok(Some(r)) => node.last_local_vote_round = Some(r),
                    Ok(None) => {}
                    Err(e) => logging::log_persistence_warn("load_last_local_vote_round", &e),
                }
                match p.load_observed_votes() {
                    Ok(Some(votes)) => {
                        let tip = node.chain.height();
                        let keep_from = tip.saturating_sub(64);
                        node.observed_votes = votes
                            .into_iter()
                            .filter(|((r, _), _)| *r >= keep_from)
                            .collect();
                    }
                    Ok(None) => {}
                    Err(e) => logging::log_persistence_warn("load_observed_votes", &e),
                }
            }
        }

        node.refresh_native_aggregates();
        Ok(node)
    }

    /// Startup check: the saved account state must be the state *after* the saved chain tip.
    ///
    /// Every block header commits to the state root after that block, so the root of the loaded
    /// state must equal the tip header's `state_root`. They differ when the data directory was
    /// written by two node processes at once, or when a save was cut short between the chain and
    /// the state file. A node in that condition can never import (or correctly produce) another
    /// block: it fails every one with "Invalid receipts root" / "Invalid state root". Refuse to
    /// start with a message that says how to recover instead.
    ///
    /// Call after every consensus activation (tree versions, preset) is configured, because those
    /// decide how the root is computed. Nodes without a data directory and chains still at genesis
    /// are not checked. `BOING_SKIP_STATE_CHECK=1` turns the refusal into a warning.
    pub fn verify_saved_state_matches_chain_tip(&mut self) -> Result<(), String> {
        let Some(data_dir) = self.persistence.as_ref().map(|p| p.base().to_path_buf()) else {
            return Ok(());
        };
        let height = self.chain.height();
        if height == 0 {
            return Ok(());
        }
        let Some(tip) = self.chain.get_block_by_height(height) else {
            return Ok(());
        };
        let expected = tip.header.state_root;
        let computed = self.state.state_root_at_height(height);
        if computed == expected {
            return Ok(());
        }
        let msg = format!(
            "saved data in {} is inconsistent: the saved account state does not match the saved \
             chain tip (height {height}, state root expected {}, computed {}). This happens when \
             two node processes used the same data directory, or a save was interrupted. The node \
             cannot sync from this data. To recover: stop every boing-node process, move this \
             data directory away, and start again from an empty directory or from the published \
             chain snapshot. Wallets and validator keys are not stored in the chain data and are \
             not affected.",
            data_dir.display(),
            hex::encode(&expected.0[..8]),
            hex::encode(&computed.0[..8]),
        );
        let skip = std::env::var("BOING_SKIP_STATE_CHECK")
            .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if skip {
            tracing::warn!("{msg} (continuing: BOING_SKIP_STATE_CHECK is set)");
            return Ok(());
        }
        Err(msg)
    }

    /// Rebuild `(validator, round) → slash_id` dedupe map from persisted equivocation records.
    fn rebuild_slashed_equivocations_from_registry(&mut self) {
        self.slashed_equivocations.clear();
        for slash in self.slash_registry.list_slashes() {
            if matches!(slash.reason, SlashReason::Equivocation) {
                self.slashed_equivocations
                    .insert((AccountId(slash.validator), slash.block_height), slash.id);
            }
        }
    }

    fn persist_slash_registry(&self) {
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_slash_registry(&self.slash_registry) {
                logging::log_persistence_warn("save_slash_registry", &e);
            }
        }
    }

    fn persist_governance(&self) {
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_governance(&self.governance) {
                logging::log_persistence_warn("save_governance", &e);
            }
        }
    }

    /// Propose an allowlisted policy change (`qa_registry` / `qa_pool_config` / `network_fee_config`).
    pub fn governance_propose(
        &mut self,
        target_key: String,
        target_value: Vec<u8>,
    ) -> Result<u64, GovernanceError> {
        let id = self.governance.propose(target_key, target_value)?;
        self.persist_governance();
        Ok(id)
    }

    /// Stake-weighted ballot on an open proposal. `weight` defaults to the voter's bonded `stake`
    /// when `weight_override` is `None`.
    pub fn governance_vote(
        &mut self,
        id: u64,
        voter: AccountId,
        approve: bool,
        weight_override: Option<u128>,
    ) -> Result<(), GovernanceError> {
        let weight = match weight_override {
            Some(w) => w,
            None => self.state.get(&voter).map(|a| a.stake).unwrap_or(0),
        };
        self.governance.cast_vote(id, voter.0, approve, weight)?;
        self.persist_governance();
        Ok(())
    }

    /// Advance to cooling. Requires stake-weighted quorum when `governance.strict_quorum` is set
    /// (default on new nodes). Consensus-tx admission remains activation-gated — see
    /// `docs/GOVERNANCE-CONSENSUS-TX-ACTIVATION.md`.
    pub fn governance_advance_cooling(
        &mut self,
        id: u64,
        now: std::time::SystemTime,
    ) -> Result<(), GovernanceError> {
        self.governance.advance_to_cooling(id, now)?;
        self.persist_governance();
        Ok(())
    }

    pub fn governance_advance_execution(
        &mut self,
        id: u64,
        now: std::time::SystemTime,
    ) -> Result<(), GovernanceError> {
        self.governance.advance_to_execution(id, now)?;
        self.persist_governance();
        Ok(())
    }

    /// Execute a proposal in the Execution phase and apply the allowlisted key to live policy.
    pub fn governance_execute(
        &mut self,
        id: u64,
        now: std::time::SystemTime,
    ) -> Result<(String, ProposalPhase), String> {
        let (key, value) = self
            .governance
            .execute(id, now)
            .map_err(|e| e.to_string())?;
        match key.as_str() {
            boing_tokenomics::GOVERNANCE_NETWORK_FEE_CONFIG_KEY => {
                let policy = boing_tokenomics::network_fee_policy_from_json(&value)
                    .map_err(|e| format!("Invalid network_fee_config JSON: {e}"))?;
                policy
                    .validate()
                    .map_err(|e| format!("Invalid network_fee_config: {e}"))?;
                self.set_fee_policy(policy);
            }
            boing_qa::GOVERNANCE_QA_REGISTRY_KEY => {
                let registry = boing_qa::rule_registry_from_json(&value)
                    .map_err(|e| format!("Invalid qa_registry JSON: {e}"))?;
                registry
                    .validate()
                    .map_err(|e| format!("Invalid qa_registry: {e}"))?;
                let pool = self.qa_pool.governance_config();
                self.set_qa_policy(registry, pool);
            }
            boing_qa::GOVERNANCE_QA_POOL_CONFIG_KEY => {
                let pool = boing_qa::qa_pool_config_from_json(&value)
                    .map_err(|e| format!("Invalid qa_pool_config JSON: {e}"))?;
                pool.validate()
                    .map_err(|e| format!("Invalid qa_pool_config: {e}"))?;
                let registry = self.mempool.qa_registry().clone();
                self.set_qa_policy(registry, pool);
            }
            other => return Err(format!("Unknown governance target_key: {other}")),
        }
        self.persist_governance();
        Ok((key, ProposalPhase::Execution))
    }

    pub fn governance_get(&self, id: u64) -> Option<&Proposal> {
        self.governance.get(id)
    }

    pub fn governance_list(&self) -> Vec<&Proposal> {
        self.governance.list()
    }

    fn persist_bls_dual_key_registry(&self) {
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_bls_dual_key_registry(&self.bls_dual_key_registry) {
                logging::log_persistence_warn("save_bls_dual_key_registry", &e);
            }
        }
    }

    /// Register a host-local dual-key binding (curve-validated). Persists when a data dir is set.
    ///
    /// Phase 27 helper kept for tests; production RPC uses [`Self::register_bls_dual_key_with_pop`].
    pub fn register_bls_dual_key(
        &mut self,
        account: AccountId,
        bls_pubkey: BlsPublicKeyG1,
    ) -> Result<(), Phase27BlsError> {
        self.bls_dual_key_registry.register(account, bls_pubkey)?;
        self.persist_bls_dual_key_registry();
        Ok(())
    }

    /// Phase 28: register only after a valid chain-bound BLS proof-of-possession.
    pub fn register_bls_dual_key_with_pop(
        &mut self,
        chain_id: u64,
        account: AccountId,
        bls_pubkey: BlsPublicKeyG1,
        pop: &BlsSignatureG2,
    ) -> Result<(), Phase28BlsError> {
        phase28_register_with_pop(
            &mut self.bls_dual_key_registry,
            chain_id,
            account,
            bls_pubkey,
            pop,
        )?;
        self.persist_bls_dual_key_registry();
        Ok(())
    }

    /// Apply QA registry + pool config without writing disk (used when loading from persistence).
    fn apply_qa_policy_without_persist(
        &mut self,
        registry: RuleRegistry,
        pool_config: QaPoolGovernanceConfig,
    ) {
        self.mempool.set_qa_registry(registry.clone());
        // Update in place: rebuilding the executor / VM here used to reset every activation height
        // installed by `enable_*` (media blobs, Blake3, governance txs, BLS flip, …) and the
        // registration proof rule, so a QA policy push on a running node could fork it.
        self.executor
            .set_qa_policies(registry.clone(), pool_config.clone());
        self.vm.set_qa_policies(registry, pool_config.clone());
        self.qa_pool.set_governance_config(pool_config);
    }

    fn apply_fee_policy_without_persist(&mut self, policy: NetworkFeePolicy) {
        self.sync_mempool_optional_fees_flag(&policy);
        self.executor.set_fee_policy(policy);
    }

    /// Install `policy` as the in-memory fee policy unless the node already has one of its own
    /// (a persisted `network_fee_config.json`). Never persists, so a network preset's default can be
    /// corrected by a later release without leaving a stale file behind.
    pub fn apply_default_fee_policy(&mut self, policy: NetworkFeePolicy) {
        let has_own = self
            .persistence
            .as_ref()
            .and_then(|p| p.load_network_fee_config().ok().flatten())
            .is_some();
        if !has_own {
            self.apply_fee_policy_without_persist(policy);
        }
    }

    /// Legacy free-pending caps only when gas is waived *and* micro-fee height allows reduced BPS.
    fn sync_mempool_optional_fees_flag(&self, policy: &NetworkFeePolicy) {
        let next = self.chain.height().saturating_add(1);
        let active = policy.execution_gas_waived() && self.executor.micro_fees_active(next);
        self.mempool.set_optional_fees_active(active);
    }

    /// Replace native fee split / extra levies; persists `network_fee_config.json` when a data dir is set.
    pub fn set_fee_policy(&mut self, policy: NetworkFeePolicy) {
        self.apply_fee_policy_without_persist(policy.clone());
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_network_fee_config(&policy) {
                logging::log_persistence_warn("save_network_fee_config", &e);
            }
        }
    }

    /// Set QA rules and pool governance together; persists to `qa_registry.json` / `qa_pool_config.json` when `data_dir` is configured.
    pub fn set_qa_policy(&mut self, registry: RuleRegistry, pool_config: QaPoolGovernanceConfig) {
        self.apply_qa_policy_without_persist(registry.clone(), pool_config.clone());
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_qa_registry(&registry) {
                logging::log_persistence_warn("save_qa_registry", &e);
            }
            if let Err(e) = p.save_qa_pool_config(&pool_config) {
                logging::log_persistence_warn("save_qa_pool_config", &e);
            }
        }
    }

    /// Create a node with live P2P. Returns the node and a receiver for incoming blocks/txs/votes.
    pub fn with_p2p(
        p2p_listen: &str,
        data_dir: Option<impl AsRef<std::path::Path>>,
        max_connections_per_ip: u32,
    ) -> Result<(Self, mpsc::UnboundedReceiver<P2pEvent>), boing_p2p::P2pError> {
        Self::with_p2p_and_validators(
            p2p_listen,
            data_dir,
            max_connections_per_ip,
            vec![AccountId([1u8; 32])],
            AccountId([1u8; 32]),
            None,
        )
    }

    /// Like [`Self::with_p2p`] with an explicit validator set.
    pub fn with_p2p_and_validators(
        p2p_listen: &str,
        data_dir: Option<impl AsRef<std::path::Path>>,
        max_connections_per_ip: u32,
        validators: Vec<AccountId>,
        local_validator: AccountId,
        signing_key: Option<SigningKey>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<P2pEvent>), boing_p2p::P2pError> {
        let mut node =
            Self::with_data_dir_and_validators(data_dir, validators, local_validator, signing_key)
                .map_err(|e| boing_p2p::P2pError::Network(e.to_string()))?;
        let chain = node.chain.clone();
        // Persist the libp2p identity next to the chain data so the peer id survives restarts.
        let identity = match node.persistence.as_ref() {
            Some(p) => Some(boing_p2p::identity::load_or_create(
                &p.base().join(boing_p2p::identity::IDENTITY_FILE),
            )?),
            None => None,
        };
        let provider = ChainBlockProvider::with_persistence(chain, node.persistence.clone());
        let (p2p, event_rx) = P2pNode::new_with_identity(
            p2p_listen,
            Some(std::sync::Arc::new(provider)),
            max_connections_per_ip,
            boing_p2p::GossipConfig::from_env(),
            identity,
        )?;
        node.p2p = p2p;
        Ok((node, event_rx))
    }

    fn persist_block_and_state(
        &self,
        block: &boing_primitives::Block,
        receipts: &[ExecutionReceipt],
    ) {
        if let Some(ref store) = self.media_blob_store {
            if let Err(e) = store.ingest_block_txs(block.header.height, &block.transactions) {
                tracing::warn!(
                    "media blob store: ingest height {}: {e}",
                    block.header.height
                );
            } else {
                let _ = store.prune_expired(block.header.height);
            }
        }
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_block(block) {
                logging::log_persistence_warn("save_block", &e);
            }
            if let Err(e) = p.save_receipts(block.header.height, receipts) {
                logging::log_persistence_warn("save_receipts", &e);
            }
            if let Err(e) = p.save_chain_meta(block.header.height, block.hash()) {
                logging::log_persistence_warn("save_chain_meta", &e);
            }
            if let Err(e) = p.save_state(&self.state) {
                logging::log_persistence_warn("save_state", &e);
            }
        }
    }

    /// Remove pending txs the newly committed `block` made stale (consumed nonces), whoever
    /// proposed it. See [`Mempool::prune_committed`].
    fn prune_mempool_after_commit(&self, block: &boing_primitives::Block) {
        let state = &self.state;
        let removed = self
            .mempool
            .prune_committed(&block.transactions, |id| state.get(id).map(|a| a.nonce));
        if removed > 0 {
            tracing::debug!(
                removed,
                height = block.header.height,
                "pruned mempool txs included by / made stale by committed block"
            );
        }
    }

    /// Receipt of the tx at `tx_index` in the block at `height` (for block-with-receipts RPCs).
    ///
    /// The in-memory index is keyed by tx id; when the same tx id was included in more than one
    /// block it holds the authoritative inclusion (see [`crate::receipt_retention::index_receipt`]),
    /// so for the other block fall back to that height's persisted receipt list.
    pub fn receipt_in_block(
        &self,
        height: u64,
        tx_index: usize,
        tx_id: &Hash,
    ) -> Option<ExecutionReceipt> {
        if let Some(r) = self.receipts.get(tx_id) {
            if r.block_height == height {
                return Some(r.clone());
            }
        }
        let list = self
            .persistence
            .as_ref()?
            .load_receipts_for_height(height)
            .ok()??;
        list.into_iter()
            .find(|r| r.tx_id == *tx_id && r.tx_index as usize == tx_index)
    }

    /// Receipts for every tx of `block`, in order (`None` where unknown). Reads the persisted
    /// per-height receipt file at most once, on the first in-memory miss (GHSA-6fpx-vjfx-7h9j:
    /// calling [`Self::receipt_in_block`] per tx re-read and re-decoded the whole file each time).
    pub fn receipts_in_block(&self, block: &Block) -> Vec<Option<ExecutionReceipt>> {
        let height = block.header.height;
        let mut from_disk: Option<HashMap<u32, ExecutionReceipt>> = None;
        block
            .transactions
            .iter()
            .enumerate()
            .map(|(i, tx)| {
                let id = tx.id();
                if let Some(r) = self.receipts.get(&id) {
                    if r.block_height == height {
                        return Some(r.clone());
                    }
                }
                let disk = from_disk.get_or_insert_with(|| {
                    self.persistence
                        .as_ref()
                        .and_then(|p| p.load_receipts_for_height(height).ok().flatten())
                        .map(|list| list.into_iter().map(|r| (r.tx_index, r)).collect())
                        .unwrap_or_default()
                });
                disk.get(&(i as u32)).filter(|r| r.tx_id == id).cloned()
            })
            .collect()
    }

    /// Drop in-memory receipts older than the retention window (see [`crate::receipt_retention`]).
    fn prune_receipts_if_due(&mut self, height: u64) {
        if crate::receipt_retention::prune_due(height) {
            let removed = crate::receipt_retention::prune(
                &mut self.receipts,
                height,
                crate::receipt_retention::retention_blocks(),
            );
            if removed > 0 {
                tracing::debug!(
                    removed,
                    kept = self.receipts.len(),
                    height,
                    "pruned in-memory receipts"
                );
            }
        }
    }

    /// Append a quorum-committed block: update tip state, receipts, persistence, and round.
    fn commit_pending(&mut self, pending: PendingCommit) -> Hash {
        let hash = pending.block.hash();
        let height = pending.block.header.height;
        if let Err(e) = self.chain.append(pending.block.clone()) {
            // Should be unreachable when pending was produced from this tip; avoid consensus panic
            // if a future race ever violates that (audit #61 item 19).
            tracing::error!(
                "commit_pending: pending block does not chain to tip ({e:?}); refusing commit height={}",
                height
            );
            self.pending_commit = Some(pending);
            return Hash::ZERO;
        }
        self.state = pending.new_state;
        self.prune_mempool_after_commit(&pending.block);
        for r in &pending.receipts {
            crate::receipt_retention::index_receipt(&mut self.receipts, r.clone());
        }
        self.persist_block_and_state(&pending.block, &pending.receipts);
        self.prune_receipts_if_due(height);
        self.pending_commit = None;
        self.pending_since = None;
        // Bound vote-observation maps (audit #61 item 13): keep the next round and a small history.
        let keep_from = height.saturating_sub(64);
        self.early_votes.retain(|(r, _), _| *r >= keep_from);
        self.observed_votes.retain(|(r, _), _| *r >= keep_from);
        // slashed_equivocations is rebuilt from the slash registry; drop ancient keys defensively.
        self.slashed_equivocations
            .retain(|(_, r), _| *r >= keep_from);
        if let Some(ref p) = self.persistence {
            if let Some(round) = self.last_local_vote_round {
                if let Err(e) = p.save_last_local_vote_round(round) {
                    logging::log_persistence_warn("save_last_local_vote_round", &e);
                }
            }
            // Persist peer vote window so equivocation evidence survives restart (audit M3).
            if let Err(e) = p.save_observed_votes(&self.observed_votes) {
                logging::log_persistence_warn("save_observed_votes", &e);
            }
        }
        self.refresh_native_aggregates();
        self.emit_head_subscriber_event();
        self.maybe_refresh_stake_validators(height);
        self.sync_open_validator_set();
        self.sync_failed_serve_slash_records();
        self.anchor_fallback_wait = None;
        // Successful commit clears leader-timeout accounting for this height's proposer.
        self.liveness_miss_streak
            .insert(pending.block.header.proposer, 0);
        self.leader_wait_started = None;
        info!("Block committed: height={} hash={:?}", height, hash);
        self.maybe_publish_vrf_proof_for_current_round();
        hash
    }

    /// Mirror consensus slash rows into the node-local SlashRegistry (FailedServe + equivocation).
    /// Stake / balance burns happen only in VM block execution; this keeps the operator RPC mirror
    /// aligned after commit.
    fn sync_failed_serve_slash_records(&mut self) {
        let mut mirrored = 0usize;
        for c in self.state.sample_serve().challenges_with_slash_id() {
            let Some(id) = c.slash_id else {
                continue;
            };
            if self.slash_registry.get_slash(id).is_some() {
                continue;
            }
            self.slash_registry.record_slash_with_id(
                id,
                c.provider.0,
                c.provider_penalty,
                SlashReason::BlobFailedServe,
                c.deadline_height.saturating_add(1),
                boing_primitives::PHASE12_FAILED_SERVE_APPEAL_WINDOW_BLOCKS,
            );
            mirrored = mirrored.saturating_add(1);
        }
        for s in self.state.slash_appeals().list_slashes() {
            let reason = match &s.reason {
                boing_state::ConsensusSlashReason::Equivocation => SlashReason::Equivocation,
                boing_state::ConsensusSlashReason::Liveness => SlashReason::Liveness,
                boing_state::ConsensusSlashReason::Fraud => SlashReason::Fraud,
                boing_state::ConsensusSlashReason::BlobFailedServe => continue,
                boing_state::ConsensusSlashReason::Other(x) => SlashReason::Other(x.clone()),
            };
            if matches!(s.reason, boing_state::ConsensusSlashReason::Equivocation) {
                self.slashed_equivocations
                    .insert((s.account, s.block_height), s.id);
            }
            if self.slash_registry.get_slash(s.id).is_some() {
                continue;
            }
            self.slash_registry.record_slash_with_id(
                s.id,
                s.account.0,
                s.amount,
                reason,
                s.block_height,
                s.appeal_deadline.saturating_sub(s.block_height),
            );
            mirrored = mirrored.saturating_add(1);
        }
        if mirrored > 0 {
            self.persist_slash_registry();
        }
    }

    /// Prove + gossip local ECVRF for the current consensus round when VRF leader mode is on.
    pub fn maybe_publish_vrf_proof_for_current_round(&mut self) {
        if self.consensus.leader_election() != boing_consensus::LeaderElection::Vrf {
            return;
        }
        let Some(ref key) = self.validator_signing_key else {
            return;
        };
        let round = self.consensus.round();
        let Ok(proof) = VrfProofGossip::prove(round, key) else {
            return;
        };
        if !self
            .consensus
            .insert_vrf_proof(proof.validator, proof.round, proof.vrf.clone())
        {
            return;
        }
        let _ = self.p2p.broadcast_vrf_proof(&proof);
    }

    /// Apply a verified gossiped ECVRF proof (P2P edge already verified).
    pub fn on_vrf_proof(&mut self, proof: VrfProofGossip) -> bool {
        // Cheap round-window check before the second signature verification.
        if !self.consensus.vrf_round_in_window(proof.round) {
            return false;
        }
        if !proof.verify() {
            return false;
        }
        self.consensus
            .insert_vrf_proof(proof.validator, proof.round, proof.vrf)
    }

    /// Refresh consensus validators from stake when configured and `committed_height` is an epoch
    /// boundary at/after activation (see [`crate::stake_validator_set`]). Deterministic: no node-local input.
    fn maybe_refresh_stake_validators(&mut self, committed_height: u64) {
        let Some(cfg) = self.stake_validator_set.clone() else {
            return;
        };
        if !cfg.is_refresh_height(committed_height) {
            return;
        }
        // `min_stake` is configured in whole BOING; compare in ledger units.
        let mut cfg = cfg;
        cfg.min_stake = self
            .executor
            .denomination_at(committed_height)
            .scale(cfg.min_stake);
        let next = crate::stake_validator_set::next_validator_set(
            &self.state,
            &cfg,
            self.consensus.validators(),
            committed_height,
            self.liveness_v2_jail_from(),
        );
        if let Some(ref p) = self.persistence {
            if let Err(e) = p.save_stake_validator_set(committed_height, &next) {
                logging::log_persistence_warn("save_stake_validator_set", &e);
            }
        }
        if next.as_slice() == self.consensus.validators() {
            return;
        }
        let local = self.producer.proposer();
        info!(
            "Stake validator set refresh at height={}: n={} local_in_set={}",
            committed_height,
            next.len(),
            next.contains(&local)
        );
        self.consensus.set_validators(next);
        self.maybe_publish_vrf_proof_for_current_round();
    }

    /// First height from which v2 liveness slashes jail a validator out of the stake set: where
    /// both liveness slashing and consensus v2 are on and this node runs the v2 leader schedule.
    /// `None` = no jail (open mode, v1 consensus, or liveness slashing off).
    pub fn liveness_v2_jail_from(&self) -> Option<u64> {
        let vm = self.executor.vm();
        vm.liveness_v2_schedule()?;
        Some(vm.liveness_slash_from()?.max(vm.consensus_v2_from()?))
    }

    /// After a restart, re-apply the stake-derived set that was active at the tip. Uses the set persisted
    /// at the last epoch boundary; if it is missing (e.g. first start with stake mode on an advanced chain)
    /// it is recomputed from the current committed state and a warning is logged. Returns the applied set.
    pub fn restore_stake_validator_set(&mut self) -> Option<Vec<AccountId>> {
        let mut cfg = self.stake_validator_set.clone()?;
        let tip = self.chain.height();
        cfg.min_stake = self.executor.denomination_at(tip).scale(cfg.min_stake);
        let boundary = cfg.last_refresh_height(tip)?;
        let persisted = self
            .persistence
            .as_ref()
            .and_then(|p| p.load_stake_validator_set().ok().flatten())
            .filter(|(h, set)| *h == boundary && !set.is_empty())
            .map(|(_, set)| set);
        let set = match persisted {
            Some(set) => set,
            None => {
                tracing::warn!(
                    "stake validator set for boundary {} not persisted; recomputing from state at tip {} (peers must agree)",
                    boundary,
                    tip
                );
                crate::stake_validator_set::next_validator_set(
                    &self.state,
                    &cfg,
                    self.consensus.validators(),
                    boundary,
                    self.liveness_v2_jail_from(),
                )
            }
        };
        if set.as_slice() != self.consensus.validators() {
            info!(
                "Restored stake validator set (boundary {}): n={}",
                boundary,
                set.len()
            );
            self.consensus.set_validators(set.clone());
        }
        Some(set)
    }

    /// Apply any buffered votes for the current pending proposal; returns commit hash if quorum hit.
    fn drain_early_votes_for_pending(&mut self, block_hash: Hash) -> Option<Hash> {
        let round = self.consensus.round();
        let voters = self
            .early_votes
            .remove(&(round, block_hash))
            .unwrap_or_default();
        for voter in voters {
            match self.consensus.vote(block_hash, voter) {
                Ok(Some(h)) => {
                    if let Some(pending) = self.pending_commit.take() {
                        if pending.block.hash() == h {
                            return Some(self.commit_pending(pending));
                        }
                        self.pending_commit = Some(pending);
                    }
                    return None;
                }
                Ok(None) => {}
                Err(_) => {}
            }
        }
        None
    }

    /// Cast a local vote for the pending block; broadcast a signed vote when a key is configured.
    /// Returns the committed hash when quorum is reached.
    fn vote_locally_and_maybe_broadcast(&mut self, block_hash: Hash) -> Option<Hash> {
        let voter = self.producer.proposer();
        let round = self.consensus.round();
        if !self.consensus.validators().contains(&voter) {
            return None; // follower / not-yet-admitted open candidate
        }
        if self.last_local_vote_round == Some(round) {
            // Already voted this round (e.g. for a proposal an anchor fallback replaced). Voting again
            // would be equivocation; anchor quorum does not need our vote.
            return None;
        }
        match self.consensus.vote(block_hash, voter) {
            Ok(committed) => {
                self.last_local_vote_round = Some(round);
                if let Some(ref key) = self.validator_signing_key {
                    let vote = ConsensusVote::sign(round, block_hash, key);
                    self.note_signed_vote_and_maybe_slash(&vote);
                    let _ = self.p2p.broadcast_vote(&vote);
                }
                if let Some(h) = committed {
                    if let Some(pending) = self.pending_commit.take() {
                        if pending.block.hash() == h {
                            return Some(self.commit_pending(pending));
                        }
                        // Hash mismatch — restore pending (should not happen).
                        self.pending_commit = Some(pending);
                    }
                }
                None
            }
            Err(e) => {
                boing_telemetry::component_warn(
                    "boing_node::node",
                    "consensus",
                    "local_vote_failed",
                    e,
                );
                None
            }
        }
    }

    /// Apply a verified consensus vote from the network. Commits when quorum is reached.
    pub fn on_consensus_vote(&mut self, vote: ConsensusVote) -> Option<Hash> {
        if self.consensus_v2_active() {
            return None; // legacy votes decide nothing from the consensus v2 activation height
        }
        if vote.verify().is_err() {
            return None;
        }
        if !self.consensus.validators().contains(&vote.validator) {
            return None;
        }
        // Detect conflicting signed votes even before / without a matching pending proposal.
        self.note_signed_vote_and_maybe_slash(&vote);

        // Buffer votes that arrive before we have a matching pending proposal.
        let have_pending = self
            .pending_commit
            .as_ref()
            .map(|p| p.block.hash() == vote.block_hash)
            .unwrap_or(false);
        if !have_pending || self.consensus.round() != vote.round {
            if self.consensus.round() == vote.round || self.consensus.pending_block().is_none() {
                // Bound idle growth (audit #61 item 19): ignore far-future rounds and cap entries.
                const MAX_EARLY_AHEAD: u64 = 8;
                const MAX_EARLY_ENTRIES: usize = 4096;
                let tip_round = self.consensus.round();
                if vote.round > tip_round.saturating_add(MAX_EARLY_AHEAD) {
                    return None;
                }
                if vote.round + 64 < tip_round {
                    return None;
                }
                if self.early_votes.len() >= MAX_EARLY_ENTRIES
                    && !self
                        .early_votes
                        .contains_key(&(vote.round, vote.block_hash))
                {
                    let keep_from = tip_round.saturating_sub(64);
                    self.early_votes.retain(|(r, _), _| *r >= keep_from);
                    if self.early_votes.len() >= MAX_EARLY_ENTRIES {
                        return None;
                    }
                }
                self.early_votes
                    .entry((vote.round, vote.block_hash))
                    .or_default()
                    .push(vote.validator);
            }
            return None;
        }
        match self.consensus.vote(vote.block_hash, vote.validator) {
            Ok(Some(h)) => {
                if let Some(pending) = self.pending_commit.take() {
                    if pending.block.hash() == h {
                        return Some(self.commit_pending(pending));
                    }
                    self.pending_commit = Some(pending);
                }
                None
            }
            Ok(None) => None,
            Err(boing_consensus::ConsensusError::Equivocation { .. }) => {
                // Report tx already queued via note_signed_vote_and_maybe_slash when evidence exists.
                None
            }
            Err(e) => {
                boing_telemetry::component_warn(
                    "boing_node::node",
                    "consensus",
                    "peer_vote_failed",
                    e,
                );
                None
            }
        }
    }

    /// Queue a consensus-ordered [`TransactionPayload::ReportEquivocation`] for the next block.
    ///
    /// Does **not** mutate committed [`StateStore`] stake or the consensus slash-appeal book —
    /// those updates happen only during block execution so every validator replays the same root.
    /// Deduped per `(validator, round)`. Returns `true` when this node newly accepted the evidence
    /// (for gossip rebroadcast).
    fn queue_equivocation_report(&mut self, evidence: EquivocationEvidence) -> bool {
        // Before the activation height the report tx would only fail in block execution.
        if !self
            .executor
            .vm()
            .equivocation_slash_active(self.chain.height().saturating_add(1))
        {
            return false;
        }
        if evidence.verify().is_err() {
            return false;
        }
        let validator = evidence.validator();
        let round = evidence.round();
        let key = (validator, round);
        if self.slashed_equivocations.contains_key(&key) {
            return false;
        }
        if let Some(existing) = self
            .state
            .slash_appeals()
            .find_equivocation_at_round(&validator, round)
        {
            self.slashed_equivocations.insert(key, existing.id);
            return false;
        }
        // Mark in-flight (slash_id filled after the report tx commits).
        self.slashed_equivocations.insert(key, 0);

        let Some(ref sk) = self.validator_signing_key else {
            info!(
                "Equivocation evidence queued (no local signing key): validator={} round={}",
                hex::encode(validator.0),
                round
            );
            return true;
        };
        let sender = AccountId(sk.verifying_key().to_bytes());
        let chain_nonce = self.state.get(&sender).map(|s| s.nonce).unwrap_or(0);
        let nonce = self.mempool.suggested_next_nonce(sender, chain_nonce);
        let slash_id = self.state.slash_appeals().peek_next_slash_id();
        let slash_escrow = boing_tokenomics::slash_escrow_account(slash_id);
        let tx = Transaction {
            nonce,
            sender,
            payload: TransactionPayload::ReportEquivocation {
                evidence: evidence.clone(),
            },
            access_list: AccessList::new(
                vec![sender, validator, slash_escrow],
                vec![sender, validator, slash_escrow],
            ),
        };
        let signed = SignedTransaction::new(tx, sk);
        let policy = self.refresh_tx_sig_policy();
        match self.mempool.insert_with_policy(signed, policy) {
            Ok(()) => {
                info!(
                    "Equivocation report tx queued: validator={} round={}",
                    hex::encode(validator.0),
                    round
                );
                true
            }
            Err(MempoolError::Duplicate) => true,
            Err(e) => {
                self.slashed_equivocations.remove(&key);
                boing_telemetry::component_warn(
                    "boing_node::node",
                    "consensus",
                    "equivocation_report_mempool",
                    e,
                );
                false
            }
        }
    }

    /// Submit an appeal for a recorded slash (must be within the appeal window at current chain height).
    ///
    /// **Deprecated for FailedServe / equivocation / liveness:** prefer consensus tx
    /// `SubmitSlashAppeal` (index 30). This RPC only mutates the node-local `SlashRegistry` mirror.
    /// Fail-closed when the consensus book already owns `slash_id` (audit M16).
    pub fn submit_slash_appeal(
        &mut self,
        slash_id: u64,
        evidence: Vec<u8>,
    ) -> Result<u64, SlashingError> {
        if self.state.slash_appeals().get_slash(slash_id).is_some() {
            return Err(SlashingError::ConsensusBookOwnsSlash);
        }
        let id = self
            .slash_registry
            .submit_appeal(slash_id, evidence, self.chain.height())?;
        self.persist_slash_registry();
        Ok(id)
    }

    /// Resolve a pending **local-mirror** appeal. Does **not** mutate committed [`StateStore`].
    ///
    /// Stake / balance restore must use consensus txs `ResolveSlashAppeal` (31) /
    /// `ResolveSlashAppealAttested` (32) so every validator replays the same economics.
    /// Fail-closed when the consensus book owns the appeal's `slash_id` (audit M16).
    pub fn resolve_slash_appeal(
        &mut self,
        appeal_id: u64,
        approved: bool,
    ) -> Result<u128, SlashingError> {
        let slash_id = self
            .slash_registry
            .get_appeal(appeal_id)
            .map(|a| a.slash_id)
            .ok_or(SlashingError::AppealNotFound)?;
        if self.state.slash_appeals().get_slash(slash_id).is_some() {
            return Err(SlashingError::ConsensusBookOwnsSlash);
        }
        self.slash_registry.resolve_appeal(appeal_id, approved)?;
        self.persist_slash_registry();
        // Never credit StateStore from operator RPC — that diverged state roots across nodes.
        Ok(0)
    }

    /// Apply verified gossiped equivocation evidence (queue report tx + optional rebroadcast).
    pub fn on_equivocation_evidence(&mut self, evidence: EquivocationEvidence) -> bool {
        if evidence.verify().is_err() {
            return false;
        }
        if !self.consensus.validators().contains(&evidence.validator()) {
            return false;
        }
        let queued = self.queue_equivocation_report(evidence.clone());
        if queued {
            let _ = self.p2p.broadcast_equivocation(&evidence);
        }
        queued
    }

    /// Remember a signed vote; if it conflicts with a prior vote, queue a report and gossip evidence.
    fn note_signed_vote_and_maybe_slash(&mut self, vote: &ConsensusVote) {
        let key = (vote.round, vote.validator);
        if let Some(prev) = self.observed_votes.get(&key) {
            if prev.block_hash != vote.block_hash {
                if let Ok(ev) = EquivocationEvidence::try_from_votes(prev.clone(), vote.clone()) {
                    if self.queue_equivocation_report(ev.clone()) {
                        let _ = self.p2p.broadcast_equivocation(&ev);
                    }
                }
            }
            return;
        }
        self.observed_votes.insert(key, vote.clone());
    }

    /// Validate a network block, enter voting, self-vote, and commit on quorum.
    /// Does **not** append until consensus quorum (unlike the former immediate-import path).
    pub fn handle_network_block(
        &mut self,
        block: &boing_primitives::Block,
    ) -> Result<Option<Hash>, BlockValidationError> {
        if self.consensus_v2_active_for(block.header.height) {
            // Consensus v2 heights are proposed with signed `ConsensusMsgV2::Proposal`s only.
            return Err(BlockValidationError::ExecutionFailed(
                "legacy block gossip is not accepted at consensus v2 heights".into(),
            ));
        }
        let (latest_hash, height) = (self.chain.latest_hash(), self.chain.height());
        let parent_timestamp = self.chain.tip_timestamp();
        let (new_state, receipts) = import_block(
            block,
            latest_hash,
            height,
            &self.state,
            &self.consensus,
            &self.executor,
            parent_timestamp,
        )?;

        if let Err(e) = self.consensus.accept_proposal(block.clone()) {
            return Err(BlockValidationError::ExecutionFailed(e.to_string()));
        }

        // A higher-view replacement supersedes any prior pending vote at this height.
        if self.last_local_vote_round == Some(block.header.height)
            && self
                .pending_commit
                .as_ref()
                .map(|p| p.block.hash() != block.hash())
                .unwrap_or(false)
        {
            self.last_local_vote_round = None;
        }
        self.pending_commit = Some(PendingCommit {
            block: block.clone(),
            receipts,
            new_state,
        });
        self.pending_since = Some(Instant::now());

        let block_hash = block.hash();
        if let Some(h) = self.vote_locally_and_maybe_broadcast(block_hash) {
            return Ok(Some(h));
        }
        Ok(self.drain_early_votes_for_pending(block_hash))
    }

    /// Catch-up import for blocks fetched via block-sync (votes for that round may already be gone).
    /// Validates and appends immediately, then aligns the consensus round.
    ///
    /// **Security (review 2026-11):** a catch-up block carries no commit certificate and the header's
    /// `proposer` is not signed, so any peer answering a sync request can fabricate an executable
    /// block "proposed" by the scheduled leader. Operators pin sync to trusted peers with
    /// `BOING_SYNC_TRUSTED_PEERS`. Independently, the **sole** validator of a single-validator set
    /// refuses a catch-up block that names it as proposer unless it holds its own signed vote for
    /// that block: every legitimate block of such a network is one it produced and voted for, so a
    /// block it never voted for is a forgery (and would otherwise be appended without quorum).
    pub fn import_network_block_catchup(
        &mut self,
        block: &boing_primitives::Block,
    ) -> Result<(), BlockValidationError> {
        if self.consensus_v2_active_for(block.header.height) {
            // Security review C1: from v2 a synced block needs its commit certificate
            // (see `on_synced_block_v2` / `on_synced_commit_cert`).
            return Err(BlockValidationError::MissingCommitCert);
        }
        let local = self.producer.proposer();
        if self.validator_signing_key.is_some()
            && self.consensus.validators() == [local]
            && block.header.proposer == local
        {
            let voted = self
                .observed_votes
                .get(&(block.header.height, local))
                .is_some_and(|v| v.block_hash == block.hash());
            if !voted {
                return Err(BlockValidationError::ForgedOwnProposal);
            }
        }
        let (latest_hash, height) = (self.chain.latest_hash(), self.chain.height());
        let parent_timestamp = self.chain.tip_timestamp();
        let (new_state, receipts) = crate::block_validation::import_block_catchup(
            block,
            latest_hash,
            height,
            &self.state,
            &self.consensus,
            &self.executor,
            parent_timestamp,
        )?;
        self.state = new_state;
        self.chain
            .append(block.clone())
            .expect("block chains (validated by import_block)");
        self.consensus
            .sync_round(block.header.height.saturating_add(1));
        self.pending_commit = None;
        self.pending_since = None;
        self.prune_mempool_after_commit(block);
        for r in &receipts {
            crate::receipt_retention::index_receipt(&mut self.receipts, r.clone());
        }
        self.persist_block_and_state(block, &receipts);
        self.prune_receipts_if_due(block.header.height);
        self.refresh_native_aggregates();
        self.emit_head_subscriber_event();
        self.maybe_refresh_stake_validators(block.header.height);
        self.sync_open_validator_set();
        self.sync_failed_serve_slash_records();
        self.maybe_publish_vrf_proof_for_current_round();
        Ok(())
    }

    /// Import a gossiped block via the quorum path ([`Self::handle_network_block`]).
    pub fn import_network_block(
        &mut self,
        block: &boing_primitives::Block,
    ) -> Result<(), BlockValidationError> {
        self.handle_network_block(block).map(|_| ())
    }

    /// Submit a signed intent for solver fulfillment.
    pub fn submit_intent(
        &self,
        signed: boing_primitives::SignedIntent,
    ) -> Result<boing_primitives::Hash, crate::intent_pool::IntentPoolError> {
        self.intent_pool.submit(signed)
    }

    /// State-free-of-clone admission gates, run before any snapshot-based dry run so that spam from
    /// throwaway keys costs a hash lookup instead of an O(state) clone + VM execution:
    ///
    /// * the sender must have an account (the VM answers `AccountNotFound` otherwise: such a tx
    ///   occupies a mempool / block slot and can neither pay a fee nor consume its nonce);
    /// * the tx nonce must not be below the account nonce (it can never execute), nor more than
    ///   [`crate::mempool::MAX_NONCE_AHEAD`] above it (it could only sit in the pool); nearer
    ///   future nonces stay admitted and queue behind earlier txs;
    /// * once the failed-tx fee is active, the balance must cover that fee (otherwise the tx cannot
    ///   pay for a failed execution either).
    ///
    /// Skipped at the redenomination height (balances change unit there; the full dry run handles it).
    fn precheck_sender_viable(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        let next = self.chain.height().saturating_add(1);
        let Some(acct) = self.state.get(&signed.tx.sender) else {
            return Err(MempoolError::UnknownSender);
        };
        if signed.tx.nonce < acct.nonce {
            return Err(MempoolError::StaleNonce {
                expected: acct.nonce,
                got: signed.tx.nonce,
            });
        }
        if signed.tx.nonce > acct.nonce.saturating_add(crate::mempool::MAX_NONCE_AHEAD) {
            return Err(MempoolError::NonceTooFarAhead {
                expected: acct.nonce,
                got: signed.tx.nonce,
                max_ahead: crate::mempool::MAX_NONCE_AHEAD,
            });
        }
        if self.executor.redenomination_height() != Some(next)
            && self.executor.failed_tx_fee_active(next)
        {
            let (policy, _) = self.executor.fee_rule_at(next);
            let need = boing_execution::failed_tx_fee_amount_in(
                &policy,
                self.executor.denomination_at(next),
            );
            if acct.balance < need {
                return Err(MempoolError::InsufficientFee {
                    have: acct.balance,
                    need,
                });
            }
        }
        Ok(())
    }

    /// Transfer admission without a state clone. Same decision as
    /// [`Self::precheck_sender_can_pay_fee_full`] (covered by a differential test): a transfer the VM
    /// would reject for nonce / amount is admitted (it fails in-block and pays the failed-tx fee);
    /// one that would execute must leave the sender able to pay the fee + tip.
    #[doc(hidden)] // public only so the differential test in tests/admission_gates.rs can call it
    pub fn precheck_transfer_fast(
        &self,
        signed: &SignedTransaction,
        to: &AccountId,
        amount: u128,
    ) -> Result<(), MempoolError> {
        let next = self.chain.height().saturating_add(1);
        let (nonce, have) = self
            .state
            .get(&signed.tx.sender)
            .map(|s| (Some(s.nonce), s.balance))
            .unwrap_or((None, 0));
        let policy = self.executor.fee_policy();
        if signed.priority_tip == 0
            && policy.execution_gas_waived()
            && policy.free_tx_min_balance > 0
            && have < policy.free_tx_min_balance
        {
            return Err(MempoolError::FreeTxBalanceGate {
                have,
                need: policy.free_tx_min_balance,
            });
        }
        if nonce != Some(signed.tx.nonce) || have < amount {
            return Ok(()); // the VM rejects it: admitted, fails in-block
        }
        let need = self
            .executor
            .network_fee_at(boing_execution::GAS_PER_TRANSFER, &signed.tx.payload, next)
            .saturating_add(signed.priority_tip);
        let remaining = if *to == signed.tx.sender {
            have
        } else {
            have - amount
        };
        if remaining < need {
            return Err(MempoolError::InsufficientFee { have, need });
        }
        Ok(())
    }

    /// True when fee admission needs a state snapshot + VM dry-run (not the transfer fast path).
    fn fee_precheck_is_expensive(&self, signed: &SignedTransaction) -> bool {
        match &signed.tx.payload {
            TransactionPayload::Transfer { .. } => {
                self.executor.redenomination_height() == Some(self.chain.height().saturating_add(1))
            }
            _ => true,
        }
    }

    /// Dry-run execution fee vs committed balance so underfunded deploys are rejected at submit
    /// instead of stalling block production.
    fn precheck_sender_can_pay_fee(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        if self.mempool.contains_tx_id(&signed.tx.id()) {
            return Err(MempoolError::Duplicate);
        }
        if let TransactionPayload::Transfer { to, amount } = &signed.tx.payload {
            if self.executor.redenomination_height() != Some(self.chain.height().saturating_add(1))
            {
                return self.precheck_transfer_fast(signed, to, *amount);
            }
        }
        self.precheck_sender_can_pay_fee_full(signed)
    }

    /// Reference (snapshot + VM dry run) form of [`Self::precheck_sender_can_pay_fee`].
    #[doc(hidden)]
    pub fn precheck_sender_can_pay_fee_full(
        &self,
        signed: &SignedTransaction,
    ) -> Result<(), MempoolError> {
        let mut state_copy = self.state.snapshot();
        let height = self.chain.height();
        self.executor
            .prepare_state_for_height(height.saturating_add(1), &mut state_copy);
        let have = state_copy
            .get(&signed.tx.sender)
            .map(|s| s.balance)
            .unwrap_or(0);
        let ts = self
            .chain
            .get_block_by_height(height)
            .map(|b| b.header.timestamp)
            .unwrap_or(0);
        let vm = self.admission_vm();
        let exec_ctx = boing_execution::VmExecutionContext {
            block_height: height.saturating_add(1),
            block_timestamp: ts,
            native_value: false, // set by the VM from the height
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: false,
            qa_canonical: false,
            execution_safety: false,
        };
        let policy = self.executor.fee_policy();
        // Free-path balance gate (anti-spam): zero-tip txs when execution gas is waived.
        if signed.priority_tip == 0
            && policy.execution_gas_waived()
            && policy.free_tx_min_balance > 0
            && have < policy.free_tx_min_balance
        {
            return Err(MempoolError::FreeTxBalanceGate {
                have,
                need: policy.free_tx_min_balance,
            });
        }
        // Up-front VM gas rule (internal review 2026-11, VM-2): refuse at submit what the block would
        // fail before running, and never dry-run 40M gas of VM work for a sender who cannot pay it.
        let next = height.saturating_add(1);
        if self.executor.vm_gas_upfront_active(next) {
            if let Some(max_gas) = boing_execution::max_vm_gas_declared(
                &signed.tx.payload,
                vm.call_gas_limit(),
                signed.gas_limit,
            ) {
                let nonce_ok = state_copy
                    .get(&signed.tx.sender)
                    .is_some_and(|s| s.nonce == signed.tx.nonce);
                let need = self
                    .executor
                    .network_fee_at(max_gas, &signed.tx.payload, next)
                    .saturating_add(signed.priority_tip)
                    .saturating_add(signed.tx.payload.native_transfer_total());
                if nonce_ok && have < need {
                    return Err(MempoolError::InsufficientFee { have, need });
                }
            }
        }
        if let (Ok(out), _) = vm.execute_with_context_metered_limit(
            &signed.tx,
            &mut state_copy,
            exec_ctx,
            signed.gas_limit,
        ) {
            let need = self
                .executor
                .network_fee_at(out.gas_used, &signed.tx.payload, height.saturating_add(1))
                .saturating_add(signed.priority_tip);
            let remaining = state_copy
                .get(&signed.tx.sender)
                .map(|s| s.balance)
                .unwrap_or(0);
            if remaining < need {
                return Err(MempoolError::InsufficientFee { have, need });
            }
        }
        Ok(())
    }

    /// Open validator txs are admitted only when open mode is configured and active at the next height,
    /// and only if they would execute (bad node signature, duplicates, wrong owner, cooldown → rejected
    /// up front instead of wasting a block slot). Keeps pre-activation chains free of the new variants.
    fn precheck_open_validator_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        if !matches!(
            signed.tx.payload,
            TransactionPayload::ValidatorRegister { .. }
                | TransactionPayload::ValidatorDeregister { .. }
                | TransactionPayload::ValidatorUnjail { .. }
        ) {
            return Ok(());
        }
        let mut state_copy = self.state.snapshot();
        self.executor
            .prepare_state_for_height(self.chain.height().saturating_add(1), &mut state_copy);
        if state_copy.open_validator_params().is_none() {
            state_copy.set_open_validator_params(self.open_validator_params.clone());
        }
        let exec_ctx = boing_execution::VmExecutionContext {
            block_height: self.chain.height().saturating_add(1),
            block_timestamp: 0,
            native_value: false, // set by the VM from the height
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: false,
            qa_canonical: false,
            execution_safety: false,
        };
        let vm = self.admission_vm();
        match vm.execute_with_context(&signed.tx, &mut state_copy, exec_ctx) {
            Ok(_) => Ok(()),
            Err(boing_execution::VmError::InvalidNonce { .. }) => Ok(()), // queued behind earlier txs
            Err(e) => Err(MempoolError::OpenValidatorRejected(e.to_string())),
        }
    }

    /// PutBlob / BlobAnnounce / renew / sample admitted only when media blobs are active.
    fn precheck_media_blob_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        let next = self.chain.height().saturating_add(1);
        let require_active = || -> Result<(), MempoolError> {
            if !self.executor.vm().media_blobs_active(next) {
                return Err(MempoolError::MediaBlobRejected(format!(
                    "media blobs not active (activation={:?})",
                    self.executor.vm().media_blobs_from()
                )));
            }
            Ok(())
        };
        match &signed.tx.payload {
            TransactionPayload::PutBlob {
                retention,
                content_type,
                data,
            } => {
                require_active()?;
                let max = self.executor.vm().media_blob_max_bytes(next);
                if let Err(e) = boing_primitives::validate_put_blob_with_cap(
                    *retention,
                    content_type,
                    data,
                    max,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
            }
            TransactionPayload::BlobAnnounce {
                blob_id,
                size,
                retention,
                content_type,
            } => {
                require_active()?;
                let max = self.executor.vm().media_blob_max_bytes(next);
                if let Err(e) = boing_primitives::validate_blob_announce_with_cap(
                    blob_id,
                    *size,
                    *retention,
                    content_type,
                    max,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
            }
            TransactionPayload::RenewMediaBlobPin {
                blob_id,
                size,
                extend_blocks,
            } => {
                require_active()?;
                if let Err(e) =
                    boing_primitives::validate_renew_media_blob_pin(blob_id, *size, *extend_blocks)
                {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
                if let Some(store) = self.media_blob_store() {
                    match store.get_meta(blob_id) {
                        Some(m) if m.size == *size => {}
                        Some(_) => {
                            return Err(MempoolError::MediaBlobRejected(
                                "renew size does not match sidecar meta".into(),
                            ));
                        }
                        None => {
                            return Err(MempoolError::MediaBlobRejected(
                                "renew target blob not in sidecar".into(),
                            ));
                        }
                    }
                }
            }
            TransactionPayload::PayBlobSample {
                blob_id,
                chunk_index,
                chunk_count,
            } => {
                require_active()?;
                let max_chunks = boing_primitives::media_blob_max_das_chunks_at(
                    next,
                    self.executor.vm().media_blobs_phase7_cap_from(),
                );
                if let Err(e) = boing_primitives::validate_pay_blob_sample_with_max_chunks(
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    max_chunks,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
            }
            TransactionPayload::RegisterBlobSampleOffer {
                blob_id,
                chunk_index,
                chunk_count,
                ask_fee,
                expires_at_height,
            } => {
                require_active()?;
                if let Err(e) = boing_primitives::validate_register_blob_sample_offer(
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    *ask_fee,
                    *expires_at_height,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
            }
            TransactionPayload::SettleBlobSampleMatch {
                blob_id,
                chunk_index,
                chunk_count,
                provider,
            } => {
                require_active()?;
                let max_chunks = boing_primitives::media_blob_max_das_chunks_at(
                    next,
                    self.executor.vm().media_blobs_phase7_cap_from(),
                );
                if let Err(e) = boing_primitives::validate_pay_blob_sample_with_max_chunks(
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    max_chunks,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
                let tip = self.chain.height();
                // Prefer SMT-resident book (Phase 9); soft-fallback to sidecar replay book.
                if let Some(o) = self
                    .state
                    .sample_offers()
                    .get(blob_id, *chunk_index, provider)
                {
                    if o.chunk_count != *chunk_count {
                        return Err(MempoolError::MediaBlobRejected(
                            "settle chunk_count does not match registered offer".into(),
                        ));
                    }
                    if o.is_expired(tip) {
                        return Err(MempoolError::MediaBlobRejected(
                            "sample offer expired".into(),
                        ));
                    }
                } else if let Some(store) = self.media_blob_store() {
                    let on = store.onchain_sample_market_snapshot();
                    if let Some(o) = on.best_offer(blob_id, *chunk_index, tip) {
                        if &o.provider == provider && o.is_expired(tip) {
                            return Err(MempoolError::MediaBlobRejected(
                                "sample offer expired".into(),
                            ));
                        }
                    }
                }
            }
            TransactionPayload::CancelBlobSampleOffer {
                blob_id,
                chunk_index,
            } => {
                require_active()?;
                if self
                    .state
                    .sample_offers()
                    .get(blob_id, *chunk_index, &signed.tx.sender)
                    .is_none()
                {
                    return Err(MempoolError::MediaBlobRejected(
                        "no matching sample offer to cancel".into(),
                    ));
                }
            }
            TransactionPayload::ChallengeBlobSampleServe {
                blob_id,
                chunk_index,
                chunk_count,
                provider,
            } => {
                require_active()?;
                let max_chunks = boing_primitives::media_blob_max_das_chunks_at(
                    next,
                    self.executor.vm().media_blobs_phase7_cap_from(),
                );
                if let Err(e) = boing_primitives::validate_pay_blob_sample_with_max_chunks(
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    max_chunks,
                ) {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
                if provider == &signed.tx.sender {
                    return Err(MempoolError::MediaBlobRejected(
                        "cannot challenge own sample serve".into(),
                    ));
                }
                let bond = boing_primitives::PHASE11_SERVE_CHALLENGE_BOND;
                let penalty = boing_primitives::PHASE11_FAILED_SERVE_PENALTY;
                let challenger_bal = self
                    .state
                    .get(&signed.tx.sender)
                    .map(|s| s.balance)
                    .unwrap_or(0);
                if challenger_bal < bond {
                    return Err(MempoolError::MediaBlobRejected(
                        "insufficient balance for serve-challenge bond".into(),
                    ));
                }
                let provider_bal = self.state.get(provider).map(|s| s.balance).unwrap_or(0);
                if provider_bal < penalty {
                    return Err(MempoolError::MediaBlobRejected(
                        "provider balance below FailedServe penalty".into(),
                    ));
                }
                if !self.state.sample_offers().has_settle_receipt(
                    blob_id,
                    *chunk_index,
                    provider,
                    &signed.tx.sender,
                ) {
                    return Err(MempoolError::MediaBlobRejected(
                        "challenge requires prior SettleBlobSampleMatch".into(),
                    ));
                }
            }
            TransactionPayload::RespondBlobSampleServe {
                blob_id,
                chunk_index,
                challenger,
                ..
            } => {
                require_active()?;
                if self
                    .state
                    .sample_serve()
                    .get(blob_id, *chunk_index, &signed.tx.sender, challenger)
                    .is_none()
                {
                    return Err(MempoolError::MediaBlobRejected(
                        "no matching open serve challenge".into(),
                    ));
                }
            }
            // Phase 15: Submit/Resolve always admitted (not gated on media-blobs activation) so
            // equivocation/liveness appeals work when media is inactive.
            TransactionPayload::SubmitSlashAppeal { slash_id, evidence } => {
                if evidence.len() > boing_primitives::PHASE14_MAX_APPEAL_EVIDENCE_BYTES {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "appeal evidence exceeds max {} bytes",
                        boing_primitives::PHASE14_MAX_APPEAL_EVIDENCE_BYTES
                    )));
                }
                if self.state.slash_appeals().get_slash(*slash_id).is_none() {
                    return Err(MempoolError::MediaBlobRejected(
                        "slash record not found in consensus appeal book".into(),
                    ));
                }
            }
            TransactionPayload::ResolveSlashAppeal { .. } => {
                if !self.consensus.validators().contains(&signed.tx.sender) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppeal requires a consensus validator".into(),
                    ));
                }
                // Phase 19/31/32: reject unattested 31 early when multi-pin requires attested
                // or BLS aggregate (flip active).
                let next = self.chain.height().saturating_add(1);
                let flip_from = self.executor.vm().bls_committee_flip_from();
                let pinned_len = self
                    .state
                    .slash_appeal_resolvers()
                    .map(|s| s.len())
                    .unwrap_or(0);
                if boing_primitives::phase32_committee_requires_bls_aggregate(
                    pinned_len, next, flip_from,
                ) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppeal (31) rejected when BLS committee flip active and |slash_appeal_resolvers| > 1; use ResolveSlashAppealBlsAggregate (33)"
                            .into(),
                    ));
                }
                if boing_primitives::phase32_committee_requires_attested(
                    pinned_len, next, flip_from,
                ) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppeal (31) rejected when |slash_appeal_resolvers| > 1; use ResolveSlashAppealAttested (32)"
                            .into(),
                    ));
                }
            }
            TransactionPayload::ResolveSlashAppealAttested { .. } => {
                if !self.consensus.validators().contains(&signed.tx.sender) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppeal requires a consensus validator".into(),
                    ));
                }
                // Phase 32: when flip active, multi-pin must use BLS aggregate 33 (not Ed25519 32).
                let next = self.chain.height().saturating_add(1);
                let flip_from = self.executor.vm().bls_committee_flip_from();
                let pinned_len = self
                    .state
                    .slash_appeal_resolvers()
                    .map(|s| s.len())
                    .unwrap_or(0);
                if boing_primitives::phase32_committee_requires_bls_aggregate(
                    pinned_len, next, flip_from,
                ) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppealAttested (32) rejected when BLS committee flip active and |slash_appeal_resolvers| > 1; use ResolveSlashAppealBlsAggregate (33)"
                            .into(),
                    ));
                }
            }
            TransactionPayload::ResolveSlashAppealBlsAggregate { .. } => {
                // Node policy (2026-12-12): execution verifies the aggregate against BLS public
                // keys carried in the tx itself, and nothing binds those keys to the pinned
                // resolvers' accounts (no proof of possession, no on-chain key registry). A
                // validator could generate keys for every resolver and decide any appeal. Until
                // keys are registered on chain with a PoP, this node refuses tx 33; resolve with
                // 32 (Ed25519 ballots). Execution also fails it from
                // `ExecutionHistory::bls_aggregate_resolve_refused_from` (testnet 260,000,
                // mainnet genesis), so a producer can't slip one into its own block.
                if !BLS_AGGREGATE_RESOLVE_ADMITTED {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppealBlsAggregate (33) refused: its BLS keys are not bound to the resolvers on chain yet; use ResolveSlashAppealAttested (32)"
                            .into(),
                    ));
                }
                if !boing_primitives::PHASE32_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppealBlsAggregate (33) consensus admit not wired; use ResolveSlashAppealAttested (32)"
                            .into(),
                    ));
                }
                if let Err(e) = boing_primitives::phase32_admit_bls_aggregate_resolve_tx() {
                    return Err(MempoolError::MediaBlobRejected(e.to_string()));
                }
                if !self.consensus.validators().contains(&signed.tx.sender) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ResolveSlashAppealBlsAggregate requires a consensus validator submitter"
                            .into(),
                    ));
                }
            }
            TransactionPayload::GrantBlobDownload { blob_id, grantee } => {
                require_active()?;
                let Some(store) = self.media_blob_store() else {
                    return Err(MempoolError::MediaBlobRejected(
                        "media blob store unavailable".into(),
                    ));
                };
                let Some(meta) = store.get_meta(blob_id) else {
                    return Err(MempoolError::MediaBlobRejected(
                        "grant target blob not in sidecar".into(),
                    ));
                };
                if meta.publisher != signed.tx.sender.0 {
                    return Err(MempoolError::MediaBlobRejected(
                        "only the blob publisher may grant download access".into(),
                    ));
                }
                if grantee.0 == meta.publisher {
                    return Err(MempoolError::MediaBlobRejected(
                        "publisher already has download access".into(),
                    ));
                }
            }
            TransactionPayload::RevokeBlobDownload { blob_id, .. } => {
                require_active()?;
                let Some(store) = self.media_blob_store() else {
                    return Err(MempoolError::MediaBlobRejected(
                        "media blob store unavailable".into(),
                    ));
                };
                let Some(meta) = store.get_meta(blob_id) else {
                    return Err(MempoolError::MediaBlobRejected(
                        "revoke target blob not in sidecar".into(),
                    ));
                };
                if meta.publisher != signed.tx.sender.0 {
                    return Err(MempoolError::MediaBlobRejected(
                        "only the blob publisher may revoke download access".into(),
                    ));
                }
            }
            TransactionPayload::ReportEquivocation { evidence } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().equivocation_slash_active(next) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "ReportEquivocation not active until height {}",
                        self.executor.vm().equivocation_slash_from()
                    )));
                }
                if evidence.verify().is_err() {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportEquivocation evidence failed verification".into(),
                    ));
                }
                if !self.consensus.validators().contains(&evidence.validator()) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportEquivocation offender not in validator set".into(),
                    ));
                }
            }
            TransactionPayload::BridgeLockToBase {
                amount,
                dest_chain_id,
                dest_recipient,
            } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().bridge_active(next) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeLockToBase not active until height {}",
                        self.executor
                            .vm()
                            .bridge_from()
                            .map(|h| h.to_string())
                            .unwrap_or_else(|| "never".into())
                    )));
                }
                if *amount == 0 || *dest_recipient == [0u8; 20] {
                    return Err(MempoolError::MediaBlobRejected(
                        "BridgeLockToBase invalid amount or recipient".into(),
                    ));
                }
                let paired = self
                    .executor
                    .vm()
                    .bridge_chain_id()
                    .map(boing_primitives::bridge_paired_base_chain_id);
                if paired != Some(*dest_chain_id) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeLockToBase unsupported dest_chain_id {dest_chain_id}"
                    )));
                }
            }
            TransactionPayload::BridgeClaimFromBase {
                amount,
                source_chain_id,
                burn_id,
                burn_nonce,
                recipient,
                evidence,
            } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().bridge_active(next) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeClaimFromBase not active until height {}",
                        self.executor
                            .vm()
                            .bridge_from()
                            .map(|h| h.to_string())
                            .unwrap_or_else(|| "never".into())
                    )));
                }
                if *amount == 0 {
                    return Err(MempoolError::MediaBlobRejected(
                        "BridgeClaimFromBase amount must be > 0".into(),
                    ));
                }
                let Some(boing_chain_id) = self.executor.vm().bridge_chain_id() else {
                    return Err(MempoolError::MediaBlobRejected(
                        "BridgeClaimFromBase: bridge chain id not configured".into(),
                    ));
                };
                if boing_primitives::bridge_paired_base_chain_id(boing_chain_id) != *source_chain_id
                {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeClaimFromBase unsupported source_chain_id {source_chain_id}"
                    )));
                }
                let expected = boing_primitives::bridge_burn_signable_hash(
                    boing_chain_id,
                    *source_chain_id,
                    burn_id,
                    *burn_nonce,
                    recipient,
                    *amount,
                );
                if evidence.digest != expected {
                    return Err(MempoolError::MediaBlobRejected(
                        "BridgeClaimFromBase evidence digest mismatch".into(),
                    ));
                }
                let caps = boing_primitives::bridge_claim_caps(boing_chain_id);
                if *amount > caps.per_claim {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeClaimFromBase amount {amount} is over the per-claim limit {}",
                        caps.per_claim
                    )));
                }
            }
            TransactionPayload::BridgeSetAttestor { attestor } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().bridge_active(next) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "BridgeSetAttestor not active until height {}",
                        self.executor
                            .vm()
                            .bridge_from()
                            .map(|h| h.to_string())
                            .unwrap_or_else(|| "never".into())
                    )));
                }
                if let Err(e) = boing_primitives::check_bridge_attestor_key(attestor) {
                    return Err(MempoolError::MediaBlobRejected(e));
                }
            }
            TransactionPayload::ReportLivenessV2 { evidence } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().liveness_slash_active(next)
                    || !self.consensus_v2_active_for(next)
                    || self.executor.vm().liveness_v2_schedule().is_none()
                {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportLivenessV2 not active on this node".into(),
                    ));
                }
                if let Err(e) = evidence.check_shape() {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "ReportLivenessV2 evidence: {e}"
                    )));
                }
                if !self.consensus.validators().contains(&evidence.offender) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportLivenessV2 offender not in validator set".into(),
                    ));
                }
            }
            TransactionPayload::ReportLiveness { evidence } => {
                let next = self.chain.height().saturating_add(1);
                if !self.executor.vm().liveness_slash_active(next) {
                    return Err(MempoolError::MediaBlobRejected(format!(
                        "ReportLiveness not active until height {}",
                        self.executor
                            .vm()
                            .liveness_slash_from()
                            .map(|h| h.to_string())
                            .unwrap_or_else(|| "never".into())
                    )));
                }
                if evidence.verify().is_err() {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportLiveness evidence failed verification".into(),
                    ));
                }
                if !self.consensus.validators().contains(&evidence.validator()) {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportLiveness offender not in validator set".into(),
                    ));
                }
                if evidence.validator_count as usize != self.consensus.num_validators() {
                    return Err(MempoolError::MediaBlobRejected(
                        "ReportLiveness validator_count mismatch".into(),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Name registry txs are admitted only when the registry is configured and active at the next
    /// height, and only if they would execute (bad label, unmatured commit, taken name, not owner, rent
    /// unaffordable → rejected up front). Keeps pre-activation chains free of the new variants.
    fn precheck_name_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        if !matches!(
            signed.tx.payload,
            TransactionPayload::NameCommit { .. }
                | TransactionPayload::NameRegister { .. }
                | TransactionPayload::NameRenew { .. }
                | TransactionPayload::NameTransfer { .. }
                | TransactionPayload::NameSetTarget { .. }
                | TransactionPayload::NameSetPrimary { .. }
                | TransactionPayload::NameRelease { .. }
        ) {
            return Ok(());
        }
        let mut state_copy = self.state.snapshot();
        self.executor
            .prepare_state_for_height(self.chain.height().saturating_add(1), &mut state_copy);
        let exec_ctx = boing_execution::VmExecutionContext {
            block_height: self.chain.height().saturating_add(1),
            block_timestamp: 0,
            native_value: false, // set by the VM from the height
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: false,
            qa_canonical: false,
            execution_safety: false,
        };
        let vm = self.admission_vm();
        match vm.execute_with_context(&signed.tx, &mut state_copy, exec_ctx) {
            Ok(_) => Ok(()),
            Err(boing_execution::VmError::InvalidNonce { .. }) => Ok(()), // queued behind earlier txs
            Err(e) => Err(MempoolError::NameRejected(e.to_string())),
        }
    }

    /// Vesting and multisig txs are admitted only once their rules are active at the next height, and only if they
    /// would execute against the head state at the next block's likely time (bad terms, unknown
    /// schedule, not the beneficiary, nothing unlocked yet → rejected up front).
    fn precheck_vesting_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        if !matches!(
            signed.tx.payload,
            TransactionPayload::VestingCreate { .. }
                | TransactionPayload::VestingClaim { .. }
                | TransactionPayload::MultisigCreate { .. }
                | TransactionPayload::MultisigPropose { .. }
                | TransactionPayload::MultisigApprove { .. }
        ) {
            return Ok(());
        }
        let height = self.chain.height();
        let mut state_copy = self.state.snapshot();
        self.executor
            .prepare_state_for_height(height.saturating_add(1), &mut state_copy);
        // Judge at the time the next block would carry: the producer stamps max(now, parent + 1).
        let parent_ts = self
            .chain
            .get_block_by_height(height)
            .map(|b| b.header.timestamp)
            .unwrap_or(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let ts = now.max(parent_ts.saturating_add(1));
        let exec_ctx = boing_execution::VmExecutionContext {
            block_height: height.saturating_add(1),
            block_timestamp: ts,
            native_value: false, // set by the VM from the height
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: false,
            qa_canonical: false,
            execution_safety: false,
        };
        let vm = self.admission_vm();
        match vm.execute_with_context(&signed.tx, &mut state_copy, exec_ctx) {
            Ok(_) => Ok(()),
            Err(boing_execution::VmError::InvalidNonce { .. }) => Ok(()), // queued behind earlier txs
            Err(e @ boing_execution::VmError::Multisig(_)) => {
                Err(MempoolError::MultisigRejected(e.to_string()))
            }
            Err(e) => Err(MempoolError::VestingRejected(e.to_string())),
        }
    }

    /// Turn on the name registry with `params` (all nodes must use the same values). Call after loading
    /// persisted state; nothing changes on-chain before `params.activation_height`.
    pub fn enable_name_registry(&mut self, params: boing_state::NameRegistryParams) {
        self.state.set_name_registry_params(Some(params));
    }

    /// Switch every per-contract storage tree to full 256-bit routing from block `height` (storage-tree
    /// v2: closes the 64-bit-prefix collision). Consensus-critical: all nodes must agree, and on a live
    /// chain `height` must be in the future. Nothing changes before `height`; see
    /// `docs/STORAGE-TREE-V2-ACTIVATION.md`. Call after loading persisted state.
    pub fn enable_storage_tree_v2(&mut self, height: u64) {
        self.state.set_storage_tree_v2_activation(Some(height));
    }

    /// Switch the global account tree to full 256-bit routing from block `height` (account-tree v3,
    /// audit #61 item 30: closes the 64-bit-prefix collision between account ids). Consensus-critical:
    /// all nodes must agree, and on a live chain `height` must be in the future. Nothing changes
    /// before `height`; see `docs/ACCOUNT-TREE-V3-ACTIVATION.md`. Call after loading persisted state.
    pub fn enable_account_tree_v3(&mut self, height: u64) {
        self.state.set_account_tree_v3_activation(Some(height));
    }

    /// Enable L1 media blobs (PutBlob) from `activation_height`. All nodes must agree.
    /// Opens / keeps the sidecar when `data_dir` was configured; for in-memory tests call
    /// [`Self::attach_media_blob_store`] first if RPC getBlob is needed.
    pub fn enable_media_blobs(&mut self, activation_height: u64) {
        self.executor.set_media_blobs_from(Some(activation_height));
        self.vm.set_media_blobs_from(Some(activation_height));
    }

    /// Phase 7: raise Put/Announce max toward 256 MiB from `activation_height`.
    /// Unset / unused keeps the **16 MiB** live max (Fly boot-safe).
    pub fn enable_media_blobs_phase7_cap(&mut self, activation_height: u64) {
        self.executor
            .set_media_blobs_phase7_cap_from(Some(activation_height));
        self.vm
            .set_media_blobs_phase7_cap_from(Some(activation_height));
    }

    pub fn media_blobs_phase7_cap_activation_height(&self) -> Option<u64> {
        self.executor.vm().media_blobs_phase7_cap_from()
    }

    /// Phase 32: flip multi-pin committee verify from Ed25519 tx 32 → BLS aggregate tx 33.
    /// Unset / unused keeps Phase 31 policy (multi-pin default Ed25519 **32**).
    pub fn enable_bls_committee_flip(&mut self, activation_height: u64) {
        self.executor
            .set_bls_committee_flip_from(Some(activation_height));
        self.vm.set_bls_committee_flip_from(Some(activation_height));
    }

    /// Enable governance consensus txs (indices 37–39) from `activation_height`.
    /// All nodes must agree. See `docs/GOVERNANCE-CONSENSUS-TX-ACTIVATION.md`.
    pub fn enable_governance_consensus_txs(&mut self, activation_height: u64) {
        self.executor
            .set_governance_consensus_from(Some(activation_height));
        self.vm
            .set_governance_consensus_from(Some(activation_height));
    }

    pub fn governance_consensus_activation_height(&self) -> Option<u64> {
        self.executor.vm().governance_consensus_from()
    }

    /// Enable VM Blake3 opcode from `activation_height` (all nodes must agree).
    pub fn enable_blake3_opcode(&mut self, activation_height: u64) {
        self.executor.set_blake3_from(Some(activation_height));
        self.vm.set_blake3_from(Some(activation_height));
    }

    pub fn blake3_opcode_activation_height(&self) -> Option<u64> {
        self.executor.vm().blake3_from()
    }

    /// Enable consensus-ordered liveness slash (`ReportLiveness`) from `activation_height`.
    pub fn enable_liveness_slash(&mut self, activation_height: u64) {
        self.executor
            .set_liveness_slash_from(Some(activation_height));
        self.vm.set_liveness_slash_from(Some(activation_height));
    }

    /// Let execution re-derive consensus v2 leaders for `ReportLivenessV2`: only for a stake
    /// validator set without anchors (open mode keeps its jail rule). `epoch_len` is the stake set
    /// refresh interval; `vrf` the `--leader-election` mode.
    pub fn enable_liveness_v2_schedule(&mut self, epoch_len: u64, vrf: bool) {
        let schedule = boing_execution::LivenessV2Schedule {
            leader_rule: if vrf {
                boing_primitives::LivenessLeaderRule::Vrf
            } else {
                boing_primitives::LivenessLeaderRule::RoundRobin
            },
            epoch_len,
        };
        self.executor.set_liveness_v2_schedule(Some(schedule));
        self.vm.set_liveness_v2_schedule(Some(schedule));
    }

    pub fn liveness_slash_activation_height(&self) -> Option<u64> {
        self.executor.vm().liveness_slash_from()
    }

    /// Enable Boing ↔ Base bridge txs from `activation_height`. Needs this network's chain id
    /// (`BOING_CHAIN_ID`, or the signing chain id): it is bound into claim digests and selects the
    /// one paired Base chain, so the bridge refuses to start without it.
    pub fn enable_bridge(&mut self, activation_height: u64) -> Result<(), String> {
        let chain_id = crate::network_preset::configured_chain_id()
            .or_else(boing_primitives::default_signing_chain_id)
            .ok_or_else(|| {
                "the Base bridge needs this network's chain id: set BOING_CHAIN_ID".to_string()
            })?;
        self.executor
            .set_bridge(Some(activation_height), Some(chain_id));
        self.vm.set_bridge(Some(activation_height), Some(chain_id));
        Ok(())
    }

    /// [`Self::enable_bridge`] with the chain id given (a network preset pins its own).
    pub fn enable_bridge_for_chain(&mut self, activation_height: u64, chain_id: u64) {
        self.executor
            .set_bridge(Some(activation_height), Some(chain_id));
        self.vm.set_bridge(Some(activation_height), Some(chain_id));
    }

    pub fn bridge_activation_height(&self) -> Option<u64> {
        self.executor.vm().bridge_from()
    }

    pub fn bls_committee_flip_height(&self) -> Option<u64> {
        self.executor.vm().bls_committee_flip_from()
    }

    /// Phase 3: pin `blobs_root` into produced / validated headers from `activation_height`.
    pub fn enable_blobs_root_header(&mut self, activation_height: u64) {
        self.executor
            .set_blobs_root_header_from(Some(activation_height));
        self.vm.set_blobs_root_header_from(Some(activation_height));
        self.producer
            .set_blobs_root_header_from(Some(activation_height));
    }

    /// Attach a media blob sidecar (tests / custom data paths).
    pub fn attach_media_blob_store(&mut self, store: MediaBlobStore) {
        self.media_blob_store = Some(store);
    }

    pub fn media_blob_store(&self) -> Option<&MediaBlobStore> {
        self.media_blob_store.as_ref()
    }

    /// Block at `height` from the in-memory window, falling back to persistence when pruned.
    pub fn block_by_height(&self, height: u64) -> Option<Block> {
        if let Some(b) = self.chain.get_block_by_height(height) {
            return Some(b);
        }
        self.persistence
            .as_ref()
            .and_then(|p| p.load_block(height).ok().flatten())
    }

    pub fn media_blobs_activation_height(&self) -> Option<u64> {
        self.executor.vm().media_blobs_from()
    }

    pub fn blobs_root_header_activation_height(&self) -> Option<u64> {
        self.executor.vm().blobs_root_header_from()
    }

    pub fn media_blobs_active_at_tip(&self) -> bool {
        let next = self.chain.height().saturating_add(1);
        self.executor.vm().media_blobs_active(next)
    }

    /// Media blob JSON-RPC (`boing_getBlob`, `boing_getBlobMeta`, `boing_getMediaBlobParams`, `boing_getBlobDasSample`).
    pub fn media_blobs_rpc(
        &self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, (i32, String)> {
        crate::media_blobs_rpc::dispatch(self, method, params)
    }

    /// Use a network's genesis (proposer + height-0 allocations) instead of the local-identity
    /// default. Only acts while the node is at height 0 (nothing committed beyond genesis), so it can
    /// never alter an existing chain. Call right after construction, before enabling optional
    /// registries. Returns true if block 0 changed.
    pub fn apply_genesis_spec(&mut self, spec: &crate::network_preset::GenesisSpec) -> bool {
        if self.chain.height() != 0 {
            return false;
        }
        let genesis = ChainState::genesis(spec.proposer);
        let changed = self.chain.latest_hash() != genesis.hash();
        if changed {
            self.chain = ChainState::from_genesis(genesis.clone());
        }
        let mut state = StateStore::new();
        for (id, balance) in &spec.allocations {
            state.insert(Account {
                id: *id,
                state: AccountState {
                    balance: *balance,
                    ..Default::default()
                },
            });
        }
        if let Some(reg) = &spec.qa_registry_json {
            state.qa_policy_mut().registry_json = Some(reg.clone());
        }
        if let Some(pool) = &spec.qa_pool_config_json {
            state.qa_policy_mut().pool_config_json = Some(pool.clone());
        }
        for v in &spec.vesting {
            boing_execution::insert_genesis_vesting_schedule(
                &mut state,
                v.creator,
                v.beneficiary,
                v.amount,
                v.terms,
            );
        }
        self.state = state;
        if let Some(p) = &self.persistence {
            if changed {
                if let Err(e) = p
                    .save_block(&genesis)
                    .and_then(|_| p.save_chain_meta(0, genesis.hash()))
                {
                    tracing::warn!("Persistence: could not rewrite genesis: {e}");
                }
            }
            if let Err(e) = p.save_state(&self.state) {
                tracing::warn!("Persistence: could not save genesis state: {e}");
            }
        }
        self.refresh_native_aggregates();
        changed
    }

    /// Name registry JSON-RPC (`boing_resolveName`, `boing_reverseName`, `boing_getNameInfo`,
    /// `boing_checkNames`, `boing_namesOwnedBy`). `Err((code, message))` on bad params.
    pub fn names_rpc(
        &self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, (i32, String)> {
        crate::names_rpc::dispatch(self, method, params)
    }

    /// Submit a signed transaction to the mempool.
    /// Update the process-wide tx signature policy for the next block height (v2 chain-id signatures
    /// are required from the activation height; before it either format is accepted).
    /// VM for admission checks and simulation, with the same validator registration proof rule as
    /// block execution (security review #14), so the mempool accepts exactly what blocks will.
    pub fn admission_vm(&self) -> Vm {
        let mut vm = Vm::with_qa_registry(self.mempool.qa_registry().clone());
        // Same pool config as block execution (public-membership Unsure → qa_pending path): the
        // committed one from the canonical QA gate, else the node-local pool config.
        vm.set_qa_policies(
            self.mempool.qa_registry().clone(),
            self.canonical_qa_pool_for_next_block()
                .unwrap_or_else(|| self.qa_pool.governance_config()),
        );
        let (chain_id, from) = self.executor.registration_proof_rule();
        vm.set_registration_proof_rule(chain_id, from);
        vm.set_security_v4_from(self.executor.vm().security_v4_from());
        vm.set_base_units_from(self.executor.vm().base_units_from());
        vm.set_native_value_from(self.executor.vm().native_value_from());
        vm.set_vm_hardening_from(self.executor.vm().vm_hardening_from());
        vm.set_equivocation_slash_from(self.executor.vm().equivocation_slash_from());
        vm.set_liveness_slash_from(self.executor.vm().liveness_slash_from());
        vm.set_liveness_v2_schedule(self.executor.vm().liveness_v2_schedule());
        vm.set_bridge(
            self.executor.vm().bridge_from(),
            self.executor.vm().bridge_chain_id(),
        );
        vm.set_vm_jump_strict_from(self.executor.vm().vm_jump_strict_from());
        vm.set_vesting_from(self.executor.vm().vesting_from());
        vm.set_multisig_from(self.executor.vm().multisig_from());
        vm.set_execution_safety_from(self.executor.vm().execution_safety_from());
        vm.set_bls_aggregate_resolve_refused_from(
            self.executor.vm().bls_aggregate_resolve_refused_from(),
        );
        // Admission keeps the node-local QA policy (by design) but applies the same height gates.
        vm.set_qa_canonical_from(self.executor.vm().qa_canonical_from());
        vm.set_qa_v2_from(self.executor.vm().qa_v2_from());
        vm.set_qa_v2_min_voter_stake(self.executor.vm().qa_v2_min_voter_stake());
        vm.set_media_blobs_from(self.executor.vm().media_blobs_from());
        vm.set_blobs_root_header_from(self.executor.vm().blobs_root_header_from());
        vm.set_media_blobs_phase7_cap_from(self.executor.vm().media_blobs_phase7_cap_from());
        vm.set_bls_committee_flip_from(self.executor.vm().bls_committee_flip_from());
        vm.set_governance_consensus_from(self.executor.vm().governance_consensus_from());
        vm.set_blake3_from(self.executor.vm().blake3_from());
        vm.set_call_gas_limit(self.executor.vm().call_gas_limit());
        vm
    }

    /// Committed QA pool config when the next block runs under the canonical QA gate (v0.1.24).
    pub fn canonical_qa_pool_for_next_block(&self) -> Option<boing_qa::QaPoolGovernanceConfig> {
        let next = self.chain.height().saturating_add(1);
        self.executor.vm().qa_canonical_active(next).then(|| {
            let v2 = self.executor.vm().qa_v2_active(next);
            boing_execution::canonical_qa_policy_for_network(
                &self.state,
                v2,
                self.executor.vm().qa_v2_min_voter_stake(),
            )
            .1
        })
    }

    pub fn refresh_tx_sig_policy(&self) -> boing_primitives::TxSigPolicy {
        let p = crate::network_preset::tx_sig_policy(
            crate::network_preset::configured_chain_id(),
            self.executor.execution_history(),
            self.chain.height().saturating_add(1),
        );
        boing_primitives::set_tx_verify_policy(p);
        p
    }

    /// Declared gas limit rules: only from the up-front VM gas height (blocks before it reject
    /// non-zero limits), only on VM txs, and never below the payload's fixed gas.
    fn precheck_gas_limit(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        if signed.gas_limit == 0 {
            return Ok(());
        }
        let next = self.chain.height().saturating_add(1);
        if !self.executor.vm_gas_upfront_active(next) {
            return Err(MempoolError::GasLimitInvalid(
                "declared gas limits are not active on this network yet".into(),
            ));
        }
        let Some(fixed) = boing_execution::max_vm_gas_with(&signed.tx.payload, 0) else {
            return Err(MempoolError::GasLimitInvalid(
                "gas_limit is only allowed on contract calls, deploys, batches and QA pool votes"
                    .into(),
            ));
        };
        // A limit under the fixed cost can only fail out of gas, and used to let large deploys
        // weigh almost nothing in the block builder (GHSA-xhjc-wwj3-r63g).
        if signed.gas_limit < fixed {
            return Err(MempoolError::GasLimitInvalid(format!(
                "gas_limit {} is below this payload's fixed gas {fixed}",
                signed.gas_limit
            )));
        }
        Ok(())
    }

    /// Native-value rules for a tx that would land in the next block: deploy QA accepts the new
    /// opcodes only from the activation height, and value-carrying calls are rejected before it.
    fn precheck_native_value_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        let next = self.chain.height().saturating_add(1);
        let active = self.executor.native_value_active(next);
        self.mempool.set_native_value_opcodes(active);
        self.mempool
            .set_blake3_opcodes(self.executor.vm().blake3_active(next));
        self.mempool
            .set_qa_v2_rules(self.executor.vm().qa_v2_active(next));
        let carries_value = match &signed.tx.payload {
            TransactionPayload::ContractCallWithValue { .. } => true,
            TransactionPayload::Batch { calls } => calls
                .iter()
                .any(|c| matches!(c, boing_primitives::BatchCall::ContractCallWithValue { .. })),
            _ => false,
        };
        if carries_value && !active {
            return Err(MempoolError::NativeValueNotActive {
                from: self.executor.vm().native_value_from(),
            });
        }
        Ok(())
    }

    pub fn submit_transaction(&self, signed: SignedTransaction) -> Result<(), MempoolError> {
        self.submit_transaction_inner(signed, None)
    }

    /// Gossip admission path: same gates as [`Self::submit_transaction`], but expensive
    /// snapshot+VM fee prechecks are token-bucketed so a peer flood cannot peg CPU (issue #61 item 18).
    pub fn submit_transaction_from_gossip(
        &self,
        signed: SignedTransaction,
        expensive_limiter: &crate::security::GossipPrecheckLimiter,
    ) -> Result<(), MempoolError> {
        self.submit_transaction_inner(signed, Some(expensive_limiter))
    }

    fn precheck_governance_tx(&self, signed: &SignedTransaction) -> Result<(), MempoolError> {
        let activation = self.executor.vm().governance_consensus_from();
        let next_height = self.chain.height().saturating_add(1);
        let is_gov = matches!(
            &signed.tx.payload,
            TransactionPayload::GovernancePropose { .. }
                | TransactionPayload::GovernanceVote { .. }
                | TransactionPayload::GovernanceAdvanceCooling { .. }
        );
        if !is_gov {
            return Ok(());
        }
        if !boing_governance::consensus_tx::consensus_txs_active(activation, next_height) {
            return Err(MempoolError::GovernanceRejected(
                boing_governance::consensus_tx::not_yet_admitted_message(activation, next_height),
            ));
        }
        match &signed.tx.payload {
            TransactionPayload::GovernancePropose {
                target_key,
                target_value,
            } => {
                let planned = boing_governance::consensus_tx::PlannedGovernancePropose {
                    target_key: target_key.clone(),
                    target_value: target_value.clone(),
                };
                boing_governance::consensus_tx::validate_planned_propose(&planned)
                    .map_err(|e| MempoolError::GovernanceRejected(e.to_string()))?;
            }
            TransactionPayload::GovernanceVote { proposal_id, .. } => {
                if self.state.governance().engine().get(*proposal_id).is_none() {
                    return Err(MempoolError::GovernanceRejected(format!(
                        "proposal {proposal_id} not found"
                    )));
                }
            }
            TransactionPayload::GovernanceAdvanceCooling { proposal_id } => {
                let eng = self.state.governance().engine();
                if eng.get(*proposal_id).is_none() {
                    return Err(MempoolError::GovernanceRejected(format!(
                        "proposal {proposal_id} not found"
                    )));
                }
                match eng.quorum_met(*proposal_id) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(MempoolError::GovernanceRejected(
                            "governance quorum not met".into(),
                        ));
                    }
                    Err(e) => {
                        return Err(MempoolError::GovernanceRejected(e.to_string()));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn submit_transaction_inner(
        &self,
        signed: SignedTransaction,
        gossip_expensive_limiter: Option<&crate::security::GossipPrecheckLimiter>,
    ) -> Result<(), MempoolError> {
        // Snapshot policy once for this admission so height-boundary checks are not TOCTOU
        // against the process-wide atomics (issue #61 item 34).
        let policy = self.refresh_tx_sig_policy();
        // Cheapest checks first: signature, duplicate, then account-level gates; the snapshot-based
        // dry runs below only ever run for authenticated txs from funded, non-stale senders.
        Mempool::verify_signature_with(&signed, policy)?;
        if self.mempool.contains_tx_id(&signed.tx.id()) {
            return Err(MempoolError::Duplicate);
        }
        // Before any dry run walks it (GHSA-95j2-c2vw-3m83); the mempool checks it again on insert.
        let list_entries = signed.tx.access_list.read.len() + signed.tx.access_list.write.len();
        if list_entries > crate::mempool::MAX_ACCESS_LIST_ENTRIES {
            return Err(MempoolError::AccessListTooLarge {
                got: list_entries,
                max: crate::mempool::MAX_ACCESS_LIST_ENTRIES,
            });
        }
        self.precheck_sender_viable(&signed)?;
        self.precheck_native_value_tx(&signed)?;
        self.precheck_gas_limit(&signed)?;
        self.precheck_open_validator_tx(&signed)?;
        self.precheck_name_tx(&signed)?;
        self.precheck_vesting_tx(&signed)?;
        self.precheck_media_blob_tx(&signed)?;
        self.precheck_governance_tx(&signed)?;
        if gossip_expensive_limiter.is_some() && self.fee_precheck_is_expensive(&signed) {
            let Some(limiter) = gossip_expensive_limiter else {
                unreachable!("checked is_some");
            };
            if !limiter.try_admit() {
                return Err(MempoolError::GossipPrecheckThrottled);
            }
        }
        self.precheck_sender_can_pay_fee(&signed)?;
        match self.mempool.insert_with_policy(signed.clone(), policy) {
            Ok(()) => {
                if let TransactionPayload::QaPoolVote { subject, vote } = signed.tx.payload {
                    let _ = self.note_on_chain_qa_vote(subject, signed.tx.sender, vote);
                }
                Ok(())
            }
            Err(MempoolError::QaPendingPool(tx_hash)) => {
                if let Some(cfg) = self.canonical_qa_pool_for_next_block() {
                    // v0.1.24: from the canonical QA gate the committed pool decides, on chain.
                    // Public membership: admit for inclusion (the block registers `qa_pending`);
                    // otherwise blocks reject Unsure deploys, so refuse here.
                    if !cfg.public_membership || cfg.max_pending_items == 0 {
                        return Err(MempoolError::QaPoolDisabled);
                    }
                    let (total, mine) = self.state.qa_pending_counts(&signed.tx.sender);
                    if total >= cfg.max_pending_items as usize {
                        return Err(MempoolError::QaPoolFull);
                    }
                    if cfg.max_pending_per_deployer > 0
                        && mine >= cfg.max_pending_per_deployer as usize
                    {
                        return Err(MempoolError::QaPoolDeployerCap);
                    }
                    self.mempool
                        .insert_unsure_for_inclusion_with_policy(signed, policy)?;
                    return Err(MempoolError::QaPendingPool(tx_hash));
                }
                let item = boing_qa::pool::PendingQaItem::from_signed(&signed)
                    .map_err(|e| MempoolError::QaPoolEnqueue(e.to_string()))?;
                match self.qa_pool.add(item) {
                    Ok(()) | Err(PoolError::Duplicate) => {}
                    Err(PoolError::PoolDisabled) => return Err(MempoolError::QaPoolDisabled),
                    Err(PoolError::PoolFull) => return Err(MempoolError::QaPoolFull),
                    Err(PoolError::DeployerCapExceeded) => {
                        return Err(MempoolError::QaPoolDeployerCap)
                    }
                    Err(e) => return Err(MempoolError::QaPoolEnqueue(e.to_string())),
                }
                if self.qa_pool.governance_config().public_membership {
                    let _ = self
                        .mempool
                        .insert_unsure_for_inclusion_with_policy(signed, policy);
                }
                Err(MempoolError::QaPendingPool(tx_hash))
            }
            Err(e) => Err(e),
        }
    }

    /// Vote on a pending QA pool item; on Allow, admits the signed tx to the mempool (skipping deploy QA).
    pub fn qa_pool_vote(
        &self,
        tx_hash: Hash,
        voter: AccountId,
        vote: QaPoolVote,
    ) -> Result<QaPoolVoteResult, PoolError> {
        let stake = self.state.get(&voter).map(|s| s.stake);
        self.qa_pool.vote(tx_hash, voter, vote, stake)?;
        if self.qa_pool.governance_config().public_membership {
            // Deploy completion and voter payouts happen when signed QaPoolVote txs apply.
            return match self.qa_pool.resolve(tx_hash) {
                PoolResolution::Pending => Ok(QaPoolVoteResult::Pending),
                PoolResolution::Reject => Ok(QaPoolVoteResult::Rejected),
                PoolResolution::Allow(_) => Ok(QaPoolVoteResult::Pending),
            };
        }
        match self.qa_pool.resolve(tx_hash) {
            PoolResolution::Pending => Ok(QaPoolVoteResult::Pending),
            PoolResolution::Reject => Ok(QaPoolVoteResult::Rejected),
            PoolResolution::Allow(bytes) => {
                let signed = SignedTransaction::from_bincode(&bytes)
                    .map_err(|_| PoolError::Deserialization)?;
                let policy = self.refresh_tx_sig_policy();
                match self
                    .mempool
                    .insert_after_pool_allow_with_policy(signed, policy)
                {
                    Ok(()) => Ok(QaPoolVoteResult::AllowedAdmitted),
                    Err(MempoolError::Duplicate) => Ok(QaPoolVoteResult::AllowedAlreadyInMempool),
                    Err(e) => Ok(QaPoolVoteResult::AllowedMempoolFailed(e.to_string())),
                }
            }
        }
    }

    /// Record a signed on-chain QA vote in the local pool (for RPC listing) after mempool admission.
    pub fn note_on_chain_qa_vote(
        &self,
        subject: Hash,
        voter: AccountId,
        vote: QaPoolVoteKind,
    ) -> Result<(), PoolError> {
        let qv = match vote {
            QaPoolVoteKind::Allow => QaPoolVote::Allow,
            QaPoolVoteKind::Reject => QaPoolVote::Reject,
            QaPoolVoteKind::Abstain => QaPoolVote::Abstain,
        };
        let stake = self.state.get(&voter).map(|s| s.stake);
        self.qa_pool.vote(subject, voter, qv, stake)
    }

    fn apply_qa_pool_expirations(&self) {
        let policy = self.refresh_tx_sig_policy();
        for (_h, res) in self.qa_pool.prune_expired() {
            if let PoolResolution::Allow(bytes) = res {
                if let Ok(signed) = SignedTransaction::from_bincode(&bytes) {
                    let _ = self
                        .mempool
                        .insert_after_pool_allow_with_policy(signed, policy);
                }
            }
        }
    }

    /// Abandon a stuck pending proposal and advance the consensus pacemaker view.
    ///
    /// Clears [`Self::pending_commit`] so [`Self::produce_block_if_ready`] can propose again, and
    /// clears [`Self::last_local_vote_round`] so this node may vote for the new view's proposal
    /// without equivocating on the abandoned hash.
    fn abandon_stuck_proposal(&mut self) {
        let round = self.consensus.round();
        let view_before = self.consensus.view();
        let abandoned_hash = self.pending_commit.as_ref().map(|p| p.block.hash());
        self.pending_commit = None;
        self.pending_since = None;
        self.last_local_vote_round = None;
        if let Some(h) = abandoned_hash {
            self.early_votes.remove(&(round, h));
        }
        self.consensus.abandon_proposal();
        boing_telemetry::component_warn(
            "boing_node::node",
            "consensus",
            "proposal_timeout",
            format!(
                "abandoned stuck proposal at height={} view={}→{} hash={}",
                round,
                view_before,
                self.consensus.view(),
                abandoned_hash
                    .map(|h| hex::encode(h.0))
                    .unwrap_or_else(|| "none".into())
            ),
        );
    }

    /// Pacemaker: if a pending proposal has not reached quorum within [`Self::proposal_timeout`],
    /// abandon it and advance the consensus view so another validator can propose at the same height.
    ///
    /// Call from the validator loop alongside [`Self::tick_liveness`] / [`Self::produce_block_if_ready`].
    /// No-op when nothing is pending or the timeout has not elapsed. Single-validator commits are
    /// immediate, so this path is effectively multi-validator only.
    pub fn tick_proposal_timeout(&mut self) {
        if self.consensus_v2_active() {
            return; // v2 runs its own view timer (`consensus_v2_tick`)
        }
        if self.pending_commit.is_none() {
            self.pending_since = None;
            return;
        }
        let since = match self.pending_since {
            Some(t) => t,
            None => {
                // Pending without a timer (legacy / test setup) — start the clock now.
                self.pending_since = Some(Instant::now());
                return;
            }
        };
        if Instant::now().duration_since(since) < self.proposal_timeout {
            return;
        }
        self.abandon_stuck_proposal();
    }

    /// Tick liveness observations (local wall-clock / mempool heuristic).
    ///
    /// **Does not mutate committed [`StateStore`].** Wall-clock leader-timeout stake burns were
    /// node-local and caused state-root divergence. Open-validator mode already jails offline
    /// leaders deterministically via [`StateStore::apply_open_validator_block_hook`]. When
    /// [`Self::liveness_slash_activation_height`] is live and the local quorum size is 1
    /// (never since the BFT quorum fix: `n = 2` needs both), a streak past [`boing_tokenomics::LIVENESS_MISS_THRESHOLD`] queues a
    /// consensus-ordered [`TransactionPayload::ReportLiveness`]. Larger sets still need peer
    /// attestations (quorum > 1) — this tick only logs until gossip collection lands.
    ///
    /// Call from the validator loop alongside [`Self::produce_block_if_ready`]. No-op for
    /// single-validator sets. Local mempool non-empty is a heuristic to avoid idle false positives.
    pub fn tick_liveness(&mut self) {
        if self.consensus.num_validators() <= 1 || self.consensus_v2_active() {
            return;
        }
        // Open mode tracks liveness deterministically on-chain (jail, no slashing); skip local streak.
        if !self.consensus.anchors().is_empty() || self.open_validator_params.is_some() {
            self.leader_wait_started = None;
            return;
        }
        if self.pending_commit.is_some() {
            self.leader_wait_started = None;
            return;
        }
        let next_height = self.chain.height().saturating_add(1);
        let leader = self.consensus.leader(next_height);
        if leader == self.producer.proposer() {
            self.leader_wait_started = None;
            return;
        }
        if self.mempool.is_empty() {
            self.leader_wait_started = None;
            return;
        }
        let now = Instant::now();
        let started = match self.leader_wait_started {
            Some((h, t)) if h == next_height => t,
            _ => {
                self.leader_wait_started = Some((next_height, now));
                return;
            }
        };
        let timeout = Duration::from_secs(boing_tokenomics::LIVENESS_LEADER_TIMEOUT_SECS);
        if now.duration_since(started) < timeout {
            return;
        }
        // Count one miss and restart the wait window for this height.
        self.leader_wait_started = Some((next_height, now));
        let streak = self
            .liveness_miss_streak
            .entry(leader)
            .and_modify(|s| *s = s.saturating_add(1))
            .or_insert(1);
        if *streak < boing_tokenomics::LIVENESS_MISS_THRESHOLD {
            return;
        }
        *streak = 0;
        if self.executor.vm().liveness_slash_active(next_height)
            && self.queue_liveness_report(leader, next_height)
        {
            return;
        }
        boing_telemetry::component_warn(
            "boing_node::node",
            "consensus",
            "liveness_miss_threshold",
            format!(
                "leader={} height={} (ReportLiveness inactive or quorum>1; no stake slash outside block execution)",
                hex::encode(leader.0),
                next_height
            ),
        );
    }

    /// Queue [`TransactionPayload::ReportLiveness`] when a single local attestation meets quorum
    /// (no validator set size has one since the BFT quorum fix, so this only logs until peer
    /// attestations are collected). Returns `true` when newly accepted into the mempool.
    fn queue_liveness_report(&mut self, offender: AccountId, height: u64) -> bool {
        if !self.executor.vm().liveness_slash_active(height) {
            return false;
        }
        let n = self.consensus.num_validators() as u32;
        if boing_primitives::LivenessEvidence::quorum_size(n) > 1 {
            // Need peer attestations (BFT quorum; 2 for n = 2) — not collected in this tick path.
            return false;
        }
        if self
            .state
            .slash_appeals()
            .find_liveness_at_height(&offender, height)
            .is_some()
        {
            return false;
        }
        let Some(ref sk) = self.validator_signing_key else {
            return false;
        };
        let att = boing_primitives::LivenessMissAttestation::sign(height, offender, n, sk);
        let Ok(evidence) = boing_primitives::LivenessEvidence::try_from_attestations(vec![att])
        else {
            return false;
        };
        let sender = AccountId(sk.verifying_key().to_bytes());
        let chain_nonce = self.state.get(&sender).map(|s| s.nonce).unwrap_or(0);
        let nonce = self.mempool.suggested_next_nonce(sender, chain_nonce);
        let slash_id = self.state.slash_appeals().peek_next_slash_id();
        let slash_escrow = boing_tokenomics::slash_escrow_account(slash_id);
        let tx = Transaction {
            nonce,
            sender,
            payload: TransactionPayload::ReportLiveness { evidence },
            access_list: AccessList::new(
                vec![sender, offender, slash_escrow],
                vec![sender, offender, slash_escrow],
            ),
        };
        let signed = SignedTransaction::new(tx, sk);
        let policy = self.refresh_tx_sig_policy();
        match self.mempool.insert_with_policy(signed, policy) {
            Ok(()) => {
                info!(
                    "Liveness report tx queued: validator={} height={}",
                    hex::encode(offender.0),
                    height
                );
                true
            }
            Err(MempoolError::Duplicate) => true,
            Err(e) => {
                boing_telemetry::component_warn(
                    "boing_node::node",
                    "consensus",
                    "liveness_report_mempool",
                    e,
                );
                false
            }
        }
    }

    /// Produce one block from mempool if there are pending txs and this node is the round leader.
    /// Broadcasts the proposal and self-votes; appends only when quorum is reached (immediate for
    /// single-validator).
    pub fn produce_block_if_ready(&mut self) -> Option<boing_primitives::Hash> {
        if self.consensus_v2_active() {
            return self.consensus_v2_tick();
        }
        self.apply_qa_pool_expirations();
        self.tick_proposal_timeout();
        // Do not start a new proposal while one is pending votes.
        if self.pending_commit.is_some() {
            return None;
        }
        let round = self.chain.height().saturating_add(1);
        if self.last_local_vote_round == Some(round) {
            return None; // already voted at this height; proposing now would equivocate
        }
        let anchor_fallback = self.anchor_fallback_due();

        let proposal = self.producer.produce_proposal_with_fallback(
            &self.chain,
            &self.mempool,
            &mut self.state,
            &self.executor,
            &self.consensus,
            anchor_fallback,
        )?;

        if let Err(e) = self.consensus.propose(proposal.block.clone()) {
            boing_telemetry::component_warn(
                "boing_node::node",
                "block_producer",
                "consensus_propose_failed",
                e,
            );
            return None;
        }

        let block_hash = proposal.block.hash();
        let _ = self.p2p.broadcast_block(&proposal.block);
        self.pending_commit = Some(PendingCommit {
            block: proposal.block,
            receipts: proposal.receipts,
            new_state: proposal.new_state,
        });
        self.pending_since = Some(Instant::now());

        if let Some(h) = self.vote_locally_and_maybe_broadcast(block_hash) {
            return Some(h);
        }
        self.drain_early_votes_for_pending(block_hash)
    }
}

impl Default for BoingNode {
    fn default() -> Self {
        Self::new()
    }
}

/// Chain-bound validator registration proofs (security review #14) for a node with a chain id and no
/// network history (new chains): v2 only from genesis. A network history, when installed, overrides
/// this with its own chain id and activation height.
fn with_chain_id_rules(mut executor: BlockExecutor) -> BlockExecutor {
    if let Some(c) = crate::network_preset::configured_chain_id() {
        executor.set_registration_proof_rule(Some(c), 0);
    }
    executor
}

impl Drop for BoingNode {
    fn drop(&mut self) {
        crate::account_tx_index::drop_cache(self.account_tx_cache_key);
    }
}
