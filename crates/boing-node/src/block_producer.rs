//! Block production — build blocks from mempool (consensus commit is handled by the node).

use tracing::info;

use boing_consensus::ConsensusEngine;
use boing_execution::{apply_media_blob_block_housekeeping, BlockExecutor};
use boing_primitives::{
    blobs_root_of_transactions, receipts_root, tx_root, Account, AccountId, AccountState, Block,
    BlockHeader, ExecutionReceipt, Transaction,
};
use boing_state::StateStore;

use crate::chain::ChainState;
use crate::mempool::Mempool;

/// A locally produced block proposal: executed state is returned separately so the live tip
/// can stay unchanged until consensus quorum commits.
pub struct ProducedProposal {
    pub block: Block,
    pub receipts: Vec<ExecutionReceipt>,
    pub new_state: StateStore,
}

/// Builder-side cap on the VM work one block may carry, counted as the sum of each tx's
/// [`boing_execution::max_vm_gas`]: ten full contract-call budgets. The node executes a block while
/// holding its state lock, and VM work runs at roughly 40–100M gas per second (worst-case opcodes),
/// so without a cap 100 failing 40M-gas calls held block production and RPC for over a minute
/// (internal review 2026-11, VM-3). Not a consensus rule: importers accept larger blocks.
pub const MAX_BLOCK_VM_GAS: u64 = 10 * boing_execution::GAS_PER_CONTRACT_CALL;

/// The builder's VM budget is also at most this many full contract-call budgets of the network
/// (mainnet's 10M call limit → 100M gas per block).
pub const MAX_BLOCK_VM_CALL_BUDGETS: u64 = 10;

/// Block producer — drains mempool, executes, builds block. Does not append to the chain.
pub struct BlockProducer {
    proposer: AccountId,
    max_txs_per_block: usize,
    max_block_vm_gas: u64,
    /// Phase 3: when `Some(h)`, headers at height ≥ `h` carry `blobs_root`.
    blobs_root_header_from: Option<u64>,
}

impl BlockProducer {
    pub fn new(proposer: AccountId) -> Self {
        Self {
            proposer,
            max_txs_per_block: 1000,
            max_block_vm_gas: MAX_BLOCK_VM_GAS,
            blobs_root_header_from: None,
        }
    }

    pub fn proposer(&self) -> AccountId {
        self.proposer
    }

    pub fn with_max_txs(mut self, max: usize) -> Self {
        self.max_txs_per_block = max;
        self
    }

    pub fn with_max_block_vm_gas(mut self, gas: u64) -> Self {
        self.max_block_vm_gas = gas;
        self
    }

    pub fn with_blobs_root_header_from(mut self, from: Option<u64>) -> Self {
        self.blobs_root_header_from = from;
        self
    }

    pub fn set_blobs_root_header_from(&mut self, from: Option<u64>) {
        self.blobs_root_header_from = from;
    }

    /// Build a block proposal if this node is the round leader and the mempool is non-empty.
    ///
    /// Mutates `state` only transiently: on success the tip is restored and the post-execution
    /// state is returned in [`ProducedProposal::new_state`]. On execution failure, txs are
    /// re-inserted into the mempool.
    pub fn produce_proposal(
        &self,
        chain: &ChainState,
        mempool: &Mempool,
        state: &mut StateStore,
        executor: &BlockExecutor,
        consensus: &ConsensusEngine,
    ) -> Option<ProducedProposal> {
        self.produce_proposal_with_fallback(chain, mempool, state, executor, consensus, false)
    }

    /// Like [`Self::produce_proposal`]; with `anchor_fallback`, an anchor validator may propose even
    /// when it is not the scheduled leader (open validator-set mode, leader presumed offline).
    pub fn produce_proposal_with_fallback(
        &self,
        chain: &ChainState,
        mempool: &Mempool,
        state: &mut StateStore,
        executor: &BlockExecutor,
        consensus: &ConsensusEngine,
        anchor_fallback: bool,
    ) -> Option<ProducedProposal> {
        let next_height = chain.height() + 1;
        let is_leader = consensus.leader(next_height) == self.proposer;
        let fallback_ok = anchor_fallback && consensus.may_propose(next_height, &self.proposer);
        if !is_leader && !fallback_ok {
            return None; // Not our turn to propose
        }
        self.build_block(chain, mempool, state, executor, consensus, false)
    }

    /// Build and execute the next block from the mempool without any leader check (consensus v2
    /// checks leadership itself). With `allow_empty`, an empty block is built when the mempool has
    /// nothing includable (a v2 leader after a view change must propose something).
    pub fn build_block(
        &self,
        chain: &ChainState,
        mempool: &Mempool,
        state: &mut StateStore,
        executor: &BlockExecutor,
        consensus: &ConsensusEngine,
        allow_empty: bool,
    ) -> Option<ProducedProposal> {
        let call_gas_limit = executor.vm().call_gas_limit();
        let vm_budget = self
            .max_block_vm_gas
            .min(MAX_BLOCK_VM_CALL_BUDGETS.saturating_mul(call_gas_limit));
        // Only txs whose nonce is the sender's next one (or follows it contiguously) are taken, so
        // every included tx can execute against the tip state.
        let mut signed_txs = mempool.drain_ready_for_block(
            self.max_txs_per_block,
            vm_budget,
            call_gas_limit,
            |id| state.get(id).map(|a| a.nonce),
        );
        let parent_hash = chain.parent_hash();
        let height = chain.height() + 1;
        // Importers verify every tx signature against the rule for this height (security review
        // #16). A tx admitted under an earlier rule (e.g. a legacy signature before the v2
        // activation) would make the whole block invalid, so drop such txs here.
        let history = executor.execution_history();
        let policy = crate::network_preset::tx_sig_policy(
            crate::network_preset::effective_chain_id(history),
            history,
            height,
        );
        signed_txs.retain(|s| s.verify_with(policy).is_ok());
        // Never (re-)include a tx whose nonce the tip state has already consumed: it can only
        // produce an `Invalid nonce` receipt, and with the same tx id it shadows the receipt of
        // the inclusion that actually executed. Builder-only policy; block validity is unchanged.
        let before = signed_txs.len();
        signed_txs.retain(|s| {
            state
                .get(&s.tx.sender)
                .map(|acct| s.tx.nonce >= acct.nonce)
                .unwrap_or(true)
        });
        let stale = before - signed_txs.len();
        if stale > 0 {
            tracing::debug!(
                stale,
                height,
                "block_producer: dropped mempool txs with already-consumed nonces"
            );
        }
        if signed_txs.is_empty() && !allow_empty {
            return None;
        }
        let txs: Vec<Transaction> = signed_txs.iter().map(|s| s.tx.clone()).collect();
        let signatures: Vec<boing_primitives::Signature> =
            signed_txs.iter().map(|s| s.signature).collect();
        let priority_tips: Vec<u128> = signed_txs.iter().map(|s| s.priority_tip).collect();
        // Omit all-zero tip vector from the block encoding (historical wire compatibility).
        let priority_tips_field: Vec<u128> = if priority_tips.iter().any(|&t| t != 0) {
            priority_tips.clone()
        } else {
            Vec::new()
        };
        let gas_limits: Vec<u64> = signed_txs.iter().map(|s| s.gas_limit).collect();
        let gas_limits_field: Vec<u64> = if gas_limits.iter().any(|&g| g != 0) {
            gas_limits.clone()
        } else {
            Vec::new()
        };

        // Prefer wall-clock, but never emit a timestamp ≤ parent (issue #61 item 15). On clock
        // failure, advance from the parent rather than silently using the Unix epoch (0).
        let parent_ts = chain
            .get_block_by_height(chain.height())
            .map(|b| b.header.timestamp)
            .unwrap_or(0);
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let block_timestamp = now_ts.max(parent_ts.saturating_add(1));
        let tx_root = tx_root(&txs);

        let checkpoint = state.checkpoint();
        // Phase 14: pin consensus validators for ResolveSlashAppeal (not committed).
        state.set_slash_appeal_resolvers(Some(consensus.validators().to_vec()));
        let receipts = match executor.execute_block_full(
            height,
            block_timestamp,
            &txs,
            state,
            self.proposer,
            &priority_tips,
            &gas_limits_field,
        ) {
            Ok((_gas, r)) => r,
            Err(e) => {
                boing_telemetry::component_warn(
                    "boing_node::block_producer",
                    "block_producer",
                    "block_execution_failed",
                    e,
                );
                state.revert(checkpoint);
                mempool.reinsert(signed_txs);
                return None;
            }
        };

        // Credit block reward to proposer (uncapped; INITIAL_SUPPLY is genesis only — BN-155).
        let reward = executor.block_emission(height);
        if reward > 0 {
            match state.get_mut(&self.proposer) {
                Some(s) => s.balance = s.balance.saturating_add(reward),
                None => {
                    state.insert(Account {
                        id: self.proposer,
                        state: AccountState {
                            balance: reward,
                            nonce: 0,
                            stake: 0,
                            ..Default::default()
                        },
                    });
                }
            }
        }

        // Staking reward pool: record production, settle a finished month (must match import).
        executor.apply_reward_pool(
            state,
            height,
            block_timestamp,
            self.proposer,
            consensus.validators(),
        );

        // Phase 11–13: settle FailedServe + prune stale settle receipts even without sample txs.
        if let Err(e) = apply_media_blob_block_housekeeping(state, height) {
            boing_telemetry::component_warn(
                "boing_node::block_producer",
                "block_producer",
                "serve_challenge_settle_failed",
                e,
            );
            state.revert(checkpoint);
            mempool.reinsert(signed_txs);
            return None;
        }

        state.apply_open_validator_block_hook(height, self.proposer);

        let state_root = state.state_root_at_height(height);
        let rr = receipts_root(&receipts);
        let blobs_root = if self
            .blobs_root_header_from
            .is_some_and(|from| height >= from)
        {
            Some(blobs_root_of_transactions(&txs))
        } else {
            None
        };

        let block = Block {
            header: BlockHeader {
                parent_hash,
                height,
                timestamp: block_timestamp,
                proposer: self.proposer,
                tx_root,
                receipts_root: rr,
                state_root,
                blobs_root,
            },
            transactions: txs,
            signatures,
            priority_tips: priority_tips_field,
            gas_limits: gas_limits_field,
        };

        let new_state = state.snapshot();
        state.revert(checkpoint);
        info!("Block proposed: height={} hash={:?}", height, block.hash());
        Some(ProducedProposal {
            block,
            receipts,
            new_state,
        })
    }
}
