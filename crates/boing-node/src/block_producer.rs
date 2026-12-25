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
        // A tx dropped above (e.g. by the signature rule) can leave a gap in its sender's run, and
        // under the strict nonce rule a block with a gap is invalid. Keep each sender's txs
        // contiguous from its account nonce; put the rest back in the pool (they become ready
        // once the gap is filled). Txs from unknown senders can never execute and are dropped.
        {
            let (kept, held, unknown) =
                keep_contiguous_nonces(std::mem::take(&mut signed_txs), |id| {
                    state.get(id).map(|a| a.nonce)
                });
            signed_txs = kept;
            if !held.is_empty() || unknown > 0 {
                tracing::debug!(
                    held = held.len(),
                    unknown,
                    height,
                    "block_producer: held back txs after a nonce gap"
                );
            }
            if !held.is_empty() {
                mempool.reinsert(held);
            }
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
                state.state_root_at_height(chain.height());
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
            state.state_root_at_height(chain.height());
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
        state.state_root_at_height(chain.height());
        info!("Block proposed: height={} hash={:?}", height, block.hash());
        Some(ProducedProposal {
            block,
            receipts,
            new_state,
        })
    }
}

/// Split block candidates (in block order) into txs that keep every sender's nonces contiguous from
/// its account nonce (`kept`), txs after a gap in their sender's run (`held`, to go back to the
/// pool), and the number of txs whose sender has no account (dropped).
pub(crate) fn keep_contiguous_nonces<F>(
    txs: Vec<boing_primitives::SignedTransaction>,
    account_nonce: F,
) -> (
    Vec<boing_primitives::SignedTransaction>,
    Vec<boing_primitives::SignedTransaction>,
    usize,
)
where
    F: Fn(&boing_primitives::AccountId) -> Option<u64>,
{
    let mut expected: std::collections::HashMap<boing_primitives::AccountId, u64> =
        std::collections::HashMap::new();
    let mut blocked: std::collections::HashSet<boing_primitives::AccountId> =
        std::collections::HashSet::new();
    let mut kept = Vec::with_capacity(txs.len());
    let mut held = Vec::new();
    let mut unknown = 0usize;
    for s in txs {
        let sender = s.tx.sender;
        if blocked.contains(&sender) {
            held.push(s);
            continue;
        }
        let next = match expected.get(&sender) {
            Some(n) => Some(*n),
            None => account_nonce(&sender),
        };
        match next {
            Some(n) if s.tx.nonce == n => {
                expected.insert(sender, n.saturating_add(1));
                kept.push(s);
            }
            Some(_) => {
                blocked.insert(sender);
                held.push(s);
            }
            None => unknown += 1,
        }
    }
    (kept, held, unknown)
}

#[cfg(test)]
mod nonce_gap_tests {
    use super::keep_contiguous_nonces;
    use boing_primitives::{
        AccessList, AccountId, SignedTransaction, Transaction, TransactionPayload,
    };
    use ed25519_dalek::SigningKey;

    fn transfer(key: &SigningKey, nonce: u64) -> SignedTransaction {
        let sender = AccountId(key.verifying_key().to_bytes());
        SignedTransaction::new(
            Transaction {
                nonce,
                sender,
                payload: TransactionPayload::Transfer {
                    to: AccountId([2u8; 32]),
                    amount: 1,
                },
                access_list: AccessList::default(),
            },
            key,
        )
    }

    /// A tx missing from the middle of a sender's run (e.g. dropped by the signature rule) holds
    /// back that sender's later txs; other senders are unaffected; unknown senders are dropped.
    #[test]
    fn gap_holds_back_later_txs_of_that_sender_only() {
        let a = SigningKey::from_bytes(&[11u8; 32]);
        let b = SigningKey::from_bytes(&[12u8; 32]);
        let u = SigningKey::from_bytes(&[13u8; 32]);
        let a_id = AccountId(a.verifying_key().to_bytes());
        let b_id = AccountId(b.verifying_key().to_bytes());
        // a: 3, (4 missing), 5, 6; b: 0, 1; u: unknown sender.
        let txs = vec![
            transfer(&a, 3),
            transfer(&b, 0),
            transfer(&a, 5),
            transfer(&u, 0),
            transfer(&b, 1),
            transfer(&a, 6),
        ];
        let (kept, held, unknown) = keep_contiguous_nonces(txs, |id| {
            if *id == a_id {
                Some(3)
            } else if *id == b_id {
                Some(0)
            } else {
                None
            }
        });
        let k: Vec<(bool, u64)> = kept
            .iter()
            .map(|s| (s.tx.sender == a_id, s.tx.nonce))
            .collect();
        assert_eq!(k, vec![(true, 3), (false, 0), (false, 1)]);
        let h: Vec<u64> = held.iter().map(|s| s.tx.nonce).collect();
        assert_eq!(h, vec![5, 6]);
        assert_eq!(unknown, 1);
    }
}
