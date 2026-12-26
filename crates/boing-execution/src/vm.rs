//! Boing VM — deterministic execution engine.

use boing_primitives::{
    blob_sample_ask_escrow_account, blob_sample_serve_challenge_bond_escrow_account,
    contract_deploy_init_body, contract_deploy_uses_init_code, create2_contract_address,
    default_signing_chain_id, media_blob_gas, media_blob_max_bytes_at,
    media_blob_max_das_chunks_at, media_blob_meta_tx_gas, nonce_derived_contract_address,
    phase20_is_legacy_electorate_snapshot, phase20_pin_set_commitment,
    phase20_snapshot_electorate_w, phase32_admit_bls_aggregate_resolve_tx,
    phase32_committee_requires_attested, phase32_committee_requires_bls_aggregate,
    phase32_decode_signer_bitset, phase32_verify_aggregate_resolve_self_contained,
    validate_batch_calls, validate_blob_announce_with_cap, validate_challenge_requires_settle,
    validate_pay_blob_sample, validate_pay_blob_sample_with_max_chunks, validate_put_blob_with_cap,
    validate_register_blob_sample_offer, validate_renew_media_blob_pin,
    validate_settle_blob_sample_match, verify_slash_appeal_resolve_ballot_dual, AccountId,
    AccountState, BatchCall, BlobId, BlobRetention, BlsAggregateResolveSelfContainedPayload,
    ExecutionLog, Hash, MediaBlobDasSample, QaPoolVoteKind, Transaction, TransactionPayload,
    PHASE11_FAILED_SERVE_PENALTY, PHASE11_SERVE_CHALLENGE_BOND,
    PHASE14_FAILED_SERVE_APPEAL_WINDOW_BLOCKS, PHASE14_MAX_APPEAL_EVIDENCE_BYTES,
    PHASE32_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED,
};
use boing_qa::{
    check_contract_deploy_full, check_contract_deploy_full_with_metadata, QaPoolGovernanceConfig,
    QaQuorumDecision, QaResult, RuleRegistry,
};
use boing_state::SettledSampleMatch;
use boing_state::{unpaid_counted_voters, EscrowedSampleOffer, QaPendingRecord, StateStore};

use super::interpreter::{Interpreter, VmExecutionContext};
use crate::gas::base;

/// Gas used by a transaction.
pub const GAS_PER_TRANSFER: u64 = 21_000;
/// Per-call **gas limit** for contract execution (EVM-style ceiling, not a flat charge).
/// Interpreter usage is what gets billed; this constant caps CPU work per call (issue #61 item 25).
pub const GAS_PER_CONTRACT_CALL: u64 = 40_000_000;
/// Gas budget for **`0xFD` init** that runs at deploy (SSTORE bootstrap + `MSTORE`/`RETURN` of large runtime).
pub const GAS_PER_CONTRACT_DEPLOY_INIT: u64 = 5_000_000;
pub const GAS_PER_CONTRACT_DEPLOY: u64 = 200_000;
/// Extra gas per account `GovernanceAdvanceCooling` walks to total bonded stake (audit
/// 2026-12-12, finding 9): the scan is O(accounts), so the tx pays for it, also when it fails.
pub const GAS_PER_GOVERNANCE_ACCOUNT_SCANNED: u64 = 100;
/// Extra gas per Ed25519 signature a `ReportLivenessV2` makes execution check (every timeout in
/// every certificate, plus each timeout's high-QC signatures). Charged up front from the
/// evidence's shape, so a report that fails verification still pays for the checks.
pub const GAS_PER_LIVENESS_SIGNATURE: u64 = 3_000;

/// Gas for `ReportLivenessV2` with this evidence: a transfer plus every signature it carries.
#[must_use]
pub fn report_liveness_v2_gas(evidence: &boing_primitives::LivenessEvidenceV2) -> u64 {
    let sigs: u64 = evidence
        .certs
        .iter()
        .flat_map(|c| c.timeouts.iter())
        .map(|t| {
            1 + t
                .high_qc
                .as_ref()
                .map_or(0, |qc| qc.signatures.len() as u64)
        })
        .sum();
    GAS_PER_TRANSFER.saturating_add(sigs.saturating_mul(GAS_PER_LIVENESS_SIGNATURE))
}

/// Epochs an open validator must have been registered before it may vote in a `validators_only`
/// QA pool (decided 2026-12-12). Testnet epochs are 100 blocks, so 10 epochs is 1,000 blocks.
pub const QA_REVIEWER_MIN_EPOCHS: u64 = 10;

/// Gas for an on-chain [`boing_primitives::TransactionPayload::QaPoolVote`].
pub const GAS_PER_QA_POOL_VOTE: u64 = base::QA_POOL_VOTE;
/// Fixed gas for a [`TransactionPayload::Batch`] envelope (signature, nonce, bookkeeping) — same as one transfer.
pub const GAS_BATCH_BASE: u64 = GAS_PER_TRANSFER;
/// Gas per native-transfer step inside a batch (cheaper than a standalone transfer: no extra
/// signature check or nonce bump). 16 transfers ≈ 133k gas vs 336k as separate txs.
pub const GAS_PER_BATCH_TRANSFER: u64 = 7_000;
/// Gas per contract-call step inside a batch, on top of the interpreter gas the call consumed.
pub const GAS_PER_BATCH_CONTRACT_CALL_STEP: u64 = 7_000;
/// Total interpreter gas shared by **all** contract-call steps of one batch (one call's worth),
/// so a batch can never consume more VM work than a single `ContractCall`.
pub const GAS_BATCH_CONTRACT_BUDGET: u64 = GAS_PER_CONTRACT_CALL;

/// Most gas a VM-executing payload can consume (contract call, batch with a call step, deploy), or
/// `None` for payloads with a fixed, small gas cost. With the up-front gas rule active
/// ([`crate::ExecutionHistory::vm_gas_upfront_from`]) the sender must hold the fee for this much gas
/// (plus any native value) before the VM runs, and a failing tx is charged the gas it consumed, so
/// VM work is always paid for (internal review 2026-11, VM-2).
///
/// Uses the default per-call limit [`GAS_PER_CONTRACT_CALL`]; a network with its own limit
/// ([`crate::ExecutionHistory::contract_call_gas_limit`]) uses [`max_vm_gas_with`] / [`Vm::max_vm_gas`].
pub fn max_vm_gas(payload: &TransactionPayload) -> Option<u64> {
    max_vm_gas_with(payload, GAS_PER_CONTRACT_CALL)
}

/// Interpreter budget under a declared gas limit: `max_budget` when nothing is declared, else what
/// the declared total leaves after the payload's `fixed` gas (never above `max_budget`).
fn declared_budget(max_budget: u64, declared: u64, fixed: u64) -> u64 {
    if declared == 0 {
        max_budget
    } else {
        max_budget.min(declared.saturating_sub(fixed))
    }
}

/// Fixed (non-interpreter) gas of a batch with `n` steps: envelope plus one step charge each.
fn batch_fixed_gas(n: usize) -> u64 {
    GAS_BATCH_BASE.saturating_add(
        GAS_PER_BATCH_TRANSFER
            .max(GAS_PER_BATCH_CONTRACT_CALL_STEP)
            .saturating_mul(n as u64),
    )
}

/// Most gas a VM payload may use under the network budget `call_gas_limit` and a declared
/// `gas_limit` (`0` = none). This is what the up-front VM fee check reserves.
pub fn max_vm_gas_declared(
    payload: &TransactionPayload,
    call_gas_limit: u64,
    gas_limit: u64,
) -> Option<u64> {
    max_vm_gas_with(payload, call_gas_limit)
        .map(|m| if gas_limit == 0 { m } else { m.min(gas_limit) })
}

/// [`max_vm_gas`] for a network whose per-call interpreter budget is `call_gas_limit`.
pub fn max_vm_gas_with(payload: &TransactionPayload, call_gas_limit: u64) -> Option<u64> {
    match payload {
        TransactionPayload::ContractCall { .. }
        | TransactionPayload::ContractCallWithValue { .. } => Some(call_gas_limit),
        TransactionPayload::Batch { calls } => {
            let n = calls.len() as u64;
            let has_call = calls
                .iter()
                .any(|c| !matches!(c, BatchCall::Transfer { .. }));
            let steps = GAS_PER_BATCH_TRANSFER
                .max(GAS_PER_BATCH_CONTRACT_CALL_STEP)
                .saturating_mul(n);
            Some(
                GAS_BATCH_BASE
                    .saturating_add(steps)
                    .saturating_add(if has_call { call_gas_limit } else { 0 }),
            )
        }
        // A vote that decides Allow installs the pending deploy and runs its init code (up to
        // `GAS_PER_CONTRACT_DEPLOY_INIT`); the payload alone cannot tell which vote decides, so every
        // vote reserves that much. Before the up-front gas rule this only affects node-local checks.
        TransactionPayload::QaPoolVote { .. } => {
            Some(GAS_PER_QA_POOL_VOTE.saturating_add(GAS_PER_CONTRACT_DEPLOY_INIT))
        }
        p => p.as_contract_deploy().map(|(bytecode, ..)| {
            if contract_deploy_uses_init_code(bytecode) {
                GAS_PER_CONTRACT_DEPLOY.saturating_add(GAS_PER_CONTRACT_DEPLOY_INIT)
            } else {
                GAS_PER_CONTRACT_DEPLOY
            }
        }),
    }
}

/// Successful VM / tx application outcome (for receipts and simulation).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VmExecutionResult {
    pub gas_used: u64,
    pub return_data: Vec<u8>,
    pub logs: Vec<ExecutionLog>,
}

/// Minimal state for Transfer-only execution (used by parallel path).
pub trait TransferState {
    fn get(&self, id: &AccountId) -> Option<AccountState>;
    fn get_mut(&mut self, id: &AccountId) -> Option<&mut AccountState>;
    fn insert(&mut self, account: boing_primitives::Account);
}

impl TransferState for StateStore {
    fn get(&self, id: &AccountId) -> Option<AccountState> {
        self.get(id).cloned()
    }
    fn get_mut(&mut self, id: &AccountId) -> Option<&mut AccountState> {
        self.get_mut(id)
    }
    fn insert(&mut self, account: boing_primitives::Account) {
        self.insert(account);
    }
}

impl TransferState for super::parallel::ExecutionView {
    fn get(&self, id: &AccountId) -> Option<AccountState> {
        self.get(id)
    }
    fn get_mut(&mut self, id: &AccountId) -> Option<&mut AccountState> {
        self.get_mut(id)
    }
    fn insert(&mut self, account: boing_primitives::Account) {
        self.insert(account);
    }
}

fn default_qa_registry() -> RuleRegistry {
    RuleRegistry::new()
}

/// Committed (canonical) QA policy in `state`: the stored governance JSON, else the protocol
/// defaults (`RuleRegistry::new()`, [`QaPoolGovernanceConfig::canonical_default`]: public QA pool,
/// v0.1.24). Stored JSON
/// is validated when written, so a parse failure here falls back to the default.
pub fn canonical_qa_policy(state: &StateStore) -> (RuleRegistry, QaPoolGovernanceConfig) {
    canonical_qa_policy_at(state, false)
}

/// [`canonical_qa_policy`] at a height where the QA v2 rules are `qa_v2` active: with no committed
/// `qa_pool_config`, the default pool is then [`QaPoolGovernanceConfig::canonical_default_v2`]
/// (validator-sized stake to vote, 3-vote quorum) instead of [`QaPoolGovernanceConfig::canonical_default`].
pub fn canonical_qa_policy_at(
    state: &StateStore,
    qa_v2: bool,
) -> (RuleRegistry, QaPoolGovernanceConfig) {
    canonical_qa_policy_for_network(state, qa_v2, None)
}

/// [`canonical_qa_policy_at`] with this network's QA v2 reviewer stake
/// ([`crate::ExecutionHistory::qa_v2_min_voter_stake`]; `None` = the protocol default). Only the
/// v2 default pool changes; a committed `qa_pool_config` always wins.
pub fn canonical_qa_policy_for_network(
    state: &StateStore,
    qa_v2: bool,
    qa_v2_min_voter_stake: Option<u128>,
) -> (RuleRegistry, QaPoolGovernanceConfig) {
    let p = state.qa_policy();
    let registry = p
        .registry_json
        .as_deref()
        .and_then(|b| boing_qa::rule_registry_from_json(b).ok())
        .unwrap_or_else(default_qa_registry);
    let pool = p
        .pool_config_json
        .as_deref()
        .and_then(|b| boing_qa::qa_pool_config_from_json(b).ok())
        .unwrap_or_else(|| {
            if qa_v2 {
                let mut c = QaPoolGovernanceConfig::canonical_default_v2();
                if let Some(s) = qa_v2_min_voter_stake {
                    c.min_voter_stake = s;
                }
                c
            } else {
                QaPoolGovernanceConfig::canonical_default()
            }
        });
    (registry, pool)
}

/// From `qa_canonical_from` with consensus governance on: execute every on-chain `qa_registry` /
/// `qa_pool_config` proposal whose cooling has ended (at `block_timestamp`) and store its value as
/// the committed QA policy. Invalid JSON is dropped (the proposal is consumed). Other keys are left
/// untouched. Returns the number of policy updates applied.
pub fn apply_due_qa_governance(state: &mut StateStore, block_timestamp: u64) -> usize {
    use boing_governance::ProposalPhase;
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(block_timestamp);
    let due: Vec<u64> = state
        .governance()
        .engine()
        .list()
        .into_iter()
        .filter(|p| p.target_key == "qa_registry" || p.target_key == "qa_pool_config")
        .filter(|p| match p.phase {
            ProposalPhase::Cooling => p.cooling_ends_at.is_some_and(|t| now >= t),
            ProposalPhase::Execution => p.execution_ends_at.is_some_and(|t| now <= t),
            _ => false,
        })
        .map(|p| p.id)
        .collect();
    let mut applied = 0;
    for id in due {
        let engine = state.governance_mut().engine_mut();
        if engine.get(id).map(|p| p.phase) == Some(ProposalPhase::Cooling)
            && engine.advance_to_execution(id, now).is_err()
        {
            continue;
        }
        let Ok((key, value)) = engine.execute(id, now) else {
            continue;
        };
        if key == "qa_registry" {
            if boing_qa::rule_registry_from_json(&value).is_ok() {
                state.qa_policy_mut().registry_json = Some(value);
                applied += 1;
            }
        } else if boing_qa::qa_pool_config_from_json(&value).is_ok() {
            state.qa_policy_mut().pool_config_json = Some(value);
            applied += 1;
        }
    }
    applied
}

/// Leader rule and stake-set epoch length that `ReportLivenessV2` needs to re-derive view leaders
/// in execution. Every node of a network must use the same values (they already must, for
/// consensus v2 itself to agree on leaders).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LivenessV2Schedule {
    pub leader_rule: boing_primitives::LivenessLeaderRule,
    /// Stake validator set refresh interval (`0` = the set never changes).
    pub epoch_len: u64,
}

/// Virtual machine for executing transactions.
#[derive(Clone)]
pub struct Vm {
    /// Same rule set as mempool deploy QA (`check_contract_deploy_full_with_metadata`), with the
    /// native-value opcodes rejected (blocks below [`Self::native_value_from`]).
    qa_registry: RuleRegistry,
    /// The same registry accepting the native-value opcodes (blocks from the activation height).
    qa_registry_native: RuleRegistry,
    /// From this height contract calls may carry native value and the native-value opcodes execute
    /// (`BALANCE`, `CALLVALUE`, `SELFBALANCE`, `NATIVE_TRANSFER`). 0 = from genesis.
    native_value_from: u64,
    /// From this height the VM hardening rules apply (audit #61 items 3, 22, 23). 0 = from genesis.
    vm_hardening_from: u64,
    equivocation_slash_from: u64,
    /// Consensus-ordered liveness slash (`ReportLiveness`). `None` = never admitted.
    liveness_slash_from: Option<u64>,
    /// How consensus v2 leaders are chosen and how long a stake-set epoch is, for
    /// `ReportLivenessV2`. `None` (no stake set, or anchors) refuses v2 liveness reports.
    liveness_v2_schedule: Option<LivenessV2Schedule>,
    /// Consensus v2 activation height (`ReportEquivocationV2` is valid from here). `None` = never.
    consensus_v2_from: Option<u64>,
    /// Inventory-free Boing ↔ Base bridge (`BridgeLockToBase` / `BridgeClaimFromBase`).
    /// `None` = never admitted.
    bridge_from: Option<u64>,
    /// This network's Boing chain id, bound into bridge claim digests and used to pick the one
    /// paired Base chain ([`boing_primitives::bridge_paired_base_chain_id`]). Bridge txs are
    /// rejected while it is `None`.
    bridge_chain_id: Option<u64>,
    /// Native vesting (`VestingCreate` / `VestingClaim`). `None` = never admitted. Default
    /// `Some(0)` (new chains and mainnet run it from genesis); see
    /// [`crate::ExecutionHistory::vesting_from`].
    vesting_from: Option<u64>,
    /// Native multisig (`MultisigCreate` / `MultisigPropose` / `MultisigApprove`). `None` = never
    /// admitted. Default `None` everywhere until a release turns it on; see
    /// [`crate::ExecutionHistory::multisig_from`].
    multisig_from: Option<u64>,
    execution_safety_from: Option<u64>,
    /// Tx 33 refused in execution from this height; see
    /// [`crate::ExecutionHistory::bls_aggregate_resolve_refused_from`].
    bls_aggregate_resolve_refused_from: Option<u64>,
    vm_jump_strict_from: u64,
    /// Interpreter budget of one contract call (and of all call steps of one batch). Default
    /// [`GAS_PER_CONTRACT_CALL`]; a network history may set its own (mainnet beta: 10M).
    call_gas_limit: u64,
    /// Canonical on-chain QA policy gate (`None` = off). See [`ExecutionHistory::qa_canonical_from`].
    ///
    /// [`ExecutionHistory::qa_canonical_from`]: crate::ExecutionHistory::qa_canonical_from
    qa_canonical_from: Option<u64>,
    /// QA v2 rules (blocklist prefix match, scam patterns at instruction boundaries, stricter
    /// default canonical pool). `None` = never. See [`crate::ExecutionHistory::qa_v2_from`].
    qa_v2_from: Option<u64>,
    qa_v2_min_voter_stake: Option<u128>,
    /// Pool membership / quorum / voter-reward knobs (execution-time public votes).
    qa_pool_config: QaPoolGovernanceConfig,
    /// Chain id for v2 validator registration proofs (security review #14); `None` = v1 only.
    registration_chain_id: Option<u64>,
    /// From this height only the v2 (chain-bound) registration proof is accepted.
    registration_v2_from: u64,
    /// From this height the 2026-10-17 security-review rules apply (#6, #10, #11); 0 = from genesis.
    security_v4_from: u64,
    /// From this height the ledger is in base units (10^18 per BOING); whole-BOING prices (bond, name
    /// rent, QA reward / min stake) are scaled by [`Denomination::scale`]. 0 = from genesis.
    base_units_from: u64,
    /// Media blob PutBlob activation: `None` = feature off; `Some(h)` = active at height ≥ `h`.
    media_blobs_from: Option<u64>,
    /// Phase 3: pin `blobs_root` into [`boing_primitives::BlockHeader`] from this height.
    /// `None` = omit field (historical encoding). Independent of PutBlob activation.
    blobs_root_header_from: Option<u64>,
    /// Phase 7: raise Put/Announce max toward 256 MiB from this height. `None` = stay at 16 MiB.
    media_blobs_phase7_cap_from: Option<u64>,
    /// Phase 32: flip multi-pin committee from Ed25519 tx 32 → BLS aggregate tx 33.
    /// `None` = Phase 31 policy (multi-pin default stays 32).
    bls_committee_flip_from: Option<u64>,
    /// Governance consensus txs (indices 37–39). `None` = never admitted.
    governance_consensus_from: Option<u64>,
    /// Blake3 opcode activation. `None` = never.
    blake3_from: Option<u64>,
}

impl Vm {
    pub fn set_registration_proof_rule(&mut self, chain_id: Option<u64>, v2_from: u64) {
        self.registration_chain_id = chain_id;
        self.registration_v2_from = v2_from;
    }

    /// Activation height of the security-review v4 rules (sender-keyed name commitments, open-validator
    /// registry cap, no deregistering while jailed).
    pub fn set_security_v4_from(&mut self, from: u64) {
        self.security_v4_from = from;
    }

    pub fn security_v4_from(&self) -> u64 {
        self.security_v4_from
    }

    pub fn set_base_units_from(&mut self, from: u64) {
        self.base_units_from = from;
    }

    /// Enable L1 media blobs from `height` (`None` disables PutBlob).
    pub fn set_media_blobs_from(&mut self, from: Option<u64>) {
        self.media_blobs_from = from;
    }

    pub fn media_blobs_from(&self) -> Option<u64> {
        self.media_blobs_from
    }

    pub fn media_blobs_active(&self, height: u64) -> bool {
        self.media_blobs_from.is_some_and(|h| height >= h)
    }

    /// Phase 7 gated cap raise (`None` keeps the 16 MiB live max — Fly-safe default).
    pub fn set_media_blobs_phase7_cap_from(&mut self, from: Option<u64>) {
        self.media_blobs_phase7_cap_from = from;
    }

    pub fn media_blobs_phase7_cap_from(&self) -> Option<u64> {
        self.media_blobs_phase7_cap_from
    }

    /// Phase 32 BLS multi-pin committee flip (`None` keeps Ed25519 tx 32 default).
    pub fn set_bls_committee_flip_from(&mut self, from: Option<u64>) {
        self.bls_committee_flip_from = from;
    }

    pub fn bls_committee_flip_from(&self) -> Option<u64> {
        self.bls_committee_flip_from
    }

    /// Enable governance consensus txs from `height` (`None` = never).
    pub fn set_governance_consensus_from(&mut self, from: Option<u64>) {
        self.governance_consensus_from = from;
    }

    pub fn governance_consensus_from(&self) -> Option<u64> {
        self.governance_consensus_from
    }

    pub fn governance_consensus_active(&self, height: u64) -> bool {
        boing_governance::consensus_tx::consensus_txs_active(self.governance_consensus_from, height)
    }

    pub fn set_blake3_from(&mut self, from: Option<u64>) {
        self.blake3_from = from;
    }

    pub fn blake3_from(&self) -> Option<u64> {
        self.blake3_from
    }

    pub fn blake3_active(&self, height: u64) -> bool {
        crate::blake3_opcode_active(self.blake3_from, height)
    }

    pub fn media_blob_max_bytes(&self, height: u64) -> usize {
        media_blob_max_bytes_at(height, self.media_blobs_phase7_cap_from)
    }

    /// Enable header `blobs_root` from `height` (`None` keeps the field omitted).
    pub fn set_blobs_root_header_from(&mut self, from: Option<u64>) {
        self.blobs_root_header_from = from;
    }

    pub fn blobs_root_header_from(&self) -> Option<u64> {
        self.blobs_root_header_from
    }

    pub fn blobs_root_header_active(&self, height: u64) -> bool {
        self.blobs_root_header_from.is_some_and(|h| height >= h)
    }

    pub fn base_units_from(&self) -> u64 {
        self.base_units_from
    }

    /// Activation height of the native-value rules (value on contract calls, native opcodes).
    pub fn set_native_value_from(&mut self, from: u64) {
        self.native_value_from = from;
    }

    pub fn native_value_from(&self) -> u64 {
        self.native_value_from
    }

    pub fn native_value_active(&self, height: u64) -> bool {
        height >= self.native_value_from
    }

    /// Activation height of the VM hardening rules (init-runtime QA, memory gas, stack cap).
    pub fn set_vm_hardening_from(&mut self, from: u64) {
        self.vm_hardening_from = from;
    }

    pub fn vm_hardening_from(&self) -> u64 {
        self.vm_hardening_from
    }

    pub fn vm_hardening_active(&self, height: u64) -> bool {
        height >= self.vm_hardening_from
    }

    /// Activation height of consensus-ordered equivocation slashing (#125).
    pub fn set_equivocation_slash_from(&mut self, from: u64) {
        self.equivocation_slash_from = from;
    }

    pub fn equivocation_slash_from(&self) -> u64 {
        self.equivocation_slash_from
    }

    pub fn equivocation_slash_active(&self, height: u64) -> bool {
        height >= self.equivocation_slash_from
    }

    /// Activation height of consensus-ordered liveness slashing (H2). `None` = never.
    /// Consensus v2 activation height (security review 2026-11). `None` = never.
    pub fn set_consensus_v2_from(&mut self, from: Option<u64>) {
        self.consensus_v2_from = from;
    }

    pub fn consensus_v2_from(&self) -> Option<u64> {
        self.consensus_v2_from
    }

    pub fn consensus_v2_active(&self, height: u64) -> bool {
        matches!(self.consensus_v2_from, Some(h) if height >= h)
    }

    pub fn set_liveness_slash_from(&mut self, from: Option<u64>) {
        self.liveness_slash_from = from;
    }

    pub fn liveness_slash_from(&self) -> Option<u64> {
        self.liveness_slash_from
    }

    /// Leader rule and stake-set epoch length for `ReportLivenessV2` (host sets it only for a
    /// stake validator set without anchors; see [`LivenessV2Schedule`]).
    pub fn set_liveness_v2_schedule(&mut self, schedule: Option<LivenessV2Schedule>) {
        self.liveness_v2_schedule = schedule;
    }

    pub fn liveness_v2_schedule(&self) -> Option<LivenessV2Schedule> {
        self.liveness_v2_schedule
    }

    pub fn liveness_slash_active(&self, height: u64) -> bool {
        matches!(self.liveness_slash_from, Some(h) if height >= h)
    }

    /// Activation height of the Boing ↔ Base bridge (`None` = never) and this network's chain id
    /// (required while the bridge is on; see [`Self::bridge_chain_id`]).
    pub fn set_bridge(&mut self, from: Option<u64>, boing_chain_id: Option<u64>) {
        self.bridge_from = from;
        self.bridge_chain_id = boing_chain_id;
    }

    pub fn bridge_from(&self) -> Option<u64> {
        self.bridge_from
    }

    pub fn bridge_chain_id(&self) -> Option<u64> {
        self.bridge_chain_id
    }

    pub fn bridge_active(&self, height: u64) -> bool {
        matches!(self.bridge_from, Some(h) if height >= h)
    }

    /// Activation height of native vesting (`None` = never).
    pub fn set_vesting_from(&mut self, from: Option<u64>) {
        self.vesting_from = from;
    }

    pub fn vesting_from(&self) -> Option<u64> {
        self.vesting_from
    }

    pub fn vesting_active(&self, height: u64) -> bool {
        matches!(self.vesting_from, Some(h) if height >= h)
    }

    /// Activation height of native multisig (`None` = never).
    pub fn set_multisig_from(&mut self, from: Option<u64>) {
        self.multisig_from = from;
    }

    pub fn execution_safety_from(&self) -> Option<u64> {
        self.execution_safety_from
    }
    pub fn set_execution_safety_from(&mut self, from: Option<u64>) {
        self.execution_safety_from = from;
    }
    pub fn execution_safety_active(&self, height: u64) -> bool {
        self.execution_safety_from.is_some_and(|h| height >= h)
    }

    pub fn multisig_from(&self) -> Option<u64> {
        self.multisig_from
    }

    pub fn set_bls_aggregate_resolve_refused_from(&mut self, from: Option<u64>) {
        self.bls_aggregate_resolve_refused_from = from;
    }

    pub fn bls_aggregate_resolve_refused_from(&self) -> Option<u64> {
        self.bls_aggregate_resolve_refused_from
    }

    pub fn multisig_active(&self, height: u64) -> bool {
        matches!(self.multisig_from, Some(h) if height >= h)
    }

    /// Activation height of the strict-jump rules (#147: taken OOB `JumpI` faults,
    /// `NativeAmountExceedsU128`).
    /// Per-call interpreter budget (see [`crate::ExecutionHistory::contract_call_gas_limit`]).
    pub fn set_call_gas_limit(&mut self, limit: u64) {
        self.call_gas_limit = limit;
    }

    pub fn call_gas_limit(&self) -> u64 {
        self.call_gas_limit
    }

    /// [`max_vm_gas`] under this VM's per-call budget.
    pub fn max_vm_gas(&self, payload: &TransactionPayload) -> Option<u64> {
        max_vm_gas_with(payload, self.call_gas_limit)
    }

    pub fn set_vm_jump_strict_from(&mut self, from: u64) {
        self.vm_jump_strict_from = from;
    }

    pub fn vm_jump_strict_from(&self) -> u64 {
        self.vm_jump_strict_from
    }

    pub fn vm_jump_strict_active(&self, height: u64) -> bool {
        height >= self.vm_jump_strict_from
    }

    /// Activation height of the canonical on-chain QA policy (v0.1.23); `None` = off.
    pub fn set_qa_canonical_from(&mut self, from: Option<u64>) {
        self.qa_canonical_from = from;
    }

    pub fn qa_canonical_from(&self) -> Option<u64> {
        self.qa_canonical_from
    }

    pub fn qa_canonical_active(&self, height: u64) -> bool {
        matches!(self.qa_canonical_from, Some(f) if height >= f)
    }

    /// Activation height of the QA v2 rules; `None` = off.
    pub fn set_qa_v2_from(&mut self, from: Option<u64>) {
        self.qa_v2_from = from;
    }

    pub fn qa_v2_from(&self) -> Option<u64> {
        self.qa_v2_from
    }

    /// QA v2 default-pool reviewer stake override (whole BOING; see
    /// [`crate::ExecutionHistory::qa_v2_min_voter_stake`]).
    pub fn set_qa_v2_min_voter_stake(&mut self, stake: Option<u128>) {
        self.qa_v2_min_voter_stake = stake;
    }

    pub fn qa_v2_min_voter_stake(&self) -> Option<u128> {
        self.qa_v2_min_voter_stake
    }

    pub fn qa_v2_active(&self, height: u64) -> bool {
        matches!(self.qa_v2_from, Some(f) if height >= f)
    }

    /// From the canonical QA gate: drop (reject) on-chain Unsure items left undecided for
    /// `review_window_blocks` of the committed pool config. Runs at the start of the block, with
    /// the canonical VM. Returns how many items expired.
    ///
    /// Items registered once the QA v2 rules are active carry their block timestamp and expire
    /// `review_window_secs` after it (by block timestamps), so the window does not depend on block
    /// speed. Older items keep the `review_window_blocks` rule.
    pub fn expire_qa_pending(
        &self,
        state: &mut StateStore,
        block_height: u64,
        block_timestamp: u64,
    ) -> usize {
        if !self.qa_canonical_active(block_height) {
            return 0;
        }
        let expired = state.qa_pending_expired_at(
            block_height,
            block_timestamp,
            self.qa_pool_config.review_window_blocks,
            self.qa_pool_config.review_window_secs,
        );
        for s in &expired {
            let _ = state.remove_qa_pending(s);
        }
        expired.len()
    }

    /// A copy of this VM (same activation heights) running the committed on-chain QA policy in
    /// `state` instead of the node-local one. Used for block execution from `qa_canonical_from`.
    pub fn with_canonical_qa(&self, state: &StateStore, height: u64) -> Vm {
        let (registry, pool) = canonical_qa_policy_for_network(
            state,
            self.qa_v2_active(height),
            self.qa_v2_min_voter_stake,
        );
        let mut vm = self.clone();
        vm.set_qa_policies(registry, pool);
        vm
    }

    /// `exec_ctx` with [`VmExecutionContext::native_value`] / [`VmExecutionContext::vm_hardening`]
    /// set from its block height.
    fn ctx_at(&self, exec_ctx: VmExecutionContext) -> VmExecutionContext {
        VmExecutionContext {
            native_value: self.native_value_active(exec_ctx.block_height),
            vm_hardening: self.vm_hardening_active(exec_ctx.block_height),
            blake3_opcode: self.blake3_active(exec_ctx.block_height),
            jump_strict: self.vm_jump_strict_active(exec_ctx.block_height),
            qa_canonical: self.qa_canonical_active(exec_ctx.block_height),
            execution_safety: self.execution_safety_active(exec_ctx.block_height),
            ..exec_ctx
        }
    }

    /// Deploy QA registry for a block: native-value / Blake3 opcodes accepted only once active.
    fn qa_at(&self, exec_ctx: VmExecutionContext) -> RuleRegistry {
        let base = if exec_ctx.native_value {
            self.qa_registry_native.clone()
        } else {
            self.qa_registry.clone()
        };
        base.with_blake3_opcodes(exec_ctx.blake3_opcode)
            .with_qa_v2_rules(self.qa_v2_active(exec_ctx.block_height))
    }

    /// Ledger unit at `height`.
    pub fn denomination_at(&self, height: u64) -> boing_primitives::Denomination {
        if height >= self.base_units_from {
            boing_primitives::Denomination::BaseUnits
        } else {
            boing_primitives::Denomination::WholeBoing
        }
    }

    /// `(chain id, v2-only-from height)` of the validator registration proof rule.
    pub fn registration_proof_rule(&self) -> (Option<u64>, u64) {
        (self.registration_chain_id, self.registration_v2_from)
    }

    fn registration_proof_ok(
        &self,
        height: u64,
        owner: &AccountId,
        node_id: &AccountId,
        sig: &[u8],
    ) -> bool {
        let v2 = self.registration_chain_id.is_some_and(|c| {
            boing_primitives::verify_validator_registration_v2(owner, node_id, sig, c)
        });
        match self.registration_chain_id {
            Some(_) if height >= self.registration_v2_from => v2,
            _ => v2 || boing_primitives::verify_validator_registration(owner, node_id, sig),
        }
    }

    pub fn new() -> Self {
        Self {
            qa_registry_native: default_qa_registry().with_native_value_opcodes(true),
            qa_registry: default_qa_registry(),
            native_value_from: 0,
            vm_hardening_from: 0,
            equivocation_slash_from: 0,
            liveness_slash_from: None,
            liveness_v2_schedule: None,
            consensus_v2_from: None,
            bridge_from: None,
            bridge_chain_id: None,
            vesting_from: Some(0),
            multisig_from: None,
            execution_safety_from: Some(0),
            bls_aggregate_resolve_refused_from: None,
            vm_jump_strict_from: 0,
            call_gas_limit: GAS_PER_CONTRACT_CALL,
            qa_canonical_from: None,
            qa_v2_from: None,
            qa_v2_min_voter_stake: None,
            qa_pool_config: QaPoolGovernanceConfig::development_default(),
            registration_chain_id: None,
            registration_v2_from: 0,
            security_v4_from: 0,
            base_units_from: 0,
            media_blobs_from: None,
            blobs_root_header_from: None,
            media_blobs_phase7_cap_from: None,
            bls_committee_flip_from: None,
            governance_consensus_from: None,
            blake3_from: None,
        }
    }

    /// Use the same [RuleRegistry] as the node mempool so execution rejects the same deploys as admission.
    pub fn with_qa_registry(qa_registry: RuleRegistry) -> Self {
        Self {
            qa_registry_native: qa_registry.clone().with_native_value_opcodes(true),
            qa_registry: qa_registry.with_native_value_opcodes(false),
            native_value_from: 0,
            vm_hardening_from: 0,
            equivocation_slash_from: 0,
            liveness_slash_from: None,
            liveness_v2_schedule: None,
            consensus_v2_from: None,
            bridge_from: None,
            bridge_chain_id: None,
            vesting_from: Some(0),
            multisig_from: None,
            execution_safety_from: Some(0),
            bls_aggregate_resolve_refused_from: None,
            vm_jump_strict_from: 0,
            call_gas_limit: GAS_PER_CONTRACT_CALL,
            qa_canonical_from: None,
            qa_v2_from: None,
            qa_v2_min_voter_stake: None,
            qa_pool_config: QaPoolGovernanceConfig::development_default(),
            registration_chain_id: None,
            registration_v2_from: 0,
            security_v4_from: 0,
            base_units_from: 0,
            media_blobs_from: None,
            blobs_root_header_from: None,
            media_blobs_phase7_cap_from: None,
            bls_committee_flip_from: None,
            governance_consensus_from: None,
            blake3_from: None,
        }
    }

    /// Registry + pool governance (public membership, voter rewards).
    pub fn with_qa_policies(
        qa_registry: RuleRegistry,
        qa_pool_config: QaPoolGovernanceConfig,
    ) -> Self {
        Self {
            qa_registry_native: qa_registry.clone().with_native_value_opcodes(true),
            qa_registry: qa_registry.with_native_value_opcodes(false),
            native_value_from: 0,
            vm_hardening_from: 0,
            equivocation_slash_from: 0,
            liveness_slash_from: None,
            liveness_v2_schedule: None,
            consensus_v2_from: None,
            bridge_from: None,
            bridge_chain_id: None,
            vesting_from: Some(0),
            multisig_from: None,
            execution_safety_from: Some(0),
            bls_aggregate_resolve_refused_from: None,
            vm_jump_strict_from: 0,
            call_gas_limit: GAS_PER_CONTRACT_CALL,
            qa_canonical_from: None,
            qa_v2_from: None,
            qa_v2_min_voter_stake: None,
            qa_pool_config,
            registration_chain_id: None,
            registration_v2_from: 0,
            security_v4_from: 0,
            base_units_from: 0,
            media_blobs_from: None,
            blobs_root_header_from: None,
            media_blobs_phase7_cap_from: None,
            bls_committee_flip_from: None,
            governance_consensus_from: None,
            blake3_from: None,
        }
    }

    /// Replace the QA registry and pool config **in place**, keeping every activation height
    /// (media blobs, Blake3, governance txs, VM hardening, …). Rebuilding the VM with
    /// [`Self::with_qa_policies`] would reset those gates to their defaults, so a runtime QA policy
    /// update (operator RPC, governance, `--qa-registry`) must use this instead.
    pub fn set_qa_policies(
        &mut self,
        qa_registry: RuleRegistry,
        qa_pool_config: QaPoolGovernanceConfig,
    ) {
        self.qa_registry_native = qa_registry.clone().with_native_value_opcodes(true);
        self.qa_registry = qa_registry.with_native_value_opcodes(false);
        self.qa_pool_config = qa_pool_config;
    }

    /// Reference to the QA registry used for contract deploy execution checks.
    pub fn qa_registry(&self) -> &RuleRegistry {
        &self.qa_registry
    }

    pub fn qa_pool_config(&self) -> &QaPoolGovernanceConfig {
        &self.qa_pool_config
    }

    /// Execute Transfer tx against any TransferState (for parallel path).
    pub fn execute_transfer<S: TransferState>(
        &self,
        tx: &Transaction,
        state: &mut S,
    ) -> Result<VmExecutionResult, VmError> {
        let sender_state = state.get(&tx.sender).ok_or(VmError::AccountNotFound)?;
        if sender_state.nonce != tx.nonce {
            return Err(VmError::InvalidNonce {
                expected: sender_state.nonce,
                got: tx.nonce,
            });
        }
        let TransactionPayload::Transfer { to, amount } = &tx.payload else {
            return Err(VmError::NotImplemented("Not a Transfer"));
        };
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.balance = sender_state
            .balance
            .checked_sub(*amount)
            .ok_or(VmError::InsufficientBalance)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        let to_state = state.get_mut(to);
        match to_state {
            Some(s) => s.balance = s.balance.saturating_add(*amount),
            None => {
                state.insert(boing_primitives::Account {
                    id: *to,
                    state: boing_primitives::AccountState {
                        balance: *amount,
                        nonce: 0,
                        stake: 0,
                        ..Default::default()
                    },
                });
            }
        }
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: Vec::new(),
            logs: Vec::new(),
        })
    }

    /// Execute a single transaction against the state (block height / timestamp default to zero).
    pub fn execute(
        &self,
        tx: &Transaction,
        state: &mut StateStore,
    ) -> Result<VmExecutionResult, VmError> {
        self.execute_with_context(tx, state, VmExecutionContext::default())
    }

    /// Execute with block context for **`BlockHeight` (`0x40`)** / **`Timestamp` (`0x41`)** opcodes inside contract code.
    pub fn execute_with_context(
        &self,
        tx: &Transaction,
        state: &mut StateStore,
        exec_ctx: VmExecutionContext,
    ) -> Result<VmExecutionResult, VmError> {
        self.execute_with_context_metered(tx, state, exec_ctx).0
    }

    /// Like [`Self::execute_with_context`], and also returns the gas the tx consumed before it
    /// failed (`0` on success, and for failures before any VM work, e.g. a bad nonce). Interpreter
    /// gas of a failed contract call, batch step or deploy init is counted, including nested
    /// `CALL` frames, so a failing tx can be charged for the work it made every validator do
    /// (internal review 2026-11, VM-2).
    pub fn execute_with_context_metered(
        &self,
        tx: &Transaction,
        state: &mut StateStore,
        exec_ctx: VmExecutionContext,
    ) -> (Result<VmExecutionResult, VmError>, u64) {
        self.execute_with_context_metered_limit(tx, state, exec_ctx, 0)
    }

    /// Like [`Self::execute_with_context_metered`] under a declared gas limit (`0` = none): a
    /// contract call, batch or deploy may use at most `gas_limit` gas in total (still capped by the
    /// network's per-call budget); going over fails the tx with `OutOfGas`.
    pub fn execute_with_context_metered_limit(
        &self,
        tx: &Transaction,
        state: &mut StateStore,
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
    ) -> (Result<VmExecutionResult, VmError>, u64) {
        let mut failed_gas = 0u64;
        let mut r = self.execute_inner(tx, state, exec_ctx, gas_limit, &mut failed_gas);
        // Fixed (non-interpreter) gas can exceed a tiny declared limit; the total is what counts.
        if gas_limit != 0 && max_vm_gas_with(&tx.payload, 0).is_some() {
            if let Ok(out) = &r {
                if out.gas_used > gas_limit {
                    failed_gas = gas_limit;
                    r = Err(VmError::OutOfGas);
                }
            }
        }
        if r.is_ok() {
            failed_gas = 0;
        }
        (r, failed_gas)
    }

    fn execute_inner(
        &self,
        tx: &Transaction,
        state: &mut StateStore,
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        let exec_ctx = self.ctx_at(exec_ctx);
        // Nonce validation
        let sender_state = state.get(&tx.sender).ok_or(VmError::AccountNotFound)?;
        if sender_state.nonce != tx.nonce {
            return Err(VmError::InvalidNonce {
                expected: sender_state.nonce,
                got: tx.nonce,
            });
        }

        let gas_used = match &tx.payload {
            TransactionPayload::Bond { amount } => {
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                sender_state.balance = sender_state
                    .balance
                    .checked_sub(*amount)
                    .ok_or(VmError::InsufficientBalance)?;
                sender_state.stake = sender_state.stake.saturating_add(*amount);
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::BOND
            }
            TransactionPayload::Unbond { amount } => {
                let height = exec_ctx.block_height;
                let delay = boing_tokenomics::UNBONDING_DELAY_BLOCKS;
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                sender_state.stake = sender_state
                    .stake
                    .checked_sub(*amount)
                    .ok_or(VmError::InsufficientBalance)?;
                // Intentional anti-partial-exit (M2): a single unlock height covers the
                // combined `pending_unbond` bucket. Each Unbond restarts the delay for **all**
                // pending funds — there is no per-chunk unlock schedule in AccountState.
                sender_state.pending_unbond = sender_state.pending_unbond.saturating_add(*amount);
                sender_state.unbond_unlock_height = height.saturating_add(delay);
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::UNBOND
            }
            TransactionPayload::ClaimUnbond => {
                let height = exec_ctx.block_height;
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                if sender_state.pending_unbond == 0 {
                    return Err(VmError::InsufficientBalance);
                }
                if height < sender_state.unbond_unlock_height {
                    return Err(VmError::UnbondNotMature {
                        unlock_height: sender_state.unbond_unlock_height,
                        current_height: height,
                    });
                }
                let amount = sender_state.pending_unbond;
                sender_state.pending_unbond = 0;
                sender_state.unbond_unlock_height = 0;
                sender_state.balance = sender_state.balance.saturating_add(amount);
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::CLAIM_UNBOND
            }
            TransactionPayload::Transfer { to, amount } => {
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                sender_state.balance = sender_state
                    .balance
                    .checked_sub(*amount)
                    .ok_or(VmError::InsufficientBalance)?;
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;

                let to_state = state.get_mut(to);
                match to_state {
                    Some(s) => {
                        s.balance = s.balance.saturating_add(*amount);
                    }
                    None => {
                        state.insert(boing_primitives::Account {
                            id: *to,
                            state: boing_primitives::AccountState {
                                balance: *amount,
                                nonce: 0,
                                stake: 0,
                                ..Default::default()
                            },
                        });
                    }
                }
                GAS_PER_TRANSFER
            }
            TransactionPayload::ContractCall { contract, calldata } => {
                return self.execute_contract_call(
                    state, tx, contract, calldata, 0, exec_ctx, gas_limit, failed_gas,
                );
            }
            TransactionPayload::ContractCallWithValue {
                contract,
                calldata,
                value,
            } => {
                if !exec_ctx.native_value {
                    return Err(VmError::NativeValueNotActive);
                }
                return self.execute_contract_call(
                    state, tx, contract, calldata, *value, exec_ctx, gas_limit, failed_gas,
                );
            }
            TransactionPayload::ContractDeploy { .. }
            | TransactionPayload::ContractDeployWithPurpose { .. }
            | TransactionPayload::ContractDeployWithPurposeAndMetadata { .. } => {
                return self.execute_contract_deploy(state, tx, exec_ctx, gas_limit, failed_gas);
            }
            TransactionPayload::QaPoolVote { subject, vote } => {
                return self.execute_qa_pool_vote(
                    state, tx, *subject, *vote, exec_ctx, gas_limit, failed_gas,
                );
            }
            TransactionPayload::Batch { calls } => {
                return self.execute_batch(state, tx, calls, exec_ctx, gas_limit, failed_gas);
            }
            TransactionPayload::ValidatorRegister {
                node_id,
                node_signature,
            } => {
                let mut params = open_validator_params_at(state, exec_ctx.block_height)?;
                // The configured bond is whole BOING; the record and the debit are ledger units.
                params.bond = self
                    .denomination_at(exec_ctx.block_height)
                    .scale(params.bond);
                if !self.registration_proof_ok(
                    exec_ctx.block_height,
                    &tx.sender,
                    node_id,
                    node_signature,
                ) {
                    return Err(VmError::OpenValidator(
                        boing_state::OpenValidatorError::InvalidNodeSignature.to_string(),
                    ));
                }
                let balance = state.get(&tx.sender).map(|s| s.balance).unwrap_or(0);
                if balance < params.bond {
                    return Err(VmError::InsufficientBalance);
                }
                let v4 = exec_ctx.block_height >= self.security_v4_from;
                state
                    .open_validators_mut()
                    .register_with_cap(&params, exec_ctx.block_height, tx.sender, *node_id, v4)
                    .map_err(|e| VmError::OpenValidator(e.to_string()))?;
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                sender_state.balance = sender_state
                    .balance
                    .checked_sub(params.bond)
                    .ok_or(VmError::InsufficientBalance)?;
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::BOND
            }
            TransactionPayload::ValidatorDeregister { node_id } => {
                let params = open_validator_params_at(state, exec_ctx.block_height)?;
                let v4 = exec_ctx.block_height >= self.security_v4_from;
                let refund = state
                    .open_validators_mut()
                    .deregister_at(tx.sender, *node_id, exec_ctx.block_height, v4)
                    .map_err(|e| VmError::OpenValidator(e.to_string()))?;
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                if refund > 0 {
                    sender_state.pending_unbond =
                        sender_state.pending_unbond.saturating_add(refund);
                    sender_state.unbond_unlock_height = sender_state.unbond_unlock_height.max(
                        exec_ctx
                            .block_height
                            .saturating_add(params.deregister_delay),
                    );
                }
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::UNBOND
            }
            TransactionPayload::ValidatorUnjail { node_id } => {
                let _ = open_validator_params_at(state, exec_ctx.block_height)?;
                state
                    .open_validators_mut()
                    .unjail(tx.sender, *node_id, exec_ctx.block_height)
                    .map_err(|e| VmError::OpenValidator(e.to_string()))?;
                let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                sender_state.nonce = sender_state
                    .nonce
                    .checked_add(1)
                    .ok_or(VmError::NonceOverflow)?;
                base::UNBOND
            }
            TransactionPayload::NameCommit { .. }
            | TransactionPayload::NameRegister { .. }
            | TransactionPayload::NameRenew { .. }
            | TransactionPayload::NameTransfer { .. }
            | TransactionPayload::NameSetTarget { .. }
            | TransactionPayload::NameSetPrimary { .. }
            | TransactionPayload::NameRelease { .. } => execute_name_tx(
                state,
                tx,
                exec_ctx.block_height,
                exec_ctx.block_height >= self.security_v4_from,
                self.denomination_at(exec_ctx.block_height).unit(),
            )?,
            TransactionPayload::PutBlob {
                retention,
                content_type,
                data,
            } => {
                return self.execute_put_blob(
                    state,
                    tx,
                    *retention,
                    content_type,
                    data,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::BlobAnnounce {
                blob_id,
                size,
                retention,
                content_type,
            } => {
                return self.execute_blob_announce(
                    state,
                    tx,
                    blob_id,
                    *size,
                    *retention,
                    content_type,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::RenewMediaBlobPin {
                blob_id,
                size,
                extend_blocks,
            } => {
                return self.execute_renew_media_blob_pin(
                    state,
                    tx,
                    blob_id,
                    *size,
                    *extend_blocks,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::PayBlobSample {
                blob_id,
                chunk_index,
                chunk_count,
            } => {
                return self.execute_pay_blob_sample(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::RegisterBlobSampleOffer {
                blob_id,
                chunk_index,
                chunk_count,
                ask_fee,
                expires_at_height,
            } => {
                return self.execute_register_blob_sample_offer(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    *ask_fee,
                    *expires_at_height,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::SettleBlobSampleMatch {
                blob_id,
                chunk_index,
                chunk_count,
                provider,
            } => {
                return self.execute_settle_blob_sample_match(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    provider,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::CancelBlobSampleOffer {
                blob_id,
                chunk_index,
            } => {
                return self.execute_cancel_blob_sample_offer(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ChallengeBlobSampleServe {
                blob_id,
                chunk_index,
                chunk_count,
                provider,
            } => {
                return self.execute_challenge_blob_sample_serve(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    provider,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::RespondBlobSampleServe {
                blob_id,
                chunk_index,
                chunk_count,
                challenger,
                chunk_hash,
                chunks_root,
                siblings,
            } => {
                return self.execute_respond_blob_sample_serve(
                    state,
                    tx,
                    blob_id,
                    *chunk_index,
                    *chunk_count,
                    challenger,
                    *chunk_hash,
                    *chunks_root,
                    siblings,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::SubmitSlashAppeal { slash_id, evidence } => {
                return self.execute_submit_slash_appeal(
                    state,
                    tx,
                    *slash_id,
                    evidence,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ResolveSlashAppeal {
                appeal_id,
                approved,
            } => {
                return self.execute_resolve_slash_appeal(
                    state,
                    tx,
                    *appeal_id,
                    *approved,
                    None,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ResolveSlashAppealAttested {
                appeal_id,
                approved,
                ballot_signature,
            } => {
                return self.execute_resolve_slash_appeal(
                    state,
                    tx,
                    *appeal_id,
                    *approved,
                    Some(*ballot_signature),
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ResolveSlashAppealBlsAggregate {
                appeal_id,
                approved,
                signer_bitset,
                aggregate_signature,
                signer_bls_pubkeys,
            } => {
                return self.execute_resolve_slash_appeal_bls_aggregate(
                    state,
                    tx,
                    *appeal_id,
                    *approved,
                    signer_bitset,
                    *aggregate_signature,
                    signer_bls_pubkeys,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::GrantBlobDownload { blob_id, .. } => {
                return self.execute_blob_download_acl_tx(
                    state,
                    tx,
                    blob_id,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::RevokeBlobDownload { blob_id, .. } => {
                return self.execute_blob_download_acl_tx(
                    state,
                    tx,
                    blob_id,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ReportEquivocation { evidence } => {
                return self.execute_report_equivocation(
                    state,
                    tx,
                    evidence,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::ReportLiveness { evidence } => {
                return self.execute_report_liveness(state, tx, evidence, exec_ctx.block_height);
            }
            TransactionPayload::ReportLivenessV2 { evidence } => {
                let gas = report_liveness_v2_gas(evidence);
                *failed_gas = gas;
                return self
                    .execute_report_liveness_v2(state, tx, evidence, exec_ctx.block_height)
                    .map(|r| VmExecutionResult { gas_used: gas, ..r });
            }
            TransactionPayload::ReportEquivocationV2 { evidence } => {
                return self.execute_report_equivocation_v2(
                    state,
                    tx,
                    evidence,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::BridgeLockToBase {
                amount,
                dest_chain_id,
                dest_recipient,
            } => {
                return self.execute_bridge_lock_to_base(
                    state,
                    tx,
                    *amount,
                    *dest_chain_id,
                    *dest_recipient,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::BridgeClaimFromBase {
                amount,
                source_chain_id,
                burn_id,
                burn_nonce,
                recipient,
                evidence,
            } => {
                return self.execute_bridge_claim_from_base(
                    state,
                    tx,
                    *amount,
                    *source_chain_id,
                    *burn_id,
                    *burn_nonce,
                    *recipient,
                    evidence,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::BridgeSetAttestor { attestor } => {
                return self.execute_bridge_set_attestor(
                    state,
                    tx,
                    *attestor,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::VestingCreate {
                beneficiary,
                amount,
                first_unlock_time,
                period_secs,
                period_count,
            } => {
                let terms = boing_primitives::VestingTerms {
                    first_unlock_time: *first_unlock_time,
                    period_secs: *period_secs,
                    period_count: *period_count,
                };
                return self.execute_vesting_create(
                    state,
                    tx,
                    *beneficiary,
                    *amount,
                    terms,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::MultisigCreate { owners, threshold } => {
                return self.execute_multisig_create(
                    state,
                    tx,
                    owners,
                    *threshold,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::MultisigPropose {
                multisig,
                action,
                expires_at,
            } => {
                return self.execute_multisig_propose(
                    state,
                    tx,
                    *multisig,
                    action,
                    *expires_at,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::MultisigApprove {
                multisig,
                proposal_id,
                action_hash,
            } => {
                return self.execute_multisig_approve(
                    state,
                    tx,
                    *multisig,
                    *proposal_id,
                    action_hash,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::VestingClaim { schedule_id } => {
                return self.execute_vesting_claim(
                    state,
                    tx,
                    *schedule_id,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::GovernancePropose {
                target_key,
                target_value,
            } => {
                return self.execute_governance_propose(
                    state,
                    tx,
                    target_key,
                    target_value,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                );
            }
            TransactionPayload::GovernanceVote {
                proposal_id,
                approve,
            } => {
                return self.execute_governance_vote(
                    state,
                    tx,
                    *proposal_id,
                    *approve,
                    exec_ctx.block_height,
                );
            }
            TransactionPayload::GovernanceAdvanceCooling { proposal_id } => {
                return self.execute_governance_advance_cooling(
                    state,
                    tx,
                    *proposal_id,
                    exec_ctx.block_height,
                    exec_ctx.block_timestamp,
                    failed_gas,
                );
            }
        };
        Ok(VmExecutionResult {
            gas_used,
            return_data: Vec::new(),
            logs: Vec::new(),
        })
    }

    /// Validate + meter a media PutBlob; return_data is the 32-byte [`boing_primitives::BlobId`].
    /// Bytes are not written into account SMT — the node sidecar persists them from the block tx.
    fn execute_put_blob(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        retention: BlobRetention,
        content_type: &str,
        data: &[u8],
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let max = self.media_blob_max_bytes(height);
        let blob_id = validate_put_blob_with_cap(retention, content_type, data, max)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        let gas_used = media_blob_gas(data.len(), retention);
        Ok(VmExecutionResult {
            gas_used,
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    /// Commit to a blob id + size without inline bytes (Phase 2 data plane).
    fn execute_blob_announce(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        size: u32,
        retention: BlobRetention,
        content_type: &str,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let max = self.media_blob_max_bytes(height);
        validate_blob_announce_with_cap(blob_id, size, retention, content_type, max)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        let gas_used = media_blob_gas(size as usize, retention);
        Ok(VmExecutionResult {
            gas_used,
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    /// Phase 34: Grant/RevokeBlobDownload — meter + nonce; ACL lives in the node sidecar.
    fn execute_blob_download_acl_tx(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_renew_media_blob_pin(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        size: u32,
        extend_blocks: u64,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        validate_renew_media_blob_pin(blob_id, size, extend_blocks)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_pay_blob_sample(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        chunk_count: u32,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        validate_pay_blob_sample(blob_id, chunk_index, chunk_count)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_register_blob_sample_offer(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        chunk_count: u32,
        ask_fee: u128,
        expires_at_height: u64,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let max_chunks = media_blob_max_das_chunks_at(height, self.media_blobs_phase7_cap_from);
        validate_pay_blob_sample_with_max_chunks(blob_id, chunk_index, chunk_count, max_chunks)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        validate_register_blob_sample_offer(
            blob_id,
            chunk_index,
            chunk_count,
            ask_fee,
            expires_at_height,
        )
        .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        // Refund any expired offers' escrow before admitting a new one.
        self.refund_expired_sample_offers(state, height)?;

        let escrow = blob_sample_ask_escrow_account();
        let offer = EscrowedSampleOffer {
            blob_id: *blob_id,
            chunk_index,
            chunk_count,
            provider: tx.sender,
            ask_fee,
            expires_at_height,
            registered_at_height: height,
        };
        let prev = state
            .sample_offers_mut()
            .register(offer)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        if let Some(old) = prev {
            if old.ask_fee > 0 {
                move_native(state, escrow, old.provider, old.ask_fee)?;
            }
        }
        if ask_fee > 0 {
            move_native(state, tx.sender, escrow, ask_fee)?;
        }

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_settle_blob_sample_match(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        chunk_count: u32,
        provider: &AccountId,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let max_chunks = media_blob_max_das_chunks_at(height, self.media_blobs_phase7_cap_from);
        validate_pay_blob_sample_with_max_chunks(blob_id, chunk_index, chunk_count, max_chunks)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        self.refund_expired_sample_offers(state, height)?;

        let offer = state
            .sample_offers_mut()
            .settle(blob_id, chunk_index, provider, height)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        if offer.chunk_count != chunk_count {
            return Err(VmError::MediaBlob(
                "settle chunk_count does not match registered offer".into(),
            ));
        }
        validate_settle_blob_sample_match(&offer.to_on_chain(), &tx.sender, height, provider)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        let escrow = blob_sample_ask_escrow_account();
        if offer.ask_fee > 0 {
            // Release prepaid ask to provider (already held in escrow from Register).
            move_native(state, escrow, *provider, offer.ask_fee)?;
        }

        // Phase 12: retain settle receipt so payer may Challenge this provider.
        state
            .sample_offers_mut()
            .record_settle_receipt(SettledSampleMatch {
                blob_id: *blob_id,
                chunk_index,
                chunk_count: offer.chunk_count,
                provider: *provider,
                payer: tx.sender,
                settled_at_height: height,
            })
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_cancel_blob_sample_offer(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        self.refund_expired_sample_offers(state, height)?;
        let offer = state
            .sample_offers_mut()
            .cancel(blob_id, chunk_index, &tx.sender)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let escrow = blob_sample_ask_escrow_account();
        if offer.ask_fee > 0 {
            move_native(state, escrow, tx.sender, offer.ask_fee)?;
        }
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn refund_expired_sample_offers(
        &self,
        state: &mut StateStore,
        height: u64,
    ) -> Result<(), VmError> {
        let expired = state.sample_offers_mut().take_expired(height);
        let escrow = blob_sample_ask_escrow_account();
        for o in expired {
            if o.ask_fee > 0 {
                move_native(state, escrow, o.provider, o.ask_fee)?;
            }
        }
        Ok(())
    }

    fn execute_challenge_blob_sample_serve(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        chunk_count: u32,
        provider: &AccountId,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        let max_chunks = media_blob_max_das_chunks_at(height, self.media_blobs_phase7_cap_from);
        validate_pay_blob_sample_with_max_chunks(blob_id, chunk_index, chunk_count, max_chunks)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        // Settle any expired challenges + prune stale settle receipts before admitting a new one.
        apply_media_blob_block_housekeeping(state, height)?;

        // Phase 12: challenger must have previously settled a match with this provider.
        let has_receipt =
            state
                .sample_offers()
                .has_settle_receipt(blob_id, chunk_index, provider, &tx.sender);
        validate_challenge_requires_settle(has_receipt).map_err(|e| {
            VmError::MediaBlob(format!(
                "challenge requires prior SettleBlobSampleMatch: {e}"
            ))
        })?;

        let bond = PHASE11_SERVE_CHALLENGE_BOND;
        let penalty = PHASE11_FAILED_SERVE_PENALTY;
        let challenger_bal = state.get(&tx.sender).map(|s| s.balance).unwrap_or(0);
        if challenger_bal < bond {
            return Err(VmError::InsufficientBalance);
        }
        let provider_bal = state.get(provider).map(|s| s.balance).unwrap_or(0);
        if provider_bal < penalty {
            return Err(VmError::MediaBlob(
                "provider balance below FailedServe penalty; cannot open challenge".into(),
            ));
        }

        state
            .sample_serve_mut()
            .challenge(
                *blob_id,
                chunk_index,
                chunk_count,
                *provider,
                tx.sender,
                height,
                bond,
                penalty,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        let escrow = blob_sample_serve_challenge_bond_escrow_account();
        // Escrow challenger bond + provider penalty up front so expiry settle cannot fail.
        if bond > 0 {
            move_native(state, tx.sender, escrow, bond)?;
        }
        if penalty > 0 {
            move_native(state, *provider, escrow, penalty)?;
        }

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_respond_blob_sample_serve(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        blob_id: &BlobId,
        chunk_index: u32,
        chunk_count: u32,
        challenger: &AccountId,
        chunk_hash: [u8; 32],
        chunks_root: [u8; 32],
        siblings: &[[u8; 32]],
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.media_blobs_active(height) {
            return Err(VmError::MediaBlobsNotActive {
                from: self.media_blobs_from,
            });
        }
        apply_media_blob_block_housekeeping(state, height)?;

        let sample = MediaBlobDasSample {
            blob_id: *blob_id,
            chunk_index,
            chunk_count,
            chunk_hash,
            chunks_root: Hash(chunks_root),
            siblings: siblings.to_vec(),
        };
        let challenge = state
            .sample_serve_mut()
            .respond(
                blob_id,
                chunk_index,
                &tx.sender,
                challenger,
                height,
                &sample,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?
            .clone();

        // Valid respond: challenger bond → provider; escrowed provider penalty refunded.
        if !challenge.bond_settled {
            let escrow = blob_sample_serve_challenge_bond_escrow_account();
            if challenge.bond_amount > 0 {
                move_native(state, escrow, tx.sender, challenge.bond_amount)?;
            }
            if challenge.provider_penalty > 0 {
                move_native(state, escrow, tx.sender, challenge.provider_penalty)?;
            }
            state.sample_serve_mut().mark_bond_settled(
                blob_id,
                chunk_index,
                &tx.sender,
                challenger,
            );
        }
        // Phase 13: consume settle receipt so the challenge gate cannot be reused forever.
        let _ = state.sample_offers_mut().remove_settle_receipt(
            blob_id,
            chunk_index,
            &tx.sender,
            challenger,
        );

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: blob_id.to_vec(),
            logs: Vec::new(),
        })
    }

    /// Apply an equivocation slash inside block execution (consensus-ordered).
    ///
    /// Verifies the two conflicting votes, burns
    /// [`boing_tokenomics::EQUIVOCATION_SLASH_BPS`] of the offender's active stake, and seeds the
    /// consensus slash-appeal book. Idempotent for `(validator, round)`.
    fn execute_report_equivocation(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        evidence: &boing_primitives::EquivocationEvidence,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.equivocation_slash_active(height) {
            return Err(VmError::MediaBlob(format!(
                "ReportEquivocation not active until height {}",
                self.equivocation_slash_from
            )));
        }
        evidence
            .verify()
            .map_err(|e| VmError::MediaBlob(format!("invalid equivocation evidence: {e}")))?;
        let offender = evidence.validator();
        let round = evidence.round();
        if let Some(existing_id) = state
            .slash_appeals()
            .find_equivocation_at_round(&offender, round)
            .map(|s| s.id)
        {
            // Already applied in a prior block (or earlier tx) — succeed without re-burning.
            let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
            sender_state.nonce = sender_state
                .nonce
                .checked_add(1)
                .ok_or(VmError::NonceOverflow)?;
            return Ok(VmExecutionResult {
                gas_used: GAS_PER_TRANSFER,
                return_data: existing_id.to_le_bytes().to_vec(),
                logs: Vec::new(),
            });
        }
        let slash_id = state.slash_appeals().peek_next_slash_id();
        let burned = boing_tokenomics::slash_equivocation_stake(state, &offender, slash_id);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                slash_id,
                offender,
                burned,
                boing_state::ConsensusSlashReason::Equivocation,
                round,
                boing_tokenomics::EQUIVOCATION_APPEAL_WINDOW_BLOCKS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: slash_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Apply a consensus v2 equivocation slash inside block execution. Same burn and appeal book
    /// as [`Self::execute_report_equivocation`], keyed by `(validator, height)`. The evidence must
    /// be for this chain (when the chain id is configured) and the offender must hold stake or be
    /// known to the state; signatures make the evidence unforgeable.
    fn execute_report_equivocation_v2(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        evidence: &boing_primitives::EquivocationEvidenceV2,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.consensus_v2_active(height) || !self.equivocation_slash_active(height) {
            return Err(VmError::MediaBlob(
                "ReportEquivocationV2 not active at this height".into(),
            ));
        }
        evidence
            .verify()
            .map_err(|e| VmError::MediaBlob(format!("invalid v2 equivocation evidence: {e}")))?;
        if let Some(cid) = self.registration_chain_id {
            if evidence.chain_id() != cid {
                return Err(VmError::MediaBlob(
                    "v2 equivocation evidence is for another chain".into(),
                ));
            }
        }
        if evidence.height() >= height {
            return Err(VmError::MediaBlob(
                "v2 equivocation evidence must be for an earlier height".into(),
            ));
        }
        let offender = evidence.validator();
        let round = evidence.height();
        let bump_nonce = |state: &mut StateStore| -> Result<(), VmError> {
            let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
            sender_state.nonce = sender_state
                .nonce
                .checked_add(1)
                .ok_or(VmError::NonceOverflow)?;
            Ok(())
        };
        if let Some(existing_id) = state
            .slash_appeals()
            .find_equivocation_at_round(&offender, round)
            .map(|s| s.id)
        {
            bump_nonce(state)?;
            return Ok(VmExecutionResult {
                gas_used: GAS_PER_TRANSFER,
                return_data: existing_id.to_le_bytes().to_vec(),
                logs: Vec::new(),
            });
        }
        let slash_id = state.slash_appeals().peek_next_slash_id();
        let burned = boing_tokenomics::slash_equivocation_stake(state, &offender, slash_id);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                slash_id,
                offender,
                burned,
                boing_state::ConsensusSlashReason::Equivocation,
                round,
                boing_tokenomics::EQUIVOCATION_APPEAL_WINDOW_BLOCKS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        bump_nonce(state)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: slash_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Apply a liveness slash inside block execution (consensus-ordered).
    ///
    /// Verifies quorum miss attestations, burns
    /// [`boing_tokenomics::LIVENESS_SLASH_BPS`] of the offender's slashable stake, and seeds the
    /// consensus slash-appeal book. Idempotent for `(validator, height)`.
    fn execute_report_liveness(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        evidence: &boing_primitives::LivenessEvidence,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        // Once v2 liveness reports run, the v1 report is closed so every liveness slash record
        // from then on is a v2 one (the validator-set jail counts only those).
        if self.liveness_v2_schedule.is_some() && self.consensus_v2_active(height) {
            return Err(VmError::MediaBlob(
                "ReportLiveness (v1) is replaced by ReportLivenessV2 under consensus v2".into(),
            ));
        }
        if !self.liveness_slash_active(height) {
            return Err(VmError::MediaBlob(format!(
                "ReportLiveness not active until height {}",
                self.liveness_slash_from
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "never".into())
            )));
        }
        evidence
            .verify()
            .map_err(|e| VmError::MediaBlob(format!("invalid liveness evidence: {e}")))?;
        // Security review 2026-11 (M1): the evidence's `validator_count` and attesters are chosen
        // by the reporter. Bind both to the validator set pinned for this block, so a quorum of
        // real validators is required, and only a validator can be reported.
        let validators = state.slash_appeal_resolvers().ok_or_else(|| {
            VmError::MediaBlob("ReportLiveness needs the block's validator set".into())
        })?;
        if evidence.validator_count as usize != validators.len() {
            return Err(VmError::MediaBlob(format!(
                "liveness evidence validator_count {} != validator set size {}",
                evidence.validator_count,
                validators.len()
            )));
        }
        if !validators.contains(&evidence.validator()) {
            return Err(VmError::MediaBlob(
                "liveness offender is not a validator".into(),
            ));
        }
        if let Some(a) = evidence
            .attestations
            .iter()
            .find(|a| !validators.contains(&a.attester))
        {
            return Err(VmError::MediaBlob(format!(
                "liveness attester {:?} is not a validator",
                a.attester
            )));
        }
        if evidence.round() >= height {
            return Err(VmError::MediaBlob(
                "liveness evidence must be for an earlier height".into(),
            ));
        }
        let offender = evidence.validator();
        let round = evidence.round();
        if let Some(existing_id) = state
            .slash_appeals()
            .find_liveness_at_height(&offender, round)
            .map(|s| s.id)
        {
            let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
            sender_state.nonce = sender_state
                .nonce
                .checked_add(1)
                .ok_or(VmError::NonceOverflow)?;
            return Ok(VmExecutionResult {
                gas_used: GAS_PER_TRANSFER,
                return_data: existing_id.to_le_bytes().to_vec(),
                logs: Vec::new(),
            });
        }
        let slash_id = state.slash_appeals().peek_next_slash_id();
        let burned = boing_tokenomics::slash_liveness_stake(state, &offender, slash_id);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                slash_id,
                offender,
                burned,
                boing_state::ConsensusSlashReason::Liveness,
                round,
                boing_tokenomics::LIVENESS_APPEAL_WINDOW_BLOCKS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: slash_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Apply a consensus v2 liveness report: [`boing_primitives::LIVENESS_V2_REQUIRED_TIMEOUTS`]
    /// timeout certificates for views whose leader is the offender. Every certificate must be for
    /// this chain, below this block, in this block's stake-set epoch and within
    /// [`boing_primitives::LIVENESS_V2_WINDOW_BLOCKS`]; its quorum is verified against the block's
    /// validator set and its leader re-derived from that set. Certificates at or below the
    /// offender's previous liveness slash height can't be reused. Burns
    /// [`boing_tokenomics::LIVENESS_V2_SLASH_BPS`] (1%); the stake set then skips the validator
    /// for [`boing_tokenomics::LIVENESS_V2_JAIL_BLOCKS`].
    fn execute_report_liveness_v2(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        evidence: &boing_primitives::LivenessEvidenceV2,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        let fail = |m: String| Err(VmError::MediaBlob(m));
        if !self.liveness_slash_active(height) || !self.consensus_v2_active(height) {
            return fail("ReportLivenessV2 not active at this height".into());
        }
        let Some(schedule) = self.liveness_v2_schedule else {
            return fail("ReportLivenessV2 needs a stake validator set without anchors".into());
        };
        evidence
            .check_shape()
            .map_err(|e| VmError::MediaBlob(format!("invalid v2 liveness evidence: {e}")))?;
        if let Some(cid) = self.registration_chain_id {
            if evidence.chain_id() != cid {
                return fail("v2 liveness evidence is for another chain".into());
            }
        }
        if evidence.max_height() >= height
            || height - evidence.min_height() > boing_primitives::LIVENESS_V2_WINDOW_BLOCKS
        {
            return fail(format!(
                "v2 liveness evidence must be below this block and within {} blocks of it",
                boing_primitives::LIVENESS_V2_WINDOW_BLOCKS
            ));
        }
        // The set only changes after an epoch-boundary block, so blocks (e+1)·len+1 ..= (e+2)·len
        // share one set: every certificate must come from the same epoch as this block.
        if schedule.epoch_len > 0 {
            let epoch = |h: u64| h.saturating_sub(1) / schedule.epoch_len;
            if evidence
                .certs
                .iter()
                .any(|c| epoch(c.height) != epoch(height))
            {
                return fail("v2 liveness evidence crosses a validator-set epoch".into());
            }
        }
        let validators = state
            .slash_appeal_resolvers()
            .ok_or_else(|| {
                VmError::MediaBlob("ReportLivenessV2 needs the block's validator set".into())
            })?
            .to_vec();
        let offender = evidence.offender;
        if !validators.contains(&offender) {
            return fail("v2 liveness offender is not a validator".into());
        }
        let quorum = boing_primitives::LivenessEvidence::quorum_size(validators.len() as u32);
        for c in &evidence.certs {
            let leader = boing_primitives::v2_leader_without_anchors(
                &validators,
                schedule.leader_rule,
                c.height,
                c.view,
            );
            if leader != Some(offender) {
                return fail(format!(
                    "offender did not lead view {} at height {}",
                    c.view, c.height
                ));
            }
            c.verify(quorum, |v| validators.contains(v))
                .map_err(|e| VmError::MediaBlob(format!("invalid timeout certificate: {e}")))?;
        }
        if let Some(prev) = state.slash_appeals().latest_liveness_height(&offender) {
            if evidence.min_height() <= prev {
                return fail(format!(
                    "timeout certificates at or below height {prev} were already reported"
                ));
            }
        }
        // Recorded at the report's block, so the jail runs a full LIVENESS_V2_JAIL_BLOCKS from
        // here and later reports need certificates newer than this block.
        let round = height;
        let slash_id = state.slash_appeals().peek_next_slash_id();
        let burned = boing_tokenomics::slash_liveness_stake_bps(
            state,
            &offender,
            slash_id,
            boing_tokenomics::LIVENESS_V2_SLASH_BPS,
        );
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                slash_id,
                offender,
                burned,
                boing_state::ConsensusSlashReason::Liveness,
                round,
                boing_tokenomics::LIVENESS_APPEAL_WINDOW_BLOCKS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        Self::bump_sender_nonce(state, tx)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: slash_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Lock native BOING for Base mint (inventory-free escrow). Fee → protocol treasury.
    fn execute_bridge_lock_to_base(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        amount: u128,
        dest_chain_id: u64,
        dest_recipient: [u8; 20],
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.bridge_active(height) {
            return Err(VmError::MediaBlob(format!(
                "BridgeLockToBase not active until height {}",
                self.bridge_from
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "never".into())
            )));
        }
        if amount == 0 {
            return Err(VmError::MediaBlob("bridge lock amount must be > 0".into()));
        }
        let boing_chain_id = self.require_bridge_chain_id()?;
        if dest_chain_id != boing_primitives::bridge_paired_base_chain_id(boing_chain_id) {
            return Err(VmError::MediaBlob(format!(
                "unsupported bridge destination chain {dest_chain_id} (Boing chain {boing_chain_id} pairs with {})",
                boing_primitives::bridge_paired_base_chain_id(boing_chain_id)
            )));
        }
        if dest_recipient == [0u8; 20] {
            return Err(VmError::MediaBlob("bridge dest recipient is zero".into()));
        }

        let escrow = boing_primitives::bridge_escrow_account();
        let nonce_key = boing_primitives::bridge_lock_nonce_key(&tx.sender);
        let prev = boing_primitives::u64_from_storage_word(
            &state.get_contract_storage(&escrow, &nonce_key),
        );
        let lock_nonce = prev.saturating_add(1);
        let (net, fee) = boing_primitives::bridge_fee_split(amount);

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        if sender_state.nonce != tx.nonce {
            return Err(VmError::InvalidNonce {
                expected: sender_state.nonce,
                got: tx.nonce,
            });
        }
        sender_state.balance = sender_state
            .balance
            .checked_sub(amount)
            .ok_or(VmError::InsufficientBalance)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        boing_tokenomics::credit_account(state, boing_tokenomics::PROTOCOL_TREASURY, fee);
        boing_tokenomics::credit_account(state, escrow, net);
        state.merge_contract_storage(
            escrow,
            nonce_key,
            boing_primitives::u64_to_storage_word(lock_nonce),
        );

        let mut ret = Vec::with_capacity(28);
        ret.extend_from_slice(&lock_nonce.to_le_bytes());
        ret.extend_from_slice(&dest_chain_id.to_le_bytes());
        ret.extend_from_slice(&dest_recipient);
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: ret,
            logs: Vec::new(),
        })
    }

    fn require_vesting_active(&self, height: u64, what: &str) -> Result<(), VmError> {
        if self.vesting_active(height) {
            return Ok(());
        }
        Err(VmError::Vesting(format!(
            "{what} not active until height {}",
            self.vesting_from
                .map(|h| h.to_string())
                .unwrap_or_else(|| "never".into())
        )))
    }

    /// Lock the sender's BOING into a new vesting schedule held by the keyless vesting escrow.
    #[allow(clippy::too_many_arguments)]
    fn execute_vesting_create(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        beneficiary: AccountId,
        amount: u128,
        terms: boing_primitives::VestingTerms,
        height: u64,
        now: u64,
    ) -> Result<VmExecutionResult, VmError> {
        use boing_primitives::{
            u128_to_storage_word, u64_from_storage_word, u64_to_storage_word, vesting_field_key,
            VestingField,
        };
        self.require_vesting_active(height, "VestingCreate")?;
        boing_primitives::validate_vesting_terms(
            &beneficiary,
            amount,
            &terms,
            &vesting_reserved_accounts(),
        )
        .map_err(|e| VmError::Vesting(e.to_string()))?;
        if terms.first_unlock_time
            > now.saturating_add(boing_primitives::VESTING_MAX_START_DELAY_SECS)
        {
            return Err(VmError::Vesting(format!(
                "first_unlock_time {} is more than {} s after the block time {now}",
                terms.first_unlock_time,
                boing_primitives::VESTING_MAX_START_DELAY_SECS
            )));
        }

        let escrow = boing_primitives::vesting_escrow_account();
        let last_key = boing_primitives::vesting_last_id_key();
        let id = u64_from_storage_word(&state.get_contract_storage(&escrow, &last_key))
            .checked_add(1)
            .ok_or_else(|| VmError::Vesting("schedule id overflow".into()))?;

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.balance = sender_state
            .balance
            .checked_sub(amount)
            .ok_or(VmError::InsufficientBalance)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        boing_tokenomics::credit_account(state, escrow, amount);
        state.merge_contract_storage(escrow, last_key, u64_to_storage_word(id));
        state.merge_contract_storage(
            escrow,
            vesting_field_key(id, VestingField::Beneficiary),
            beneficiary.0,
        );
        state.merge_contract_storage(
            escrow,
            vesting_field_key(id, VestingField::Creator),
            tx.sender.0,
        );
        state.merge_contract_storage(
            escrow,
            vesting_field_key(id, VestingField::Amount),
            u128_to_storage_word(amount),
        );
        state.merge_contract_storage(
            escrow,
            vesting_field_key(id, VestingField::Terms),
            terms.to_storage_word(),
        );
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Release the unlocked, unclaimed part of a schedule to its beneficiary (the sender).
    fn execute_vesting_claim(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        schedule_id: u64,
        height: u64,
        now: u64,
    ) -> Result<VmExecutionResult, VmError> {
        use boing_primitives::{u128_to_storage_word, vesting_field_key, VestingField};
        self.require_vesting_active(height, "VestingClaim")?;
        let escrow = boing_primitives::vesting_escrow_account();
        let Some(s) = read_vesting_schedule(state, schedule_id) else {
            return Err(VmError::Vesting(format!(
                "no vesting schedule {schedule_id}"
            )));
        };
        if s.beneficiary != tx.sender {
            return Err(VmError::Vesting(
                "only the schedule's beneficiary may claim".into(),
            ));
        }
        let unlocked = s.terms.unlocked_amount(s.amount, now);
        let claimable = unlocked.saturating_sub(s.claimed);
        if claimable == 0 {
            return Err(VmError::Vesting(match s.terms.next_unlock_time(now) {
                Some(t) => format!("nothing to claim yet; next unlock at {t}"),
                None => "schedule is fully claimed".into(),
            }));
        }
        let escrow_state = state.get_mut(&escrow).ok_or(VmError::AccountNotFound)?;
        escrow_state.balance = escrow_state
            .balance
            .checked_sub(claimable)
            .ok_or(VmError::InsufficientBalance)?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.balance = sender_state.balance.saturating_add(claimable);
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        state.merge_contract_storage(
            escrow,
            vesting_field_key(schedule_id, VestingField::Claimed),
            u128_to_storage_word(s.claimed + claimable),
        );
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: claimable.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    fn require_multisig_active(&self, height: u64, what: &str) -> Result<(), VmError> {
        if self.multisig_active(height) {
            return Ok(());
        }
        Err(VmError::Multisig(format!(
            "{what} not active until height {}",
            self.multisig_from
                .map(|h| h.to_string())
                .unwrap_or_else(|| "never".into())
        )))
    }

    /// Create a multisig account at `multisig_account(sender, tx.nonce)`.
    fn execute_multisig_create(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        owners: &[AccountId],
        threshold: u8,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        use boing_primitives::{multisig_config_key, multisig_owner_key, MultisigConfig};
        self.require_multisig_active(height, "MultisigCreate")?;
        boing_primitives::validate_multisig_owners(
            owners,
            threshold,
            &multisig_reserved_accounts(),
        )
        .map_err(|e| VmError::Multisig(e.to_string()))?;
        let ms = boing_primitives::multisig_account(&tx.sender, tx.nonce);
        if (self.execution_safety_active(height) && state.get_contract_code(&ms).is_some())
            || read_multisig_config(state, &ms).is_some()
        {
            return Err(VmError::Multisig("multisig account already exists".into()));
        }
        Self::bump_sender_nonce(state, tx)?;
        // Funds sent to the address before creation are kept (credit_account creates the account).
        boing_tokenomics::credit_account(state, ms, 0);
        let cfg = MultisigConfig {
            threshold,
            owner_count: owners.len() as u8,
            epoch: 1,
        };
        state.merge_contract_storage(ms, multisig_config_key(), cfg.to_storage_word());
        for (i, o) in owners.iter().enumerate() {
            state.merge_contract_storage(ms, multisig_owner_key(i as u8), o.0);
        }
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: ms.0.to_vec(),
            logs: Vec::new(),
        })
    }

    /// An owner proposes an action; it counts as their approval.
    #[allow(clippy::too_many_arguments)]
    fn execute_multisig_propose(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        multisig: AccountId,
        action: &boing_primitives::MultisigAction,
        expires_at: u64,
        height: u64,
        now: u64,
    ) -> Result<VmExecutionResult, VmError> {
        use boing_primitives::{
            bytes_to_storage_words, multisig_last_proposal_key, multisig_proposal_action_key,
            multisig_proposal_meta_key, u64_from_storage_word, u64_to_storage_word, ProposalMeta,
            MULTISIG_MAX_ACTION_BYTES, MULTISIG_MAX_PROPOSAL_LIFETIME_SECS,
        };
        self.require_multisig_active(height, "MultisigPropose")?;
        let m = read_multisig_at(state, &multisig, self.execution_safety_active(height))
            .ok_or_else(|| VmError::Multisig("not a multisig account".into()))?;
        let owner_index = m
            .owner_index(&tx.sender)
            .ok_or_else(|| VmError::Multisig("only an owner may propose".into()))?;
        if expires_at <= now || expires_at > now.saturating_add(MULTISIG_MAX_PROPOSAL_LIFETIME_SECS)
        {
            return Err(VmError::Multisig(format!(
                "expires_at must be after the block time {now} and at most {MULTISIG_MAX_PROPOSAL_LIFETIME_SECS} s later"
            )));
        }
        validate_multisig_action(action)?;
        let bytes = boing_primitives::encode_multisig_action(action);
        if bytes.len() > MULTISIG_MAX_ACTION_BYTES {
            return Err(VmError::Multisig("action too large".into()));
        }
        let id = u64_from_storage_word(
            &state.get_contract_storage(&multisig, &multisig_last_proposal_key()),
        )
        .checked_add(1)
        .ok_or_else(|| VmError::Multisig("proposal id overflow".into()))?;
        let meta = ProposalMeta {
            epoch: m.config.epoch,
            expires_at,
            approvals: 1u16 << owner_index,
            executed: false,
        };
        let run_now = meta.approval_count() >= u32::from(m.config.threshold);
        if run_now {
            // Check before any write, so a failing action leaves nothing behind.
            check_multisig_action(state, &multisig, action)?;
        }
        Self::bump_sender_nonce(state, tx)?;
        state.merge_contract_storage(
            multisig,
            multisig_last_proposal_key(),
            u64_to_storage_word(id),
        );
        for (i, w) in bytes_to_storage_words(&bytes).into_iter().enumerate() {
            state.merge_contract_storage(multisig, multisig_proposal_action_key(id, i as u32), w);
        }
        let meta = ProposalMeta {
            executed: run_now,
            ..meta
        };
        state.merge_contract_storage(
            multisig,
            multisig_proposal_meta_key(id),
            meta.to_storage_word(),
        );
        if run_now {
            apply_multisig_action(state, &multisig, &m, action)?;
        }
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// An owner approves an open proposal; the action runs once approvals reach the threshold.
    fn execute_multisig_approve(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        multisig: AccountId,
        proposal_id: u64,
        action_hash: &[u8; 32],
        height: u64,
        now: u64,
    ) -> Result<VmExecutionResult, VmError> {
        use boing_primitives::{multisig_proposal_meta_key, ProposalMeta};
        self.require_multisig_active(height, "MultisigApprove")?;
        let m = read_multisig_at(state, &multisig, self.execution_safety_active(height))
            .ok_or_else(|| VmError::Multisig("not a multisig account".into()))?;
        let owner_index = m
            .owner_index(&tx.sender)
            .ok_or_else(|| VmError::Multisig("only an owner may approve".into()))?;
        let p = read_multisig_proposal(state, &multisig, proposal_id)
            .ok_or_else(|| VmError::Multisig(format!("no proposal {proposal_id}")))?;
        // Independent audit 2026-12-13 (W-M1): the approval commits to the action the owner was
        // shown, so a wallet fed a fake proposal by its RPC signs an approval that fails here.
        if boing_primitives::multisig_action_hash(&p.action) != *action_hash {
            return Err(VmError::Multisig(
                "action hash does not match the proposal's action".into(),
            ));
        }
        if p.meta.executed {
            return Err(VmError::Multisig("proposal already executed".into()));
        }
        if p.meta.epoch != m.config.epoch {
            return Err(VmError::Multisig(
                "proposal was made under owners that have since changed".into(),
            ));
        }
        if now >= p.meta.expires_at {
            return Err(VmError::Multisig("proposal expired".into()));
        }
        let bit = 1u16 << owner_index;
        if p.meta.approvals & bit != 0 {
            return Err(VmError::Multisig("already approved by this owner".into()));
        }
        let mut meta = ProposalMeta {
            approvals: p.meta.approvals | bit,
            ..p.meta
        };
        let run_now = meta.approval_count() >= u32::from(m.config.threshold);
        if run_now {
            check_multisig_action(state, &multisig, &p.action)?;
            meta.executed = true;
        }
        Self::bump_sender_nonce(state, tx)?;
        state.merge_contract_storage(
            multisig,
            multisig_proposal_meta_key(proposal_id),
            meta.to_storage_word(),
        );
        if run_now {
            apply_multisig_action(state, &multisig, &m, &p.action)?;
        }
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: vec![u8::from(run_now)],
            logs: Vec::new(),
        })
    }

    /// Register the sender's bridge attestor key (see [`bridge_attestor_of`]).
    fn execute_bridge_set_attestor(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        attestor: AccountId,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.bridge_active(height) {
            return Err(VmError::MediaBlob(format!(
                "BridgeSetAttestor not active until height {}",
                self.bridge_from
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "never".into())
            )));
        }
        boing_primitives::check_bridge_attestor_key(&attestor).map_err(VmError::MediaBlob)?;
        Self::bump_sender_nonce(state, tx)?;
        let escrow = boing_primitives::bridge_escrow_account();
        // Own id = back to the default, stored as "none".
        let word = if attestor == tx.sender {
            [0u8; 32]
        } else {
            attestor.0
        };
        state.merge_contract_storage(
            escrow,
            boing_primitives::bridge_attestor_key(&tx.sender),
            word,
        );
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: Vec::new(),
            logs: Vec::new(),
        })
    }

    fn require_bridge_chain_id(&self) -> Result<u64, VmError> {
        self.bridge_chain_id.ok_or_else(|| {
            VmError::MediaBlob("bridge chain id not configured (set BOING_CHAIN_ID)".into())
        })
    }

    /// Unlock escrowed BOING after Base burn + stake-weighted attestations.
    #[allow(clippy::too_many_arguments)]
    fn execute_bridge_claim_from_base(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        amount: u128,
        source_chain_id: u64,
        burn_id: [u8; 32],
        burn_nonce: u64,
        recipient: AccountId,
        evidence: &boing_primitives::BridgeAttestationEvidence,
        height: u64,
        now: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if !self.bridge_active(height) {
            return Err(VmError::MediaBlob(format!(
                "BridgeClaimFromBase not active until height {}",
                self.bridge_from
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "never".into())
            )));
        }
        if amount == 0 {
            return Err(VmError::MediaBlob("bridge claim amount must be > 0".into()));
        }
        let boing_chain_id = self.require_bridge_chain_id()?;
        if source_chain_id != boing_primitives::bridge_paired_base_chain_id(boing_chain_id) {
            return Err(VmError::MediaBlob(format!(
                "unsupported bridge source chain {source_chain_id} (Boing chain {boing_chain_id} pairs with {})",
                boing_primitives::bridge_paired_base_chain_id(boing_chain_id)
            )));
        }

        let expected = boing_primitives::bridge_burn_signable_hash(
            boing_chain_id,
            source_chain_id,
            &burn_id,
            burn_nonce,
            &recipient,
            amount,
        );
        if evidence.digest != expected {
            return Err(VmError::MediaBlob(
                "bridge claim evidence digest mismatch".into(),
            ));
        }

        // Security review 2026-12 (bridge readiness): the electorate is the consensus validator
        // set pinned for this block, one vote each, with the same ⌈2n/3⌉ quorum that commits
        // blocks. It used to be "≥ 2/3 of all bonded stake, any account": `Bond` is open to anyone,
        // so a non-validator who bonded 2/3 of the stake (300 BOING on testnet at review time)
        // could sign claims alone and drain the escrow, while a zero-bond anchor validator could
        // never reach quorum. Mirrors the ReportLiveness binding (M1) above.
        let validators = state.slash_appeal_resolvers().ok_or_else(|| {
            VmError::MediaBlob("BridgeClaimFromBase needs the block's validator set".into())
        })?;
        // Independent audit 2026-12-13: in anchor mode only the active anchors count, exactly as
        // they alone count toward block commits (`ConsensusEngine::v2_membership().counting`).
        // Open-validator seats are permissionless (a bond each, up to `max_open_validators`), so
        // counting them would let anyone who bought ⌈2n/3⌉ seats sign claims without the anchors
        // and drain the escrow, which the commit rule never allows for blocks.
        let counting = bridge_counting_validators(state, validators, height);
        // Bridge hardening 2026-12 (audit M3): each counting validator signs with the attestor key
        // it registered (`BridgeSetAttestor`), or with its own key if it registered none, so the
        // relayer doesn't need the consensus key. One vote per validator still: if two validators
        // share a key it counts once while both count toward the total (stricter, never looser).
        let electorate: Vec<(AccountId, u128)> = counting
            .iter()
            .map(|v| (bridge_attestor_of(state, v), 1u128))
            .collect();
        evidence
            .verify_stake_quorum(&electorate)
            .map_err(|e| VmError::MediaBlob(format!("bridge claim quorum failed: {e}")))?;

        let escrow = boing_primitives::bridge_escrow_account();
        let claim_id = boing_primitives::claim_id_from_burn(source_chain_id, &burn_id, burn_nonce);
        let used_key = boing_primitives::bridge_claim_consumed_key(&claim_id);
        let used_word = state.get_contract_storage(&escrow, &used_key);
        if used_word != [0u8; 32] {
            return Err(VmError::MediaBlob("bridge claim already consumed".into()));
        }

        // Bridge hardening 2026-12 (audit M1): per-claim and per-UTC-day limits, mirroring the
        // vault's mint caps, so one leaked attestor key can't empty the escrow in one go.
        let caps = boing_primitives::bridge_claim_caps(boing_chain_id);
        if amount > caps.per_claim {
            return Err(VmError::MediaBlob(format!(
                "bridge claim {amount} is over the per-claim limit {}",
                caps.per_claim
            )));
        }
        let window_key = boing_primitives::bridge_claim_window_total_key(
            boing_primitives::bridge_claim_window(now),
        );
        let claimed_today = boing_primitives::u128_from_storage_word(
            &state.get_contract_storage(&escrow, &window_key),
        );
        let claimed_after = claimed_today.saturating_add(amount);
        if claimed_after > caps.per_day {
            return Err(VmError::MediaBlob(format!(
                "bridge claim {amount} would exceed today's limit {} ({claimed_today} already claimed)",
                caps.per_day
            )));
        }

        // Amount on claim is the net unlock (Base already took fee on burn).
        let escrow_state = state.get_mut(&escrow).ok_or(VmError::AccountNotFound)?;
        escrow_state.balance = escrow_state
            .balance
            .checked_sub(amount)
            .ok_or(VmError::InsufficientBalance)?;

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        if sender_state.nonce != tx.nonce {
            return Err(VmError::InvalidNonce {
                expected: sender_state.nonce,
                got: tx.nonce,
            });
        }
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        boing_tokenomics::credit_account(state, recipient, amount);
        let mut consumed = [0u8; 32];
        consumed[0] = 1;
        state.merge_contract_storage(escrow, used_key, consumed);
        state.merge_contract_storage(
            escrow,
            window_key,
            boing_primitives::u128_to_storage_word(claimed_after),
        );

        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: claim_id.to_vec(),
            logs: Vec::new(),
        })
    }

    fn require_governance_consensus_active(&self, height: u64) -> Result<(), VmError> {
        if self.governance_consensus_active(height) {
            return Ok(());
        }
        Err(VmError::MediaBlob(
            boing_governance::consensus_tx::not_yet_admitted_message(
                self.governance_consensus_from,
                height,
            ),
        ))
    }

    fn bump_sender_nonce(state: &mut StateStore, tx: &Transaction) -> Result<(), VmError> {
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(())
    }

    fn execute_governance_propose(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        target_key: &str,
        target_value: &[u8],
        height: u64,
        block_timestamp: u64,
    ) -> Result<VmExecutionResult, VmError> {
        self.require_governance_consensus_active(height)?;
        let planned = boing_governance::consensus_tx::PlannedGovernancePropose {
            target_key: target_key.to_string(),
            target_value: target_value.to_vec(),
        };
        boing_governance::consensus_tx::validate_planned_propose(&planned)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(block_timestamp);
        let engine = state.governance_mut().engine_mut();
        engine.set_strict_quorum(true);
        let id = engine
            .propose_at(planned.target_key, planned.target_value, now)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        Self::bump_sender_nonce(state, tx)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_governance_vote(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        proposal_id: u64,
        approve: bool,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        self.require_governance_consensus_active(height)?;
        let weight = state.get(&tx.sender).map(|a| a.stake).unwrap_or(0);
        let engine = state.governance_mut().engine_mut();
        engine.set_strict_quorum(true);
        engine
            .cast_vote(proposal_id, tx.sender.0, approve, weight)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        Self::bump_sender_nonce(state, tx)?;
        Ok(VmExecutionResult {
            gas_used: GAS_PER_TRANSFER,
            return_data: Vec::new(),
            logs: Vec::new(),
        })
    }

    fn execute_governance_advance_cooling(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        proposal_id: u64,
        height: u64,
        block_timestamp: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        self.require_governance_consensus_active(height)?;
        let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(block_timestamp);
        // Ballots count with the voter's bonded stake now (not at vote time), and cast stake must
        // be at least a third of all bonded stake, so one small staker can't pass a proposal alone.
        // Everyone gets the minimum voting period before votes close (cheap check first).
        if !state
            .governance()
            .engine()
            .voting_period_elapsed(
                proposal_id,
                now,
                boing_governance::CONSENSUS_MIN_VOTING_PERIOD,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?
        {
            return Err(VmError::MediaBlob(
                boing_governance::GovernanceError::VotingPeriodOpen.to_string(),
            ));
        }
        let aggregates = state.compute_native_aggregates();
        let total_stake = aggregates.total_stake;
        // From here the tx has walked every account: it pays for that, pass or fail.
        let gas = GAS_PER_TRANSFER.saturating_add(
            aggregates
                .account_count
                .saturating_mul(GAS_PER_GOVERNANCE_ACCOUNT_SCANNED),
        );
        *failed_gas = gas;
        let stake_by_voter: std::collections::HashMap<String, u128> = state
            .governance()
            .engine()
            .proposal_voters(proposal_id)
            .into_iter()
            .map(|k| {
                let stake = boing_governance::voter_from_key_hex(&k)
                    .and_then(|id| state.get(&AccountId(id)).map(|a| a.stake))
                    .unwrap_or(0);
                (k, stake)
            })
            .collect();
        let engine = state.governance_mut().engine_mut();
        engine.set_strict_quorum(true);
        engine
            .advance_to_cooling_with_turnout(
                proposal_id,
                now,
                |k| stake_by_voter.get(k).copied().unwrap_or(0),
                total_stake,
                boing_governance::CONSENSUS_MIN_TURNOUT_BPS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        Self::bump_sender_nonce(state, tx)?;
        Ok(VmExecutionResult {
            gas_used: gas,
            return_data: Vec::new(),
            logs: Vec::new(),
        })
    }

    fn execute_submit_slash_appeal(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        slash_id: u64,
        evidence: &[u8],
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        // Phase 15: always-on — equivocation/liveness appeals must work when media is inactive.
        // Phase 20: snapshot electorate W (+ pin-set commitment) at Submit for frozen ⌈2W/3⌉.
        let pinned: Option<Vec<AccountId>> = state.slash_appeal_resolvers().map(|s| s.to_vec());
        let (electorate_w_snapshot, pin_set_commitment) = match pinned.as_deref() {
            Some(set) if !set.is_empty() => {
                let stakes: Vec<u128> = set
                    .iter()
                    .map(|id| state.get(id).map(|a| a.stake).unwrap_or(0))
                    .collect();
                (
                    phase20_snapshot_electorate_w(&stakes),
                    phase20_pin_set_commitment(set),
                )
            }
            _ => (
                phase20_snapshot_electorate_w(&[]),
                phase20_pin_set_commitment(&[]),
            ),
        };
        state
            .slash_appeals_mut()
            .submit_appeal(
                slash_id,
                evidence.to_vec(),
                height,
                PHASE14_MAX_APPEAL_EVIDENCE_BYTES,
                electorate_w_snapshot,
                pin_set_commitment,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: slash_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_resolve_slash_appeal(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        appeal_id: u64,
        approved: bool,
        ballot_signature: Option<boing_primitives::SlashAppealBallotSignature>,
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        // Phase 15/16/18: always-on — not gated on media-blobs activation.
        // Phase 21: tip vs resolve_deadline — expire Pending and reject after window.
        if !sender_may_resolve_slash_appeal(state, &tx.sender) {
            return Err(VmError::MediaBlob(
                "ResolveSlashAppeal requires a consensus validator".into(),
            ));
        }
        state
            .slash_appeals_mut()
            .gate_resolve_window(appeal_id, height)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        // Phase 18/22 attested path: look up pending appeal slash_id + pin_set_commitment
        // and dual-verify ballot (V2 preferred, then V1) against tx.sender + chain_id.
        // Phase 19/31: when |pinned| > 1 and flip unset, unattested 31 is rejected
        // (committee nets must use 32). Phase 32: when flip active and |pinned| > 1,
        // reject both 31 and 32 — use ResolveSlashAppealBlsAggregate (33).
        // Historical unattested votes already recorded keep their weight mid-tally —
        // this gate is admission-only. Phase 22: new casts should sign V2 (pin-bound).
        let pinned_len = state.slash_appeal_resolvers().map(|s| s.len()).unwrap_or(0);
        if phase32_committee_requires_bls_aggregate(
            pinned_len,
            height,
            self.bls_committee_flip_from,
        ) {
            return Err(VmError::MediaBlob(
                "ResolveSlashAppeal / ResolveSlashAppealAttested (31/32) rejected when BLS committee flip active and |slash_appeal_resolvers| > 1; use ResolveSlashAppealBlsAggregate (33)"
                    .into(),
            ));
        }
        let ballot_to_store = if let Some(sig) = ballot_signature {
            let (slash_id, pin_set_commitment) = state
                .slash_appeals()
                .get_appeal(appeal_id)
                .filter(|a| a.status == boing_state::ConsensusAppealStatus::Pending)
                .map(|a| (a.slash_id, a.pin_set_commitment))
                .ok_or_else(|| {
                    VmError::MediaBlob(
                        "appeal not found or not pending for attested resolve".into(),
                    )
                })?;
            let chain_id = self
                .registration_chain_id
                .or_else(default_signing_chain_id)
                .unwrap_or(0);
            verify_slash_appeal_resolve_ballot_dual(
                chain_id,
                appeal_id,
                slash_id,
                approved,
                &tx.sender,
                &pin_set_commitment,
                &sig,
            )
            .map_err(|e| VmError::MediaBlob(format!("invalid resolve ballot: {e}")))?;
            Some(sig)
        } else {
            if phase32_committee_requires_attested(pinned_len, height, self.bls_committee_flip_from)
            {
                return Err(VmError::MediaBlob(
                    "ResolveSlashAppeal (31) rejected when |slash_appeal_resolvers| > 1; use ResolveSlashAppealAttested (32)"
                        .into(),
                ));
            }
            None
        };
        // Phase 17/20: voter weight = sender stake at cast. Electorate W is the
        // Submit-height snapshot when present; pre-V4 legacy rows (sentinel 0 + zero
        // pin commit) recompute live W each cast so mid-upgrade tallies do not strand.
        // Unpinned / empty pin → effective W=1 (solo-dev one-shot). W=0 never finalizes.
        let pinned: Option<Vec<AccountId>> = state.slash_appeal_resolvers().map(|s| s.to_vec());
        let appeal_snap = state
            .slash_appeals()
            .get_appeal(appeal_id)
            .map(|a| (a.electorate_w_snapshot, a.pin_set_commitment))
            .ok_or_else(|| VmError::MediaBlob("appeal not found".into()))?;
        let (electorate_w_snapshot, pin_set_commitment) = appeal_snap;
        let current_pin_commit = match pinned.as_deref() {
            Some(set) if !set.is_empty() => phase20_pin_set_commitment(set),
            _ => phase20_pin_set_commitment(&[]),
        };
        let (voter_weight, electorate_w) =
            if phase20_is_legacy_electorate_snapshot(electorate_w_snapshot, &pin_set_commitment) {
                // Legacy pre-V4 Pending: live recompute (Phase 17 behavior).
                match pinned.as_deref() {
                    Some(set) if !set.is_empty() => {
                        let mut w = 0u128;
                        for id in set {
                            w = w.saturating_add(state.get(id).map(|a| a.stake).unwrap_or(0));
                        }
                        let voter_w = state.get(&tx.sender).map(|a| a.stake).unwrap_or(0);
                        (voter_w, w)
                    }
                    _ => (1u128, 1u128),
                }
            } else {
                if current_pin_commit != pin_set_commitment {
                    return Err(VmError::MediaBlob(
                        "slash appeal pin set changed since submit".into(),
                    ));
                }
                let voter_w = match pinned.as_deref() {
                    Some(set) if !set.is_empty() => {
                        state.get(&tx.sender).map(|a| a.stake).unwrap_or(0)
                    }
                    _ => 1u128,
                };
                (voter_w, electorate_w_snapshot)
            };
        let outcome = state
            .slash_appeals_mut()
            .cast_resolve_vote(
                appeal_id,
                tx.sender,
                approved,
                voter_weight,
                electorate_w,
                ballot_to_store,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        if matches!(
            outcome,
            boing_state::CastResolveOutcome::Finalized { approved: true }
        ) {
            let slash_id = state
                .slash_appeals()
                .get_appeal(appeal_id)
                .map(|a| a.slash_id)
                .ok_or_else(|| VmError::MediaBlob("appeal not found after finalize".into()))?;
            let slash = state
                .slash_appeals()
                .get_slash(slash_id)
                .cloned()
                .ok_or_else(|| VmError::MediaBlob("slash not found after finalize".into()))?;
            match slash.reason {
                boing_state::ConsensusSlashReason::BlobFailedServe => {
                    boing_tokenomics::restore_failed_serve_penalty(
                        state,
                        &slash.account,
                        slash_id,
                        slash.amount,
                    )
                    .map_err(|e| VmError::MediaBlob(e.to_string()))?;
                }
                _ => {
                    boing_tokenomics::restore_equivocation_slash(
                        state,
                        &slash.account,
                        slash_id,
                        slash.amount,
                    )
                    .map_err(|e| VmError::MediaBlob(e.to_string()))?;
                }
            };
        }
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: appeal_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    /// Phase 31/32: BLS aggregate resolve (tx 33). Verifies self-contained aggregate,
    /// then stake-weighted-casts each bitset signer. Optional until Phase 32 flip; required
    /// for multi-pin when `bls_committee_flip_from` is active.
    fn execute_resolve_slash_appeal_bls_aggregate(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        appeal_id: u64,
        approved: bool,
        signer_bitset: &[u8],
        aggregate_signature: boing_primitives::BlsSignatureG2,
        signer_bls_pubkeys: &[boing_primitives::BlsPublicKeyG1],
        height: u64,
    ) -> Result<VmExecutionResult, VmError> {
        if matches!(self.bls_aggregate_resolve_refused_from, Some(f) if height >= f) {
            return Err(VmError::MediaBlob(
                "ResolveSlashAppealBlsAggregate (33) refused: its BLS keys are not bound to the resolvers on chain; use ResolveSlashAppealAttested (32)"
                    .into(),
            ));
        }
        phase32_admit_bls_aggregate_resolve_tx().map_err(|e| VmError::MediaBlob(e.to_string()))?;
        if !PHASE32_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED {
            return Err(VmError::MediaBlob(
                "ResolveSlashAppealBlsAggregate (33) consensus admit not wired; use ResolveSlashAppealAttested (32)"
                    .into(),
            ));
        }
        state
            .slash_appeals_mut()
            .gate_resolve_window(appeal_id, height)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        let (slash_id, pin_set_commitment, electorate_w_snapshot) = state
            .slash_appeals()
            .get_appeal(appeal_id)
            .filter(|a| a.status == boing_state::ConsensusAppealStatus::Pending)
            .map(|a| (a.slash_id, a.pin_set_commitment, a.electorate_w_snapshot))
            .ok_or_else(|| {
                VmError::MediaBlob(
                    "appeal not found or not pending for BLS aggregate resolve".into(),
                )
            })?;

        let pinned: Vec<AccountId> = state
            .slash_appeal_resolvers()
            .map(|s| s.to_vec())
            .unwrap_or_default();
        if pinned.is_empty() {
            return Err(VmError::MediaBlob(
                "empty slash_appeal_resolvers pin set — cannot execute BLS aggregate resolve"
                    .into(),
            ));
        }
        let current_pin_commit = phase20_pin_set_commitment(&pinned);
        if !phase20_is_legacy_electorate_snapshot(electorate_w_snapshot, &pin_set_commitment)
            && current_pin_commit != pin_set_commitment
        {
            return Err(VmError::MediaBlob(
                "slash appeal pin set changed since submit".into(),
            ));
        }

        let chain_id = self
            .registration_chain_id
            .or_else(default_signing_chain_id)
            .unwrap_or(0);
        let payload = BlsAggregateResolveSelfContainedPayload {
            appeal_id,
            approved,
            signer_bitset: signer_bitset.to_vec(),
            aggregate_signature,
            signer_bls_pubkeys: signer_bls_pubkeys.to_vec(),
        };
        phase32_verify_aggregate_resolve_self_contained(
            chain_id,
            slash_id,
            &pin_set_commitment,
            &pinned,
            &payload,
        )
        .map_err(|e| VmError::MediaBlob(format!("invalid BLS aggregate resolve: {e}")))?;

        let signers = phase32_decode_signer_bitset(&pinned, signer_bitset)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        let electorate_w =
            if phase20_is_legacy_electorate_snapshot(electorate_w_snapshot, &pin_set_commitment) {
                let mut w = 0u128;
                for id in &pinned {
                    w = w.saturating_add(state.get(id).map(|a| a.stake).unwrap_or(0));
                }
                w
            } else {
                electorate_w_snapshot
            };

        let mut batch: Vec<(
            AccountId,
            bool,
            u128,
            Option<boing_primitives::SlashAppealBallotSignature>,
        )> = Vec::with_capacity(signers.len());
        for voter in &signers {
            let voter_w = state.get(voter).map(|a| a.stake).unwrap_or(0);
            batch.push((*voter, approved, voter_w, None));
        }

        let outcome = state
            .slash_appeals_mut()
            .cast_resolve_votes_batch(appeal_id, &batch, electorate_w)
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;

        if matches!(
            outcome,
            boing_state::CastResolveOutcome::Finalized { approved: true }
        ) {
            let slash = state
                .slash_appeals()
                .get_slash(slash_id)
                .cloned()
                .ok_or_else(|| VmError::MediaBlob("slash not found after finalize".into()))?;
            match slash.reason {
                boing_state::ConsensusSlashReason::BlobFailedServe => {
                    boing_tokenomics::restore_failed_serve_penalty(
                        state,
                        &slash.account,
                        slash_id,
                        slash.amount,
                    )
                    .map_err(|e| VmError::MediaBlob(e.to_string()))?;
                }
                _ => {
                    boing_tokenomics::restore_equivocation_slash(
                        state,
                        &slash.account,
                        slash_id,
                        slash.amount,
                    )
                    .map_err(|e| VmError::MediaBlob(e.to_string()))?;
                }
            };
        }

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        Ok(VmExecutionResult {
            gas_used: media_blob_meta_tx_gas(),
            return_data: appeal_id.to_le_bytes().to_vec(),
            logs: Vec::new(),
        })
    }

    fn execute_contract_deploy(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        // Defense in depth: same full QA path as mempool (`Mempool::insert`), using payload fields.
        // Malicious blocks must not apply deploys that honest mempools would reject.
        let Some((bytecode, purpose, desc_hash, asset_name, asset_symbol)) =
            tx.payload.as_contract_deploy()
        else {
            return Err(VmError::NotImplemented("Not a contract deploy"));
        };

        match check_contract_deploy_full_with_metadata(
            bytecode,
            purpose,
            desc_hash,
            asset_name,
            asset_symbol,
            &self.qa_at(exec_ctx),
        ) {
            QaResult::Allow => {}
            QaResult::Reject(r) => {
                return Err(VmError::QaRejected {
                    rule_id: r.rule_id.0,
                    message: r.message,
                });
            }
            QaResult::Unsure => {
                if self.qa_pool_config.public_membership {
                    return self.register_unsure_deploy(state, tx, exec_ctx);
                }
                if self.qa_canonical_active(exec_ctx.block_height) {
                    // v0.1.23: no public pool to review it, so an Unsure deploy is not admitted.
                    return Err(VmError::QaRejected {
                        rule_id: boing_qa::RuleId::SOFT_RULE_FAILED.to_string(),
                        message: "deploy QA Unsure with public QA membership off".to_string(),
                    });
                }
                // Legacy / admin-pool path: Unsure is not a hard reject. Community QA pool admits
                // some Unsure txs; at execution we only enforce Allow vs Reject.
                boing_telemetry::component_debug(
                    "boing_execution::vm",
                    "execution",
                    "deploy_qa_unsure_proceeding",
                    "contract deploy QA Unsure at execution — proceeding with deploy",
                );
            }
        }

        let contract_addr = if let Some(salt) = tx.payload.deploy_create2_salt() {
            create2_contract_address(&tx.sender, &salt, bytecode)
        } else {
            nonce_derived_contract_address(&tx.sender, tx.nonce)
        };
        if state.get(&contract_addr).is_some() || state.get_contract_code(&contract_addr).is_some()
        {
            return Err(VmError::DeploymentAddressInUse);
        }

        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        state.insert(boing_primitives::Account {
            id: contract_addr,
            state: boing_primitives::AccountState {
                balance: 0,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let uses_init = contract_deploy_uses_init_code(bytecode);
        let init_body = contract_deploy_init_body(bytecode);
        let (gas_used, logs, stored_code) = if uses_init {
            let init_budget = declared_budget(
                GAS_PER_CONTRACT_DEPLOY_INIT,
                gas_limit,
                GAS_PER_CONTRACT_DEPLOY,
            );
            let mut interpreter = Interpreter::new(init_body.to_vec(), init_budget);
            let g_init = interpreter
                .run_with_qa(
                    tx.sender,
                    contract_addr,
                    &[],
                    state,
                    &self.qa_at(exec_ctx),
                    exec_ctx,
                )
                .inspect_err(|_| {
                    *failed_gas = GAS_PER_CONTRACT_DEPLOY
                        .saturating_add(interpreter.gas_used.min(GAS_PER_CONTRACT_DEPLOY_INIT));
                })?;
            let runtime = interpreter.return_data.take().unwrap_or_default();
            if exec_ctx.vm_hardening {
                qa_check_init_runtime(
                    &runtime,
                    purpose,
                    desc_hash,
                    asset_name,
                    asset_symbol,
                    &self.qa_at(exec_ctx),
                )
                .inspect_err(|_| {
                    *failed_gas = GAS_PER_CONTRACT_DEPLOY.saturating_add(g_init);
                })?;
            }
            let logs = std::mem::take(&mut interpreter.logs);
            let gas = GAS_PER_CONTRACT_DEPLOY.saturating_add(g_init);
            (gas, logs, runtime)
        } else {
            (GAS_PER_CONTRACT_DEPLOY, Vec::new(), bytecode.to_vec())
        };

        state.set_contract_code(contract_addr, stored_code);
        Ok(VmExecutionResult {
            gas_used,
            return_data: Vec::new(),
            logs,
        })
    }

    fn register_unsure_deploy(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        exec_ctx: VmExecutionContext,
    ) -> Result<VmExecutionResult, VmError> {
        let height = exec_ctx.block_height;
        let subject = tx.id();
        if state.qa_pending(&subject).is_some() {
            return Err(VmError::QaPendingAlreadyRegistered);
        }
        if self.qa_canonical_active(height) {
            // v0.1.24: the committed pool's anti-congestion caps bound on-chain review state.
            let cfg = &self.qa_pool_config;
            let (total, mine) = state.qa_pending_counts(&tx.sender);
            let full = cfg.max_pending_items == 0 || total >= cfg.max_pending_items as usize;
            let deployer_full =
                cfg.max_pending_per_deployer > 0 && mine >= cfg.max_pending_per_deployer as usize;
            if full || deployer_full {
                return Err(VmError::QaRejected {
                    rule_id: boing_qa::RuleId::SOFT_RULE_FAILED.to_string(),
                    message: if full {
                        "deploy QA Unsure and the QA pool is at capacity".to_string()
                    } else {
                        "deploy QA Unsure and the deployer's QA pool slots are full".to_string()
                    },
                });
            }
        }
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;
        let mut record = QaPendingRecord::new(tx.clone(), height);
        if self.qa_v2_active(height) {
            // QA v2: the review window is measured from this block's timestamp.
            record = record.with_entered_timestamp(exec_ctx.block_timestamp);
        }
        state.insert_qa_pending(subject, record);
        Ok(VmExecutionResult {
            gas_used: GAS_PER_CONTRACT_DEPLOY,
            return_data: b"qa_pending".to_vec(),
            logs: Vec::new(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_qa_pool_vote(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        subject: Hash,
        vote: QaPoolVoteKind,
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        let voter = tx.sender;
        let deployer = {
            let record = state
                .qa_pending(&subject)
                .ok_or(VmError::QaPendingNotFound)?;
            record.deployer
        };
        // QA pool amounts are configured in whole BOING: compare the stake in the same unit.
        let unit = self.denomination_at(exec_ctx.block_height).unit();
        let voter_stake = state.get(&voter).map(|s| s.stake).unwrap_or(0) / unit;
        self.qa_pool_config
            .voter_eligibility(voter, Some(deployer), Some(voter_stake))
            .map_err(|e| match e {
                boing_qa::QaVoterIneligible::DeployerConflict => {
                    VmError::QaVoterIneligible("deployer cannot vote on their own Unsure deploy")
                }
                boing_qa::QaVoterIneligible::InsufficientStake => {
                    VmError::QaVoterIneligible("voter stake below min_voter_stake")
                }
                boing_qa::QaVoterIneligible::NotMember => {
                    VmError::QaVoterIneligible("voter is not eligible under qa_pool_config")
                }
            })?;
        // QA v2 default (audit 2026-12-12): with an open validator set, only its current
        // consensus set may review, so a deployer can't approve itself from faucet-funded
        // side accounts.
        if self.qa_pool_config.validators_only {
            if let Some(params) = state.open_validator_params() {
                // The set holds node ids; an open validator votes from the owner account that
                // registered it (and holds its bond), which is usually a different key. Anchors
                // review at once; an open validator only after QA_REVIEWER_MIN_EPOCHS epochs since
                // it registered (decided 2026-12-12), so a throwaway faucet-funded validator would
                // have to keep a node producing blocks unjailed that long before it can vote.
                let open = state.open_validators();
                let wait = QA_REVIEWER_MIN_EPOCHS.saturating_mul(params.epoch_len);
                let height = exec_ctx.block_height;
                let set = open.consensus_set(params, height).unwrap_or_default();
                let anchor = params.anchors_at(height).contains(&voter) && set.contains(&voter);
                let mut in_set = false;
                let mut seasoned = false;
                for (node, r) in &open.records {
                    if (*node == voter || r.owner == voter) && set.contains(node) {
                        in_set = true;
                        seasoned |= height >= r.registered_at.saturating_add(wait);
                    }
                }
                if !anchor && !in_set {
                    return Err(VmError::QaVoterIneligible(
                        "only current validators may review in the QA v2 pool",
                    ));
                }
                if !anchor && !seasoned {
                    return Err(VmError::QaVoterIneligible(
                        "a new open validator may review only after its waiting period",
                    ));
                }
            }
        }

        let sender_state = state.get_mut(&voter).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        let pay_abstain = self.qa_pool_config.pay_abstain;
        let reward_each = self
            .qa_pool_config
            .reward_per_counted_vote
            .saturating_mul(unit);
        let (decision, unpaid) = {
            let record = state
                .qa_pending_mut(&subject)
                .ok_or(VmError::QaPendingNotFound)?;
            record.votes.insert(voter, vote);

            let mut allow = 0usize;
            let mut reject = 0usize;
            for kind in record.votes.values() {
                match kind {
                    QaPoolVoteKind::Allow => allow += 1,
                    QaPoolVoteKind::Reject => reject += 1,
                    QaPoolVoteKind::Abstain => {}
                }
            }
            let decision = self.qa_pool_config.quorum_decision(allow, reject);
            if matches!(decision, QaQuorumDecision::Pending) {
                return Ok(VmExecutionResult {
                    gas_used: GAS_PER_QA_POOL_VOTE,
                    return_data: b"qa_vote_pending".to_vec(),
                    logs: Vec::new(),
                });
            }
            let unpaid = unpaid_counted_voters(record, pay_abstain);
            for id in &unpaid {
                record.rewarded.insert(*id);
            }
            (decision, unpaid)
        };
        let _paid = boing_tokenomics::pay_qa_counted_voters(state, &unpaid, reward_each);

        match decision {
            QaQuorumDecision::Allow => {
                let rec = state
                    .remove_qa_pending(&subject)
                    .ok_or(VmError::QaPendingNotFound)?;
                // Charge init-code gas to the voter's tx (issue #61 item 26); previously discarded.
                // The init budget honours the vote's declared gas limit, and init work done before a
                // failure is reported as failed gas (charged under the up-front gas rule).
                let init_budget = declared_budget(
                    GAS_PER_CONTRACT_DEPLOY_INIT,
                    gas_limit,
                    GAS_PER_QA_POOL_VOTE,
                );
                let mut init_work = 0u64;
                let init_gas = self
                    .install_contract_from_deploy_tx(
                        state,
                        &rec.tx,
                        exec_ctx,
                        init_budget,
                        &mut init_work,
                    )
                    .inspect_err(|_| {
                        *failed_gas = GAS_PER_QA_POOL_VOTE.saturating_add(init_work);
                    })?;
                Ok(VmExecutionResult {
                    gas_used: GAS_PER_QA_POOL_VOTE.saturating_add(init_gas),
                    return_data: b"qa_vote_allow".to_vec(),
                    logs: Vec::new(),
                })
            }
            QaQuorumDecision::Reject => {
                let _ = state.remove_qa_pending(&subject);
                Ok(VmExecutionResult {
                    gas_used: GAS_PER_QA_POOL_VOTE,
                    return_data: b"qa_vote_reject".to_vec(),
                    logs: Vec::new(),
                })
            }
            QaQuorumDecision::Pending => unreachable!(),
        }
    }

    /// Create the contract for a previously registered Unsure deploy (nonce already consumed).
    /// Returns gas used by init-code execution (0 when the deploy has no init section).
    fn install_contract_from_deploy_tx(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        exec_ctx: VmExecutionContext,
        init_budget: u64,
        init_work: &mut u64,
    ) -> Result<u64, VmError> {
        let Some((bytecode, purpose, desc_hash, asset_name, asset_symbol)) =
            tx.payload.as_contract_deploy()
        else {
            return Err(VmError::NotImplemented("QA allow of non-deploy"));
        };
        let contract_addr = if let Some(salt) = tx.payload.deploy_create2_salt() {
            create2_contract_address(&tx.sender, &salt, bytecode)
        } else {
            nonce_derived_contract_address(&tx.sender, tx.nonce)
        };
        if state.get(&contract_addr).is_some() || state.get_contract_code(&contract_addr).is_some()
        {
            return Err(VmError::DeploymentAddressInUse);
        }
        state.insert(boing_primitives::Account {
            id: contract_addr,
            state: boing_primitives::AccountState {
                balance: 0,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let uses_init = contract_deploy_uses_init_code(bytecode);
        let init_body = contract_deploy_init_body(bytecode);
        let (stored_code, init_gas) = if uses_init {
            let mut interpreter = Interpreter::new(init_body.to_vec(), init_budget);
            let g_init = interpreter
                .run_with_qa(
                    tx.sender,
                    contract_addr,
                    &[],
                    state,
                    &self.qa_at(exec_ctx),
                    exec_ctx,
                )
                .inspect_err(|_| *init_work = interpreter.gas_used.min(init_budget))?;
            *init_work = g_init;
            let runtime = interpreter.return_data.take().unwrap_or_default();
            if exec_ctx.vm_hardening {
                qa_check_init_runtime(
                    &runtime,
                    purpose,
                    desc_hash,
                    asset_name,
                    asset_symbol,
                    &self.qa_at(exec_ctx),
                )?;
            }
            (runtime, g_init)
        } else {
            (bytecode.to_vec(), 0)
        };
        state.set_contract_code(contract_addr, stored_code);
        Ok(init_gas)
    }

    /// Apply every batch step in order. Any error aborts with `Err`; the block executor reverts the
    /// whole tx to its checkpoint (all-or-nothing) and consumes the nonce.
    fn execute_batch(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        calls: &[BatchCall],
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        validate_batch_calls(calls).map_err(|e| VmError::InvalidBatch(e.to_string()))?;
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        let mut gas_used = GAS_BATCH_BASE;
        let mut vm_budget =
            declared_budget(self.call_gas_limit, gas_limit, batch_fixed_gas(calls.len()));
        let mut logs = Vec::new();
        let mut return_data = Vec::new();
        for (index, call) in calls.iter().enumerate() {
            let step_err = |e: VmError| VmError::BatchStepFailed {
                index,
                reason: e.to_string(),
            };
            *failed_gas = gas_used;
            match call {
                BatchCall::Transfer { to, amount } => {
                    let s = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
                    s.balance = s
                        .balance
                        .checked_sub(*amount)
                        .ok_or_else(|| step_err(VmError::InsufficientBalance))?;
                    match state.get_mut(to) {
                        Some(r) => r.balance = r.balance.saturating_add(*amount),
                        None => state.insert(boing_primitives::Account {
                            id: *to,
                            state: AccountState {
                                balance: *amount,
                                ..Default::default()
                            },
                        }),
                    }
                    gas_used = gas_used.saturating_add(GAS_PER_BATCH_TRANSFER);
                }
                BatchCall::ContractCall { contract, calldata } => {
                    let code = state
                        .get_contract_code(contract)
                        .ok_or_else(|| step_err(VmError::AccountNotFound))?
                        .clone();
                    let mut interpreter = Interpreter::new(code, vm_budget);
                    let g = interpreter
                        .run_with_qa(
                            tx.sender,
                            *contract,
                            calldata,
                            state,
                            &self.qa_at(exec_ctx),
                            exec_ctx,
                        )
                        .map_err(|e| {
                            *failed_gas = gas_used
                                .saturating_add(GAS_PER_BATCH_CONTRACT_CALL_STEP)
                                .saturating_add(interpreter.gas_used.min(vm_budget));
                            step_err(e)
                        })?;
                    vm_budget = vm_budget.saturating_sub(g);
                    logs.append(&mut interpreter.logs);
                    return_data = interpreter.return_data.take().unwrap_or_default();
                    gas_used = gas_used
                        .saturating_add(GAS_PER_BATCH_CONTRACT_CALL_STEP)
                        .saturating_add(g);
                }
                BatchCall::ContractCallWithValue {
                    contract,
                    calldata,
                    value,
                } => {
                    if !exec_ctx.native_value {
                        return Err(step_err(VmError::NativeValueNotActive));
                    }
                    let code = state
                        .get_contract_code(contract)
                        .ok_or_else(|| step_err(VmError::AccountNotFound))?
                        .clone();
                    move_native(state, tx.sender, *contract, *value).map_err(step_err)?;
                    let mut interpreter = Interpreter::new(code, vm_budget);
                    interpreter.call_value = *value;
                    let g = interpreter
                        .run_with_qa(
                            tx.sender,
                            *contract,
                            calldata,
                            state,
                            &self.qa_at(exec_ctx),
                            exec_ctx,
                        )
                        .map_err(|e| {
                            *failed_gas = gas_used
                                .saturating_add(GAS_PER_BATCH_CONTRACT_CALL_STEP)
                                .saturating_add(interpreter.gas_used.min(vm_budget));
                            step_err(e)
                        })?;
                    vm_budget = vm_budget.saturating_sub(g);
                    logs.append(&mut interpreter.logs);
                    return_data = interpreter.return_data.take().unwrap_or_default();
                    gas_used = gas_used
                        .saturating_add(GAS_PER_BATCH_CONTRACT_CALL_STEP)
                        .saturating_add(g);
                }
            }
        }
        Ok(VmExecutionResult {
            gas_used,
            return_data,
            logs,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_contract_call(
        &self,
        state: &mut StateStore,
        tx: &Transaction,
        contract: &AccountId,
        calldata: &[u8],
        value: u128,
        exec_ctx: VmExecutionContext,
        gas_limit: u64,
        failed_gas: &mut u64,
    ) -> Result<VmExecutionResult, VmError> {
        let sender_state = state.get_mut(&tx.sender).ok_or(VmError::AccountNotFound)?;
        sender_state.nonce = sender_state
            .nonce
            .checked_add(1)
            .ok_or(VmError::NonceOverflow)?;

        let code = state
            .get_contract_code(contract)
            .ok_or(VmError::AccountNotFound)?
            .clone();
        // Value moves before the code runs (so `SELFBALANCE` includes it). Any later failure reverts
        // the whole tx to its checkpoint, refunding the value.
        if value > 0 {
            move_native(state, tx.sender, *contract, value)?;
        }
        let budget = declared_budget(self.call_gas_limit, gas_limit, 0);
        let mut interpreter = Interpreter::new(code, budget);
        interpreter.call_value = value;
        let gas_used = interpreter
            .run_with_qa(
                tx.sender,
                *contract,
                calldata,
                state,
                &self.qa_at(exec_ctx),
                exec_ctx,
            )
            .inspect_err(|_| *failed_gas = interpreter.gas_used.min(budget))?;
        let return_data = interpreter.return_data.take().unwrap_or_default();
        let logs = std::mem::take(&mut interpreter.logs);
        Ok(VmExecutionResult {
            gas_used,
            return_data,
            logs,
        })
    }
}

/// Settle expired serve challenges: mark FailedServe, refund challenger bond, burn provider penalty,
/// assign a consensus `slash_id` (Phase 12), and seed the consensus slash-appeal book (Phase 14).
///
/// Called at the start of Challenge/Respond and once per block (producer + importer) so FailedServe
/// settles automatically without waiting for another sample tx.
pub fn settle_expired_serve_challenges(
    state: &mut StateStore,
    height: u64,
) -> Result<usize, VmError> {
    let failed = state.sample_serve_mut().take_newly_failed(height);
    if failed.is_empty() {
        return Ok(0);
    }
    let escrow = blob_sample_serve_challenge_bond_escrow_account();
    let mut n = 0usize;
    for c in failed {
        if c.bond_settled {
            continue;
        }
        // Bond was escrowed from challenger at open → refund challenger.
        if c.bond_amount > 0 {
            move_native(state, escrow, c.challenger, c.bond_amount)?;
        }
        // Phase 15: allocate slash id first so the provider penalty moves into a
        // per-slash escrow (not FEE_BURN_SINK) for fail-closed approve restores.
        let slash_id = state.slash_appeals().peek_next_slash_id();
        if c.provider_penalty > 0 {
            move_native(
                state,
                escrow,
                boing_tokenomics::slash_escrow_account(slash_id),
                c.provider_penalty,
            )?;
        }
        state.sample_serve_mut().mark_bond_settled(
            &c.blob_id,
            c.chunk_index,
            &c.provider,
            &c.challenger,
        );
        // Pin onto the challenge so FailedServe ids cannot collide with equivocation/liveness.
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                slash_id,
                c.provider,
                c.provider_penalty,
                boing_state::ConsensusSlashReason::BlobFailedServe,
                height,
                PHASE14_FAILED_SERVE_APPEAL_WINDOW_BLOCKS,
            )
            .map_err(|e| VmError::MediaBlob(e.to_string()))?;
        let _ = state.sample_serve_mut().set_failed_serve_slash_id(
            &c.blob_id,
            c.chunk_index,
            &c.provider,
            &c.challenger,
            slash_id,
        );
        // Phase 13: consume settle receipt when FailedServe closes the challenge.
        let _ = state.sample_offers_mut().remove_settle_receipt(
            &c.blob_id,
            c.chunk_index,
            &c.provider,
            &c.challenger,
        );
        n = n.saturating_add(1);
    }
    Ok(n)
}

/// Thin MVP: host-pinned consensus validator set, else open Active / bonded stake.
fn sender_may_resolve_slash_appeal(state: &StateStore, sender: &AccountId) -> bool {
    if let Some(set) = state.slash_appeal_resolvers() {
        return set.iter().any(|a| a == sender);
    }
    if let Some(rec) = state.open_validators().records.get(sender) {
        if matches!(
            rec.status,
            boing_state::ValidatorStatus::Active | boing_state::ValidatorStatus::Pending
        ) {
            return true;
        }
    }
    state.get(sender).is_some_and(|s| s.stake > 0)
}

/// Housekeeping: settle FailedServe + prune stale settle receipts + expire overdue
/// appeals + prune Expired / ancient Approved·Rejected appeals + prune terminal
/// serve challenges past retention.
pub fn apply_media_blob_block_housekeeping(
    state: &mut StateStore,
    height: u64,
) -> Result<usize, VmError> {
    let settled = settle_expired_serve_challenges(state, height)?;
    let _ = state.sample_offers_mut().prune_settle_receipts(height);
    // Phase 21: stuck Pending (W=0 / incomplete tallies) → Expired; no restore.
    let _ = state.slash_appeals_mut().expire_pending_appeals(height);
    // Phase 23: drop Expired past resolve_deadline + 4096; slash rows stay.
    let _ = state.slash_appeals_mut().prune_expired_appeals(height);
    // Phase 25: drop Approved / Rejected past resolve_deadline + 4096; slash rows stay.
    let _ = state.slash_appeals_mut().prune_resolved_appeals(height);
    // Phase 24: drop Responded / settled FailedServe past deadline + 4096.
    let _ = state.sample_serve_mut().prune_terminal_challenges(height);
    Ok(settled)
}

/// Move native BOING `from -> to` (journaled through [`StateStore::get_mut`] / `insert`, so a tx
/// revert undoes it). Creates `to` when absent; `from == to` and `amount == 0` are no-ops (after the
/// balance check).
pub(crate) fn move_native(
    state: &mut StateStore,
    from: AccountId,
    to: AccountId,
    amount: u128,
) -> Result<(), VmError> {
    let have = state.get(&from).map(|s| s.balance).unwrap_or(0);
    if have < amount {
        return Err(VmError::InsufficientBalance);
    }
    if amount == 0 || from == to {
        return Ok(());
    }
    let to_balance = state.get(&to).map(|s| s.balance).unwrap_or(0);
    let credited = to_balance
        .checked_add(amount)
        .ok_or(VmError::InsufficientBalance)?;
    let f = state.get_mut(&from).ok_or(VmError::AccountNotFound)?;
    f.balance -= amount;
    match state.get_mut(&to) {
        Some(t) => t.balance = credited,
        None => state.insert(boing_primitives::Account {
            id: to,
            state: AccountState {
                balance: amount,
                ..Default::default()
            },
        }),
    }
    Ok(())
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{AccessList, Account, AccountState, CONTRACT_DEPLOY_INIT_CODE_MARKER};
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    #[test]
    fn full_qa_reject_empty_bytecode() {
        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let tx = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: vec![],
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        assert!(matches!(
            vm.execute(&tx, &mut state),
            Err(VmError::QaRejected { .. })
        ));
    }

    #[test]
    fn full_qa_unsure_deploy_still_executes() {
        let reg = RuleRegistry::new().with_always_review_categories(vec!["meme".to_string()]);
        let vm = Vm::with_qa_registry(reg);
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let tx = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: vec![0x00],
                purpose_category: "meme".to_string(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        assert!(vm.execute(&tx, &mut state).is_ok());
        assert_eq!(state.get(&sender).unwrap().nonce, 1);
    }

    #[test]
    fn deploy_init_code_emits_log_and_installs_returned_runtime() {
        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        // Init: LOG0 (empty data), MSTORE zero word at 0, RETURN 1 byte → runtime STOP (0x00).
        let init = vec![
            0x60, 0x00, 0x60, 0x00, 0xa0, // LOG0
            0x60, 0x00, 0x60, 0x00, 0x52, // MSTORE
            0x60, 0x01, 0x60, 0x00, 0xf3, // RETURN offset 0 size 1
        ];
        let mut bytecode = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
        bytecode.extend(init);
        let deploy = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        let out = vm.execute(&deploy, &mut state).unwrap();
        assert_eq!(out.logs.len(), 1);
        assert!(out.logs[0].topics.is_empty());
        assert!(out.logs[0].data.is_empty());
        let contract = nonce_derived_contract_address(&sender, 0);
        assert_eq!(
            state.get_contract_code(&contract).unwrap().as_slice(),
            &[0x00]
        );
    }

    fn init_deploy_tx(sender: AccountId, init: Vec<u8>) -> Transaction {
        let mut bytecode = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
        bytecode.extend(init);
        Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        }
    }

    fn funded_sender(state: &mut StateStore) -> AccountId {
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                ..Default::default()
            },
        });
        sender
    }

    /// Build init bytecode that `RETURN`s exactly `runtime` (≤32 bytes) via a single `MSTORE`.
    fn init_returning(runtime: &[u8]) -> Vec<u8> {
        assert!(!runtime.is_empty() && runtime.len() <= 32);
        let mut word = [0u8; 32];
        word[..runtime.len()].copy_from_slice(runtime);
        let mut init = vec![0x7f]; // PUSH32
        init.extend_from_slice(&word);
        init.extend([0x60, 0x00, 0x52]); // PUSH1 0; MSTORE
        init.extend([0x60, runtime.len() as u8, 0x60, 0x00, 0xf3]); // RETURN size, offset 0
        init
    }

    /// Audit #61 item 3: the runtime returned by init code is QA-checked from the VM hardening
    /// height (empty runtime, runtime carrying the init marker); before it, stored as-is.
    #[test]
    fn init_code_runtime_qa_is_gated() {
        // RETURN offset 0 size 0 → empty runtime.
        let empty = vec![0x60, 0x00, 0x60, 0x00, 0xf3];
        // MSTORE marker in byte 31, RETURN offset 31 size 1 → runtime = [marker].
        let marker = vec![
            0x60,
            CONTRACT_DEPLOY_INIT_CODE_MARKER,
            0x60,
            0x00,
            0x52,
            0x60,
            0x01,
            0x60,
            0x1f,
            0xf3,
        ];
        for init in [empty, marker] {
            // Gate active (from genesis).
            let vm = Vm::new();
            let mut state = StateStore::new();
            let sender = funded_sender(&mut state);
            let r = vm.execute(&init_deploy_tx(sender, init.clone()), &mut state);
            assert!(matches!(r, Err(VmError::QaRejected { .. })), "{r:?}");
            assert!(state
                .get_contract_code(&nonce_derived_contract_address(&sender, 0))
                .is_none());

            // Before the gate: historical behaviour, runtime stored unchecked.
            let mut vm = Vm::new();
            vm.set_vm_hardening_from(u64::MAX);
            let mut state = StateStore::new();
            let sender = funded_sender(&mut state);
            vm.execute(&init_deploy_tx(sender, init.clone()), &mut state)
                .unwrap();
            assert!(state
                .get_contract_code(&nonce_derived_contract_address(&sender, 0))
                .is_some());
        }
    }

    /// Audit #61 item 3 (exact finding): a well-formed init stub can RETURN runtime that would be
    /// Rejected if deployed directly (invalid opcode / blocklisted hash). With hardening the deploy
    /// fails; without it the bad runtime is stored. Covers top-level deploy and in-contract CREATE2.
    #[test]
    fn init_code_cannot_smuggle_rejected_runtime() {
        use crate::bytecode::Opcode;
        use boing_primitives::hasher;

        let bad_opcode_runtime = vec![0xff];
        // STOP is normally Allow; blocklisting its hash models a known-bad runtime whose bytes do
        // not appear as a contiguous scam pattern inside the init PUSH immediate (which the outer
        // deploy QA would already catch).
        let blocklisted_runtime = vec![0x00];
        let mut h = hasher();
        h.update(&blocklisted_runtime);
        let blocked_hash = *h.finalize().as_bytes();
        let block_reg = RuleRegistry::new().with_blocklist(vec![blocked_hash]);

        assert!(matches!(
            check_contract_deploy_full(
                &bad_opcode_runtime,
                Some("dapp"),
                None,
                &RuleRegistry::new()
            ),
            QaResult::Reject(_)
        ));
        assert!(matches!(
            check_contract_deploy_full(&blocklisted_runtime, Some("dapp"), None, &block_reg),
            QaResult::Reject(_)
        ));

        for (runtime, registry) in [
            (bad_opcode_runtime.as_slice(), RuleRegistry::new()),
            (blocklisted_runtime.as_slice(), block_reg.clone()),
        ] {
            let init = init_returning(runtime);
            let mut deploy_probe = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
            deploy_probe.extend_from_slice(&init);
            let probe = check_contract_deploy_full(&deploy_probe, Some("dapp"), None, &registry);
            assert!(
                matches!(probe, QaResult::Allow),
                "init stub alone must pass QA so the bypass is real: {probe:?}"
            );

            // Hardening on → Reject, no code installed.
            let vm = Vm::with_qa_registry(registry.clone());
            let mut state = StateStore::new();
            let sender = funded_sender(&mut state);
            let r = vm.execute(&init_deploy_tx(sender, init.clone()), &mut state);
            assert!(
                matches!(
                    &r,
                    Err(VmError::QaRejected { message, .. }) if message.contains("init-code runtime")
                ),
                "{r:?}"
            );
            assert!(state
                .get_contract_code(&nonce_derived_contract_address(&sender, 0))
                .is_none());

            // Hardening off → historical bypass: bad runtime stored.
            let mut vm = Vm::with_qa_registry(registry.clone());
            vm.set_vm_hardening_from(u64::MAX);
            let mut state = StateStore::new();
            let sender = funded_sender(&mut state);
            vm.execute(&init_deploy_tx(sender, init.clone()), &mut state)
                .unwrap();
            assert_eq!(
                state
                    .get_contract_code(&nonce_derived_contract_address(&sender, 0))
                    .unwrap()
                    .as_slice(),
                runtime
            );
        }

        // CREATE2 path: factory deploys a compact `0xFD || init` that RETURNs `[0xff]`.
        // Short init (fits in one MSTORE word with the marker): PUSH1 0xff; PUSH1 0; MSTORE;
        // RETURN offset 31 size 1.
        let init = vec![0x60, 0xff, 0x60, 0x00, 0x52, 0x60, 0x01, 0x60, 0x1f, 0xf3];
        let mut deploy_bytes = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
        deploy_bytes.extend_from_slice(&init);
        let salt = [7u8; 32];

        let mut factory = Vec::new();
        assert!(deploy_bytes.len() <= 32);
        let mut word = [0u8; 32];
        word[..deploy_bytes.len()].copy_from_slice(&deploy_bytes);
        factory.push(Opcode::Push32 as u8);
        factory.extend_from_slice(&word);
        factory.extend([Opcode::Push1 as u8, 0x00, Opcode::MStore as u8]);
        factory.extend([
            Opcode::Push1 as u8,
            0x00, // offset
            Opcode::Push1 as u8,
            deploy_bytes.len() as u8, // size
        ]);
        factory.push(Opcode::Push32 as u8);
        factory.extend_from_slice(&salt);
        factory.extend([Opcode::Create2 as u8, Opcode::Stop as u8]);

        let vm = Vm::new(); // hardening from genesis
        let mut state = StateStore::new();
        let sender = funded_sender(&mut state);
        vm.execute(
            &Transaction {
                nonce: 0,
                sender,
                payload: TransactionPayload::ContractDeploy {
                    bytecode: factory.clone(),
                    create2_salt: None,
                },
                access_list: AccessList::default(),
            },
            &mut state,
        )
        .unwrap();
        let factory_addr = nonce_derived_contract_address(&sender, 0);
        let call = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::ContractCall {
                contract: factory_addr,
                calldata: Vec::new(),
            },
            access_list: AccessList::default(),
        };
        let r = vm.execute(&call, &mut state);
        assert!(
            matches!(
                &r,
                Err(VmError::QaRejected { message, .. }) if message.contains("init-code runtime")
            ),
            "CREATE2 must QA-check returned runtime: {r:?}"
        );
        let expected_child = create2_contract_address(&factory_addr, &salt, &deploy_bytes);
        assert!(
            state.get_contract_code(&expected_child).is_none(),
            "smuggled CREATE2 child must not be installed"
        );

        // Without hardening, the same CREATE2 installs the bad runtime.
        let mut vm = Vm::new();
        vm.set_vm_hardening_from(u64::MAX);
        let mut state = StateStore::new();
        let sender = funded_sender(&mut state);
        vm.execute(
            &Transaction {
                nonce: 0,
                sender,
                payload: TransactionPayload::ContractDeploy {
                    bytecode: factory,
                    create2_salt: None,
                },
                access_list: AccessList::default(),
            },
            &mut state,
        )
        .unwrap();
        let factory_addr = nonce_derived_contract_address(&sender, 0);
        vm.execute(
            &Transaction {
                nonce: 1,
                sender,
                payload: TransactionPayload::ContractCall {
                    contract: factory_addr,
                    calldata: Vec::new(),
                },
                access_list: AccessList::default(),
            },
            &mut state,
        )
        .unwrap();
        let expected_child = create2_contract_address(&factory_addr, &salt, &deploy_bytes);
        assert_eq!(
            state.get_contract_code(&expected_child).unwrap().as_slice(),
            bad_opcode_runtime.as_slice()
        );
    }

    #[test]
    fn contract_call_smoke_emits_log_and_returns_caller() {
        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let code = crate::reference_token::smoke_contract_bytecode();
        let deploy = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: code,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        let out = vm.execute(&deploy, &mut state).unwrap();
        assert!(out.logs.is_empty());
        let contract = nonce_derived_contract_address(&sender, 0);
        let call = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::ContractCall {
                contract,
                calldata: b"ping".to_vec(),
            },
            access_list: AccessList::default(),
        };
        let out2 = vm.execute(&call, &mut state).unwrap();
        assert_eq!(out2.return_data.as_slice(), sender.0.as_slice());
        assert_eq!(out2.logs.len(), 1);
        assert_eq!(out2.logs[0].data.as_slice(), b"ping");
    }

    #[test]
    fn nested_call_opcode_merges_child_logs_and_caller_is_parent_contract() {
        use crate::bytecode::Opcode;

        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let smoke_code = crate::reference_token::smoke_contract_bytecode();
        let deploy_smoke = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: smoke_code,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        vm.execute(&deploy_smoke, &mut state).unwrap();
        let smoke_addr = nonce_derived_contract_address(&sender, 0);

        let mut ping_word = [0u8; 32];
        ping_word[0..4].copy_from_slice(b"ping");
        let mut router_code = Vec::new();
        router_code.push(Opcode::Push32 as u8);
        router_code.extend_from_slice(&ping_word);
        router_code.extend([
            Opcode::Push1 as u8,
            0x00,
            Opcode::MStore as u8,
            Opcode::Push32 as u8,
        ]);
        router_code.extend_from_slice(&smoke_addr.0);
        router_code.extend([
            Opcode::Push1 as u8,
            0x00,
            Opcode::Push1 as u8,
            0x04,
            Opcode::Push1 as u8,
            0x20,
            Opcode::Push1 as u8,
            0x20,
            Opcode::Call as u8,
            Opcode::Stop as u8,
        ]);

        let deploy_router = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: router_code,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        vm.execute(&deploy_router, &mut state).unwrap();
        let router_addr = nonce_derived_contract_address(&sender, 1);

        let call = Transaction {
            nonce: 2,
            sender,
            payload: TransactionPayload::ContractCall {
                contract: router_addr,
                calldata: Vec::new(),
            },
            access_list: AccessList::default(),
        };
        let out = vm.execute(&call, &mut state).unwrap();
        assert_eq!(out.logs.len(), 1);
        assert_eq!(out.logs[0].data.as_slice(), b"ping");

        let smoke_caller_key = [1u8; 32];
        let stored = state.get_contract_storage(&smoke_addr, &smoke_caller_key);
        assert_eq!(stored, router_addr.0);
    }

    #[test]
    fn deploy_create2_address_matches_prediction() {
        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let code = vec![0x00, 0x00];
        let salt = [7u8; 32];
        let expected = create2_contract_address(&sender, &salt, &code);
        let deploy = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: code.clone(),
                create2_salt: Some(salt),
            },
            access_list: AccessList::default(),
        };
        assert!(vm.execute(&deploy, &mut state).is_ok());
        assert!(state.get_contract_code(&expected).is_some());
        assert_eq!(state.get(&sender).unwrap().nonce, 1);
    }

    #[test]
    fn deploy_create2_second_time_fails_address_in_use() {
        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let code = vec![0x00];
        let salt = [9u8; 32];
        let deploy1 = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: code.clone(),
                create2_salt: Some(salt),
            },
            access_list: AccessList::default(),
        };
        assert!(vm.execute(&deploy1, &mut state).is_ok());
        let deploy2 = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: code,
                create2_salt: Some(salt),
            },
            access_list: AccessList::default(),
        };
        assert!(matches!(
            vm.execute(&deploy2, &mut state),
            Err(VmError::DeploymentAddressInUse)
        ));
        assert_eq!(state.get(&sender).unwrap().nonce, 1);
    }

    #[test]
    fn in_contract_create2_deploys_deterministic_child() {
        use crate::bytecode::Opcode;

        let vm = Vm::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let salt = [1u8; 32];
        // Factory: MSTORE 0,0 (runtime byte 0x00 at mem[0]); CREATE2 with offset 0 size 1.
        let mut factory = Vec::new();
        factory.extend([
            Opcode::Push1 as u8,
            0x00,
            Opcode::Push1 as u8,
            0x00,
            Opcode::MStore as u8,
        ]);
        // Stack before CREATE2: offset (bottom), size, salt (top) — pops salt, size, offset.
        factory.extend([Opcode::Push1 as u8, 0x00, Opcode::Push1 as u8, 0x01]);
        factory.push(Opcode::Push32 as u8);
        factory.extend_from_slice(&salt);
        factory.extend([Opcode::Create2 as u8, Opcode::Stop as u8]);

        let deploy_factory = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: factory,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        vm.execute(&deploy_factory, &mut state).unwrap();
        let factory_addr = nonce_derived_contract_address(&sender, 0);
        let expected_child = create2_contract_address(&factory_addr, &salt, &[0x00]);

        let call = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::ContractCall {
                contract: factory_addr,
                calldata: Vec::new(),
            },
            access_list: AccessList::default(),
        };
        vm.execute(&call, &mut state).unwrap();
        assert_eq!(
            state.get_contract_code(&expected_child).unwrap().as_slice(),
            &[0x00]
        );
        assert_eq!(
            state.get(&factory_addr).unwrap().nonce,
            0,
            "factory nonce unchanged"
        );
    }
}

/// Name registry params when the registry is configured and `height` is at/after activation.
fn name_params_at(
    state: &StateStore,
    height: u64,
) -> Result<boing_state::NameRegistryParams, VmError> {
    let params = state
        .name_registry_params()
        .cloned()
        .ok_or_else(|| VmError::Name(boing_state::NameRegistryError::Disabled.to_string()))?;
    if height < params.activation_height {
        return Err(VmError::Name(
            boing_state::NameRegistryError::NotYetActive {
                activation_height: params.activation_height,
            }
            .to_string(),
        ));
    }
    Ok(params)
}

/// Name registry transactions (`Name*` payloads). Mutates the registry, burns rent from the sender and
/// bumps the nonce. All failures leave the state untouched (the caller reverts via checkpoint anyway).
/// `sender_keyed`: security review #6 (v4) — commitments are stored per sender, so copying a pending
/// `NameCommit` hash no longer blocks the victim's commit.
fn execute_name_tx(
    state: &mut StateStore,
    tx: &Transaction,
    height: u64,
    sender_keyed: bool,
    unit: u128,
) -> Result<u64, VmError> {
    let params = name_params_at(state, height)?;
    let me = tx.sender;
    let name_err = |e: boing_state::NameRegistryError| VmError::Name(e.to_string());
    let label = |raw: &str| -> Result<String, VmError> {
        boing_primitives::normalize_name(raw)
            .map_err(|e| name_err(boing_state::NameRegistryError::InvalidName(e.to_string())))
    };
    let balance = state.get(&me).map(|s| s.balance).unwrap_or(0);
    let rent: u128 = match &tx.payload {
        TransactionPayload::NameCommit { commitment } => {
            state
                .names_mut()
                .commit_keyed(&params, height, me, *commitment, sender_keyed)
                .map_err(name_err)?;
            0
        }
        TransactionPayload::NameRegister {
            name,
            salt,
            target,
            years,
        } => {
            let l = label(name)?;
            let (rent, _) = state
                .names()
                .check_register_keyed(&params, height, me, &l, salt, *years, sender_keyed)
                .map_err(name_err)?;
            // Rent tables are whole BOING; charge in ledger units.
            let rent = rent.saturating_mul(unit);
            if balance < rent {
                return Err(name_err(
                    boing_state::NameRegistryError::InsufficientBalance { rent },
                ));
            }
            state
                .names_mut()
                .register_keyed(&params, height, me, &l, salt, *target, *years, sender_keyed)
                .map_err(name_err)?
                .saturating_mul(unit)
        }
        TransactionPayload::NameRenew { name, years } => {
            let l = label(name)?;
            // Security review #5: no full registry clone per renewal. Renew in place; on insufficient
            // balance the error makes the executor revert the tx through its (journaled) checkpoint.
            let rent = state
                .names_mut()
                .renew(&params, height, me, &l, *years)
                .map_err(name_err)?
                .saturating_mul(unit);
            if balance < rent {
                return Err(name_err(
                    boing_state::NameRegistryError::InsufficientBalance { rent },
                ));
            }
            rent
        }
        TransactionPayload::NameTransfer { name, new_owner } => {
            let l = label(name)?;
            state
                .names_mut()
                .transfer(&params, height, me, &l, *new_owner)
                .map_err(name_err)?;
            0
        }
        TransactionPayload::NameSetTarget { name, target } => {
            let l = label(name)?;
            state
                .names_mut()
                .set_target(&params, height, me, &l, *target)
                .map_err(name_err)?;
            0
        }
        TransactionPayload::NameSetPrimary { name } => {
            let l = match name {
                Some(n) => Some(label(n)?),
                None => None,
            };
            state
                .names_mut()
                .set_primary(&params, height, me, l.as_deref())
                .map_err(name_err)?;
            0
        }
        TransactionPayload::NameRelease { name } => {
            let l = label(name)?;
            state
                .names_mut()
                .release(&params, height, me, &l)
                .map_err(name_err)?;
            0
        }
        _ => unreachable!("execute_name_tx called with a non-name payload"),
    };
    let sender_state = state.get_mut(&me).ok_or(VmError::AccountNotFound)?;
    // Rent is burned: removed from the payer, credited to nobody.
    sender_state.balance = sender_state
        .balance
        .checked_sub(rent)
        .ok_or(VmError::InsufficientBalance)?;
    sender_state.nonce = sender_state
        .nonce
        .checked_add(1)
        .ok_or(VmError::NonceOverflow)?;
    Ok(base::NAME)
}

/// Open validator params when the mode is configured and `height` is at/after activation.
fn open_validator_params_at(
    state: &StateStore,
    height: u64,
) -> Result<boing_state::OpenValidatorParams, VmError> {
    let params = state.open_validator_params().cloned().ok_or_else(|| {
        VmError::OpenValidator(boing_state::OpenValidatorError::Disabled.to_string())
    })?;
    if height < params.activation_height {
        return Err(VmError::OpenValidator(
            boing_state::OpenValidatorError::NotYetActive {
                activation_height: params.activation_height,
            }
            .to_string(),
        ));
    }
    Ok(params)
}

/// Hard cap on one VM frame's linear memory. Memory growth is not separately metered, so without a
/// cap a tiny contract (`PUSH <2^40> MSTORE`) makes the node try to allocate terabytes (abort) or hit
/// `Vec` capacity-overflow panics. Real contracts use kilobytes; calldata/return buffers are already
/// bounded far below this.
pub const MAX_VM_MEMORY_BYTES: usize = 8 * 1024 * 1024;

/// Keyless protocol accounts that may not be vesting beneficiaries (nobody could ever claim).
pub fn vesting_reserved_accounts() -> Vec<AccountId> {
    vec![
        boing_tokenomics::PROTOCOL_TREASURY,
        boing_tokenomics::FEE_BURN_SINK,
        boing_primitives::bridge_escrow_account(),
    ]
}

/// Keyless protocol accounts that may not be multisig owners (they could never approve).
pub fn multisig_reserved_accounts() -> Vec<AccountId> {
    let mut v = vesting_reserved_accounts();
    v.push(boing_primitives::vesting_escrow_account());
    v
}

/// A stored multisig (see [`boing_primitives::multisig`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultisigAccount {
    pub account: AccountId,
    pub config: boing_primitives::MultisigConfig,
    pub owners: Vec<AccountId>,
}

impl MultisigAccount {
    #[must_use]
    pub fn owner_index(&self, who: &AccountId) -> Option<u8> {
        self.owners.iter().position(|o| o == who).map(|i| i as u8)
    }
}

/// One stored multisig proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultisigProposal {
    pub id: u64,
    pub meta: boing_primitives::ProposalMeta,
    pub action: boing_primitives::MultisigAction,
}

fn read_multisig_config(
    state: &StateStore,
    ms: &AccountId,
) -> Option<boing_primitives::MultisigConfig> {
    boing_primitives::MultisigConfig::from_storage_word(
        &state.get_contract_storage(ms, &boing_primitives::multisig_config_key()),
    )
}

/// Validators whose votes count toward a bridge claim at `height`, given the block's pinned
/// consensus set: the active anchors in anchor mode, every validator otherwise.
#[must_use]
pub fn bridge_counting_validators(
    state: &StateStore,
    validators: &[AccountId],
    height: u64,
) -> Vec<AccountId> {
    match state.open_validator_params() {
        Some(params) => {
            let active: Vec<AccountId> = params
                .anchors_at(height)
                .iter()
                .filter(|a| validators.contains(a))
                .copied()
                .collect();
            if active.is_empty() {
                validators.to_vec()
            } else {
                active
            }
        }
        None => validators.to_vec(),
    }
}

/// The key that signs bridge claims for `validator`: its registered attestor, else its own id.
#[must_use]
pub fn bridge_attestor_of(state: &StateStore, validator: &AccountId) -> AccountId {
    let w = state.get_contract_storage(
        &boing_primitives::bridge_escrow_account(),
        &boing_primitives::bridge_attestor_key(validator),
    );
    if w == [0u8; 32] {
        *validator
    } else {
        AccountId(w)
    }
}

/// Read a multisig's config and owners from state (`None` if `ms` is not a multisig).
pub fn read_multisig(state: &StateStore, ms: &AccountId) -> Option<MultisigAccount> {
    read_multisig_at(state, ms, true)
}

fn read_multisig_at(
    state: &StateStore,
    ms: &AccountId,
    protected: bool,
) -> Option<MultisigAccount> {
    if protected && state.get_contract_code(ms).is_some() {
        return None;
    }
    let config = read_multisig_config(state, ms)?;
    let owners = (0..config.owner_count)
        .map(|i| {
            AccountId(state.get_contract_storage(ms, &boing_primitives::multisig_owner_key(i)))
        })
        .collect();
    Some(MultisigAccount {
        account: *ms,
        config,
        owners,
    })
}

/// Read one proposal of a multisig from state.
pub fn read_multisig_proposal(
    state: &StateStore,
    ms: &AccountId,
    id: u64,
) -> Option<MultisigProposal> {
    let meta = boing_primitives::ProposalMeta::from_storage_word(
        &state.get_contract_storage(ms, &boing_primitives::multisig_proposal_meta_key(id)),
    )?;
    let bytes = boing_primitives::bytes_from_storage_words(
        |i| state.get_contract_storage(ms, &boing_primitives::multisig_proposal_action_key(id, i)),
        boing_primitives::MULTISIG_MAX_ACTION_BYTES,
    )?;
    let action = boing_primitives::decode_multisig_action(&bytes)?;
    Some(MultisigProposal { id, meta, action })
}

fn validate_multisig_action(action: &boing_primitives::MultisigAction) -> Result<(), VmError> {
    match action {
        boing_primitives::MultisigAction::Transfer { amount, .. } => {
            if *amount == 0 {
                return Err(VmError::Multisig(
                    "transfer amount must be above zero".into(),
                ));
            }
            Ok(())
        }
        boing_primitives::MultisigAction::SetOwners { owners, threshold } => {
            boing_primitives::validate_multisig_owners(
                owners,
                *threshold,
                &multisig_reserved_accounts(),
            )
            .map_err(|e| VmError::Multisig(e.to_string()))
        }
    }
}

/// Everything that could make [`apply_multisig_action`] fail, checked without writing.
fn check_multisig_action(
    state: &StateStore,
    ms: &AccountId,
    action: &boing_primitives::MultisigAction,
) -> Result<(), VmError> {
    validate_multisig_action(action)?;
    if let boing_primitives::MultisigAction::Transfer { amount, .. } = action {
        let bal = state.get(ms).map(|a| a.balance).unwrap_or(0);
        if bal < *amount {
            return Err(VmError::Multisig(format!(
                "multisig balance {bal} is below the transfer amount {amount}"
            )));
        }
    }
    Ok(())
}

fn apply_multisig_action(
    state: &mut StateStore,
    ms: &AccountId,
    current: &MultisigAccount,
    action: &boing_primitives::MultisigAction,
) -> Result<(), VmError> {
    use boing_primitives::{
        multisig_config_key, multisig_owner_key, MultisigAction, MultisigConfig,
    };
    match action {
        MultisigAction::Transfer { to, amount } => {
            let ms_state = state.get_mut(ms).ok_or(VmError::AccountNotFound)?;
            ms_state.balance = ms_state
                .balance
                .checked_sub(*amount)
                .ok_or(VmError::InsufficientBalance)?;
            boing_tokenomics::credit_account(state, *to, *amount);
        }
        MultisigAction::SetOwners { owners, threshold } => {
            let cfg = MultisigConfig {
                threshold: *threshold,
                owner_count: owners.len() as u8,
                epoch: current
                    .config
                    .epoch
                    .checked_add(1)
                    .ok_or_else(|| VmError::Multisig("epoch overflow".into()))?,
            };
            state.merge_contract_storage(*ms, multisig_config_key(), cfg.to_storage_word());
            for i in 0..current.config.owner_count.max(cfg.owner_count) {
                let word = owners.get(usize::from(i)).map(|o| o.0).unwrap_or([0u8; 32]);
                state.merge_contract_storage(*ms, multisig_owner_key(i), word);
            }
        }
    }
    Ok(())
}

/// One stored vesting schedule (see [`boing_primitives::vesting`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VestingSchedule {
    pub id: u64,
    pub beneficiary: AccountId,
    pub creator: AccountId,
    pub amount: u128,
    pub claimed: u128,
    pub terms: boing_primitives::VestingTerms,
}

/// Read schedule `id` from state, or `None` if it was never created.
pub fn read_vesting_schedule(state: &StateStore, id: u64) -> Option<VestingSchedule> {
    use boing_primitives::{u128_from_storage_word, vesting_field_key, VestingField};
    let escrow = boing_primitives::vesting_escrow_account();
    let word = |f| state.get_contract_storage(&escrow, &vesting_field_key(id, f));
    let amount = u128_from_storage_word(&word(VestingField::Amount));
    if id == 0 || amount == 0 {
        return None;
    }
    Some(VestingSchedule {
        id,
        beneficiary: AccountId(word(VestingField::Beneficiary)),
        creator: AccountId(word(VestingField::Creator)),
        amount,
        claimed: u128_from_storage_word(&word(VestingField::Claimed)),
        terms: boing_primitives::VestingTerms::from_storage_word(&word(VestingField::Terms)),
    })
}

/// Write a vesting schedule into genesis state: the next id, `amount` credited to the keyless
/// escrow, and the same storage layout as `VestingCreate`. No sender is debited (the amount is part
/// of the genesis supply). Only for building height-0 state; the caller validates the terms.
pub fn insert_genesis_vesting_schedule(
    state: &mut StateStore,
    creator: AccountId,
    beneficiary: AccountId,
    amount: u128,
    terms: boing_primitives::VestingTerms,
) -> u64 {
    use boing_primitives::{
        u128_to_storage_word, u64_to_storage_word, vesting_field_key, VestingField,
    };
    let escrow = boing_primitives::vesting_escrow_account();
    let id = vesting_schedule_count(state) + 1;
    boing_tokenomics::credit_account(state, escrow, amount);
    state.merge_contract_storage(
        escrow,
        boing_primitives::vesting_last_id_key(),
        u64_to_storage_word(id),
    );
    state.merge_contract_storage(
        escrow,
        vesting_field_key(id, VestingField::Beneficiary),
        beneficiary.0,
    );
    state.merge_contract_storage(
        escrow,
        vesting_field_key(id, VestingField::Creator),
        creator.0,
    );
    state.merge_contract_storage(
        escrow,
        vesting_field_key(id, VestingField::Amount),
        u128_to_storage_word(amount),
    );
    state.merge_contract_storage(
        escrow,
        vesting_field_key(id, VestingField::Terms),
        terms.to_storage_word(),
    );
    id
}

/// Number of vesting schedules created so far (ids are `1..=count`).
pub fn vesting_schedule_count(state: &StateStore) -> u64 {
    boing_primitives::u64_from_storage_word(&state.get_contract_storage(
        &boing_primitives::vesting_escrow_account(),
        &boing_primitives::vesting_last_id_key(),
    ))
}

#[derive(Debug, thiserror::Error)]
pub enum VmError {
    #[error("Pool deposit exceeds the allowed rounding or ratio tolerance")]
    PoolDepositOutOfBounds,
    #[error("Account not found")]
    AccountNotFound,
    #[error("Insufficient balance")]
    InsufficientBalance,
    /// `NATIVE_TRANSFER` amount does not fit in `u128` (high 128 bits of the word are set).
    #[error("Native transfer amount exceeds u128")]
    NativeAmountExceedsU128,
    #[error("Unbond not mature: unlock at height {unlock_height}, current {current_height}")]
    UnbondNotMature {
        unlock_height: u64,
        current_height: u64,
    },
    #[error("Nonce overflow")]
    NonceOverflow,
    #[error("Invalid nonce: expected {expected}, got {got}")]
    InvalidNonce { expected: u64, got: u64 },
    #[error("Not implemented: {0}")]
    NotImplemented(&'static str),
    #[error("Out of gas")]
    OutOfGas,
    #[error("Stack underflow")]
    StackUnderflow,
    #[error("Invalid bytecode")]
    InvalidBytecode,
    #[error("Invalid jump destination")]
    InvalidJump,
    #[error("Invalid log event: {0}")]
    InvalidLog(&'static str),
    #[error("Deployment address already has an account or code")]
    DeploymentAddressInUse,
    #[error("Division by zero")]
    DivisionByZero,
    #[error("Contract call depth limit exceeded")]
    CallDepthExceeded,
    #[error("CALL input or output buffer exceeds protocol limit")]
    CallBufferTooLarge,
    #[error(
        "VM stack depth exceeded (max {} items)",
        crate::interpreter::MAX_STACK_DEPTH
    )]
    StackOverflow,
    #[error("VM memory limit exceeded (max {MAX_VM_MEMORY_BYTES} bytes per frame)")]
    MemoryLimitExceeded,
    #[error("QA rejected: {rule_id} — {message}")]
    QaRejected { rule_id: String, message: String },
    #[error("QA pool vote ineligible: {0}")]
    QaVoterIneligible(&'static str),
    #[error("QA pool item not registered on-chain")]
    QaPendingNotFound,
    #[error("QA pool item already registered")]
    QaPendingAlreadyRegistered,
    #[error("In-contract CREATE2 is not available for this storage backend")]
    Create2NotSupported,
    #[error("CREATE2 init code size is zero")]
    Create2InitCodeEmpty,
    #[error("Invalid batch: {0}")]
    InvalidBatch(String),
    #[error("Batch step {index} failed: {reason} (whole batch reverted)")]
    BatchStepFailed { index: usize, reason: String },
    #[error("Open validator: {0}")]
    OpenValidator(String),
    #[error("Name registry: {0}")]
    Name(String),
    #[error("Native value on contract calls is not active at this height")]
    NativeValueNotActive,
    #[error("Native balance / transfer is not available for this storage backend")]
    NativeValueNotSupported,
    #[error("Media blobs (PutBlob) are not active at this height (activation={from:?})")]
    MediaBlobsNotActive { from: Option<u64> },
    #[error("Media blob: {0}")]
    MediaBlob(String),
    #[error("Vesting: {0}")]
    Vesting(String),
    #[error("Multisig: {0}")]
    Multisig(String),
}

/// Apply CREATE2-style deploy from inside a contract: QA, address derivation, account insert, optional init, runtime install.
/// `deployer` is the **current contract** (`ADDRESS`); init runs with `CALLER` = `deployer` (factory semantics).
/// `parent_call_depth` is the depth of the frame that executed `CREATE2` (constructor runs at `+1`).
/// Audit #61 item 3 (from the VM hardening height): the runtime bytecode an init program returns
/// is what gets stored and executed, so it must pass the same deploy QA as a direct deploy. It may
/// not itself carry the init-code marker (that would smuggle an unchecked body past QA again).
/// `Unsure` is not escalated here: the deploy as a whole already went through the Unsure path.
fn qa_check_init_runtime(
    runtime: &[u8],
    purpose: Option<&str>,
    desc_hash: Option<&[u8]>,
    asset_name: Option<&str>,
    asset_symbol: Option<&str>,
    registry: &RuleRegistry,
) -> Result<(), VmError> {
    if contract_deploy_uses_init_code(runtime) {
        return Err(VmError::QaRejected {
            rule_id: boing_qa::RuleId::MALFORMED_BYTECODE.to_string(),
            message:
                "runtime bytecode returned by init code must not start with the init-code marker"
                    .to_string(),
        });
    }
    match check_contract_deploy_full_with_metadata(
        runtime,
        purpose,
        desc_hash,
        asset_name,
        asset_symbol,
        registry,
    ) {
        QaResult::Reject(r) => Err(VmError::QaRejected {
            rule_id: r.rule_id.0,
            message: format!("init-code runtime: {}", r.message),
        }),
        QaResult::Allow | QaResult::Unsure => Ok(()),
    }
}

pub(crate) fn apply_in_tx_create2(
    state: &mut StateStore,
    qa_registry: &RuleRegistry,
    deployer: AccountId,
    salt: [u8; 32],
    bytecode: Vec<u8>,
    init_gas_limit: u64,
    parent_logs: &mut Vec<ExecutionLog>,
    parent_call_depth: u8,
    exec_ctx: VmExecutionContext,
) -> Result<(AccountId, u64), VmError> {
    if bytecode.is_empty() {
        return Err(VmError::Create2InitCodeEmpty);
    }

    match check_contract_deploy_full(&bytecode, Some("dapp"), None, qa_registry) {
        QaResult::Allow => {}
        QaResult::Reject(r) => {
            return Err(VmError::QaRejected {
                rule_id: r.rule_id.0,
                message: r.message,
            });
        }
        // In-tx CREATE2 has no QA-pool path; Unsure must not silently install (issue #61 item 27).
        QaResult::Unsure => {
            return Err(VmError::QaRejected {
                rule_id: boing_qa::RuleId::SOFT_RULE_FAILED.to_string(),
                message: "in-tx CREATE2 QA Unsure: deploy via a top-level ContractDeploy for community review"
                    .to_string(),
            });
        }
    }

    let contract_addr = create2_contract_address(&deployer, &salt, &bytecode);
    if state.get(&contract_addr).is_some() || state.get_contract_code(&contract_addr).is_some() {
        return Err(VmError::DeploymentAddressInUse);
    }

    state.insert(boing_primitives::Account {
        id: contract_addr,
        state: boing_primitives::AccountState {
            balance: 0,
            nonce: 0,
            stake: 0,
            ..Default::default()
        },
    });

    let uses_init = contract_deploy_uses_init_code(&bytecode);
    let init_body = contract_deploy_init_body(&bytecode);
    let (stored_code, init_gas) = if uses_init {
        let mut interpreter = Interpreter::new(init_body.to_vec(), init_gas_limit);
        let init_depth = parent_call_depth.saturating_add(1);
        if init_depth >= crate::interpreter::MAX_CALL_DEPTH {
            return Err(VmError::CallDepthExceeded);
        }
        let g = interpreter.run_nested(
            deployer,
            contract_addr,
            &[],
            state,
            qa_registry,
            init_depth,
            exec_ctx,
        )?;
        Interpreter::merge_child_logs(parent_logs, &interpreter)?;
        let runtime = interpreter.return_data.take().unwrap_or_default();
        if exec_ctx.vm_hardening {
            qa_check_init_runtime(&runtime, Some("dapp"), None, None, None, qa_registry)?;
        }
        (runtime, g)
    } else {
        (bytecode, 0)
    };

    state.set_contract_code(contract_addr, stored_code);
    Ok((contract_addr, init_gas))
}

#[cfg(test)]
mod create2_qa_unsure_tests {
    use super::*;
    use boing_qa::RuleRegistry;

    #[test]
    fn in_tx_create2_rejects_qa_unsure() {
        // Purpose "dapp" is always-review → Unsure; CREATE2 must not proceed (issue #61 item 27).
        let reg = RuleRegistry::new().with_always_review_categories(vec!["dapp".to_string()]);
        let mut state = StateStore::new();
        let deployer = AccountId([3u8; 32]);
        let mut logs = Vec::new();
        let err = apply_in_tx_create2(
            &mut state,
            &reg,
            deployer,
            [1u8; 32],
            vec![0x00], // minimal STOP bytecode
            GAS_PER_CONTRACT_DEPLOY_INIT,
            &mut logs,
            0,
            VmExecutionContext {
                block_height: 1,
                block_timestamp: 1,
                native_value: false,
                vm_hardening: true,
                blake3_opcode: false,
                jump_strict: true,
                qa_canonical: false,
                execution_safety: false,
            },
        )
        .expect_err("Unsure CREATE2 must fail");
        match err {
            VmError::QaRejected { message, .. } => {
                assert!(
                    message.contains("CREATE2 QA Unsure"),
                    "unexpected message: {message}"
                );
            }
            other => panic!("expected QaRejected, got {other}"),
        }
        assert!(
            state
                .get_contract_code(&create2_contract_address(&deployer, &[1u8; 32], &[0x00]))
                .is_none(),
            "no code installed on Unsure"
        );
    }
}

#[cfg(test)]
mod registration_proof_rule_tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    /// Security review #14: before the activation height the v1 proof (and v2 for the right chain)
    /// is accepted; from it only the v2 proof for this chain.
    #[test]
    fn registration_proof_is_height_gated_and_chain_bound() {
        let node = SigningKey::from_bytes(&[7u8; 32]);
        let node_id = AccountId(node.verifying_key().to_bytes());
        let owner = AccountId([9u8; 32]);
        let v1 = boing_primitives::sign_validator_registration(&owner, &node);
        let v2 = boing_primitives::sign_validator_registration_v2(&owner, &node, 6913);
        let other = boing_primitives::sign_validator_registration_v2(&owner, &node, 6914);
        let mut vm = Vm::new();
        assert!(
            vm.registration_proof_ok(5, &owner, &node_id, &v1),
            "no chain id: v1"
        );
        assert!(!vm.registration_proof_ok(5, &owner, &node_id, &v2));
        vm.set_registration_proof_rule(Some(6913), 10);
        assert!(
            vm.registration_proof_ok(9, &owner, &node_id, &v1),
            "v1 before activation"
        );
        assert!(
            vm.registration_proof_ok(9, &owner, &node_id, &v2),
            "v2 before activation"
        );
        assert!(!vm.registration_proof_ok(9, &owner, &node_id, &other));
        assert!(
            !vm.registration_proof_ok(10, &owner, &node_id, &v1),
            "v1 rejected from activation"
        );
        assert!(vm.registration_proof_ok(10, &owner, &node_id, &v2));
        assert!(
            !vm.registration_proof_ok(10, &owner, &node_id, &other),
            "other chain rejected"
        );
        assert!(
            !vm.registration_proof_ok(10, &AccountId([8u8; 32]), &node_id, &v2),
            "bound to owner"
        );
    }
}

#[cfg(test)]
mod slash_appeal_phase14_tests {
    use super::*;
    use boing_primitives::{AccessList, Account, PHASE14_MAX_APPEAL_EVIDENCE_BYTES};
    use boing_state::ConsensusSlashReason;

    fn fund(state: &mut StateStore, id: AccountId, balance: u128, stake: u128, nonce: u64) {
        state.insert(Account {
            id,
            state: AccountState {
                balance,
                nonce,
                stake,
                ..Default::default()
            },
        });
    }

    fn ctx(h: u64) -> VmExecutionContext {
        VmExecutionContext {
            block_height: h,
            block_timestamp: 0,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        }
    }

    #[test]
    fn submit_resolve_approved_restores_failed_serve_balance() {
        let provider = AccountId([2u8; 32]);
        let validator = AccountId([3u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 50, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                7,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                10,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));

        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));

        let submit = Transaction {
            nonce: 0,
            sender: provider,
            payload: TransactionPayload::SubmitSlashAppeal {
                slash_id: 7,
                evidence: b"ok".to_vec(),
            },
            access_list: AccessList::new(vec![provider], vec![provider]),
        };
        vm.execute_with_context(&submit, &mut state, ctx(50))
            .unwrap();
        assert_eq!(state.slash_appeals().list_appeals().len(), 1);

        let resolve = Transaction {
            nonce: 0,
            sender: validator,
            payload: TransactionPayload::ResolveSlashAppeal {
                appeal_id: 1,
                approved: true,
            },
            access_list: AccessList::new(vec![validator], vec![validator]),
        };
        vm.execute_with_context(&resolve, &mut state, ctx(51))
            .unwrap();
        assert!(state.slash_appeals().is_reversed(7));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
        assert_eq!(state.get(&provider).unwrap().stake, 50);
    }

    #[test]
    fn reject_resolve_leaves_balance_unchanged() {
        let provider = AccountId([4u8; 32]);
        let validator = AccountId([5u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 500, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                1,
                provider,
                500,
                ConsensusSlashReason::BlobFailedServe,
                1,
                100,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        let submit = Transaction {
            nonce: 0,
            sender: provider,
            payload: TransactionPayload::SubmitSlashAppeal {
                slash_id: 1,
                evidence: vec![],
            },
            access_list: AccessList::new(vec![provider], vec![provider]),
        };
        vm.execute_with_context(&submit, &mut state, ctx(2))
            .unwrap();
        let resolve = Transaction {
            nonce: 0,
            sender: validator,
            payload: TransactionPayload::ResolveSlashAppeal {
                appeal_id: 1,
                approved: false,
            },
            access_list: AccessList::new(vec![validator], vec![validator]),
        };
        vm.execute_with_context(&resolve, &mut state, ctx(3))
            .unwrap();
        assert!(!state.slash_appeals().is_reversed(1));
        assert_eq!(state.get(&provider).unwrap().balance, 100);
    }

    #[test]
    fn evidence_oversize_and_non_validator_rejected() {
        let provider = AccountId([6u8; 32]);
        let validator = AccountId([7u8; 32]);
        let outsider = AccountId([8u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, outsider, 1_000_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                1,
                provider,
                10,
                ConsensusSlashReason::BlobFailedServe,
                1,
                100,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));

        let oversize = Transaction {
            nonce: 0,
            sender: provider,
            payload: TransactionPayload::SubmitSlashAppeal {
                slash_id: 1,
                evidence: vec![0u8; PHASE14_MAX_APPEAL_EVIDENCE_BYTES + 1],
            },
            access_list: AccessList::new(vec![provider], vec![provider]),
        };
        assert!(vm
            .execute_with_context(&oversize, &mut state, ctx(2))
            .is_err());

        let submit = Transaction {
            nonce: 0,
            sender: provider,
            payload: TransactionPayload::SubmitSlashAppeal {
                slash_id: 1,
                evidence: vec![],
            },
            access_list: AccessList::new(vec![provider], vec![provider]),
        };
        vm.execute_with_context(&submit, &mut state, ctx(2))
            .unwrap();

        let bad = Transaction {
            nonce: 0,
            sender: outsider,
            payload: TransactionPayload::ResolveSlashAppeal {
                appeal_id: 1,
                approved: true,
            },
            access_list: AccessList::new(vec![outsider], vec![outsider]),
        };
        let err = vm
            .execute_with_context(&bad, &mut state, ctx(3))
            .unwrap_err();
        assert!(format!("{err}").contains("consensus validator"));
    }

    #[test]
    fn double_resolve_rejected() {
        let provider = AccountId([9u8; 32]);
        let validator = AccountId([10u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 0, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 50, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                3,
                provider,
                50,
                ConsensusSlashReason::BlobFailedServe,
                1,
                100,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 3,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        let resolve = Transaction {
            nonce: 0,
            sender: validator,
            payload: TransactionPayload::ResolveSlashAppeal {
                appeal_id: 1,
                approved: true,
            },
            access_list: AccessList::new(vec![validator], vec![validator]),
        };
        vm.execute_with_context(&resolve, &mut state, ctx(3))
            .unwrap();
        let mut resolve2 = resolve.clone();
        resolve2.nonce = 1;
        assert!(vm
            .execute_with_context(&resolve2, &mut state, ctx(4))
            .is_err());
    }

    #[test]
    fn equivocation_appeal_restores_stake_when_media_inactive() {
        let offender = AccountId([11u8; 32]);
        let validator = AccountId([12u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, offender, 100, 10_000, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        // Burn sink already holds the slashed stake.
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 5_000, 0, 0);
        state.get_mut(&offender).unwrap().stake = 5_000;
        let slash_id = state
            .slash_appeals_mut()
            .record_slash(
                offender,
                5_000,
                ConsensusSlashReason::Equivocation,
                10,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));

        // Media blobs inactive — Phase 15 always-on for 30/31.
        let vm = Vm::new();
        assert!(vm.media_blobs_from().is_none());
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: offender,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id,
                    evidence: b"ok".to_vec(),
                },
                access_list: AccessList::new(vec![offender], vec![offender]),
            },
            &mut state,
            ctx(50),
        )
        .unwrap();
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: validator,
                payload: TransactionPayload::ResolveSlashAppeal {
                    appeal_id: 1,
                    approved: true,
                },
                access_list: AccessList::new(vec![validator], vec![validator]),
            },
            &mut state,
            ctx(51),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(slash_id));
        assert_eq!(state.get(&offender).unwrap().stake, 10_000);
        assert_eq!(
            state.get(&boing_tokenomics::FEE_BURN_SINK).unwrap().balance,
            0
        );
    }

    #[test]
    fn phase17_equal_stakes_needs_two_approves_before_restore() {
        // Equal stakes [100,100,100] → W=300; need 200 (two votes).
        // Phase 19: multi-pin casts use attested 32 (31 rejected when |pinned|>1).
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([20u8; 32]);
        let key1 = SigningKey::from_bytes(&[21u8; 32]);
        let key2 = SigningKey::from_bytes(&[22u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId([23u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                42,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 42,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        // First approve: still Pending, no restore.
        let sig1 = sign_slash_appeal_resolve_ballot(chain_id, 1, 42, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig1,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(!state.slash_appeals().is_reversed(42));
        assert_eq!(state.get(&provider).unwrap().balance, 100);
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Pending
        );

        // Second approve: Finalized + restore.
        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 42, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(42));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
    }

    #[test]
    fn phase17_whale_one_shot_finalize() {
        // Stakes [900,50,50] → W=1000; whale alone finalizes.
        // Phase 19: multi-pin casts use attested 32 (31 rejected when |pinned|>1).
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([30u8; 32]);
        let whale_key = SigningKey::from_bytes(&[31u8; 32]);
        let whale = AccountId(whale_key.verifying_key().to_bytes());
        let small1 = AccountId([32u8; 32]);
        let small2 = AccountId([33u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, whale, 1_000_000, 900, 0);
        fund(&mut state, small1, 1_000_000, 50, 0);
        fund(&mut state, small2, 1_000_000, 50, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                99,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![whale, small1, small2]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 99,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        let sig = sign_slash_appeal_resolve_ballot(chain_id, 1, 99, true, &whale_key);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: whale,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig,
                },
                access_list: AccessList::new(vec![whale], vec![whale]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(99));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
    }

    #[test]
    fn phase18_attested_threshold_finalize_and_bad_sig_reject() {
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([40u8; 32]);
        let key1 = SigningKey::from_bytes(&[41u8; 32]);
        let key2 = SigningKey::from_bytes(&[42u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId([43u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                55,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));

        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 55,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        // Bad ballot rejected.
        let bad = sign_slash_appeal_resolve_ballot(chain_id, 1, 55, false, &key1);
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: v1,
                    payload: TransactionPayload::ResolveSlashAppealAttested {
                        appeal_id: 1,
                        approved: true,
                        ballot_signature: bad, // wrong `approved` binding
                    },
                    access_list: AccessList::new(vec![v1], vec![v1]),
                },
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("invalid resolve ballot")
                || err.to_string().contains("ballot"),
            "got {err}"
        );
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .is_empty());

        // Two valid attested approves → finalize.
        let sig1 = sign_slash_appeal_resolve_ballot(chain_id, 1, 55, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig1,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        assert!(!state.slash_appeals().is_reversed(55));
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .votes
                .get(&v1)
                .unwrap()
                .ballot_signature,
            Some(sig1)
        );

        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 55, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(5),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(55));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
    }

    #[test]
    fn phase31_bls_aggregate_33_finalizes_and_keeps_32_path() {
        use boing_primitives::{
            phase27_aggregate_bls_signatures, phase27_bls_pubkey_from_ikm, phase27_bls_sign,
            phase31_bls_aggregate_ballot_preimage, phase31_encode_signer_bitset,
            phase31_pin_set_commitment, PHASE31_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED,
            PHASE31_BLS_LIVE_TX32_STILL_ED25519,
        };

        const { assert!(PHASE31_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED) };
        const { assert!(PHASE31_BLS_LIVE_TX32_STILL_ED25519) };

        let provider = AccountId([0x61; 32]);
        let a1 = AccountId([0x62; 32]);
        let a2 = AccountId([0x63; 32]);
        let a3 = AccountId([0x64; 32]);
        let chain_id = 6913u64;
        let ikm1 = [0x71u8; 32];
        let ikm2 = [0x72u8; 32];
        let pk1 = phase27_bls_pubkey_from_ikm(&ikm1).unwrap();
        let pk2 = phase27_bls_pubkey_from_ikm(&ikm2).unwrap();

        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, a1, 1_000_000, 100, 0);
        fund(&mut state, a2, 1_000_000, 100, 0);
        fund(&mut state, a3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                610,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![a1, a2, a3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 610,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        let pinned = [a1, a2, a3];
        let pin_commit = phase31_pin_set_commitment(&pinned);
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .pin_set_commitment,
            pin_commit
        );
        let msg = phase31_bls_aggregate_ballot_preimage(chain_id, 1, 610, true, &pin_commit);
        let s1 = phase27_bls_sign(&ikm1, &msg).unwrap();
        let s2 = phase27_bls_sign(&ikm2, &msg).unwrap();
        let agg = phase27_aggregate_bls_signatures(&[s1, s2]).unwrap();
        let bits = phase31_encode_signer_bitset(&pinned, &[a1, a2]).unwrap();

        // Submitter a1 (validator committee member) relays the aggregate.
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: a1,
                payload: TransactionPayload::ResolveSlashAppealBlsAggregate {
                    appeal_id: 1,
                    approved: true,
                    signer_bitset: bits,
                    aggregate_signature: agg,
                    signer_bls_pubkeys: vec![pk1, pk2],
                },
                access_list: AccessList::new(vec![a1], vec![a1]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(610));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().votes.len(),
            2,
            "both bitset signers recorded"
        );
    }

    #[test]
    fn bls_aggregate_33_refused_from_gate() {
        use boing_primitives::{
            phase27_aggregate_bls_signatures, phase27_bls_pubkey_from_ikm, phase27_bls_sign,
            phase31_bls_aggregate_ballot_preimage, phase31_encode_signer_bitset,
            phase31_pin_set_commitment, PHASE31_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED,
            PHASE31_BLS_LIVE_TX32_STILL_ED25519,
        };

        const { assert!(PHASE31_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED) };
        const { assert!(PHASE31_BLS_LIVE_TX32_STILL_ED25519) };

        let provider = AccountId([0x61; 32]);
        let a1 = AccountId([0x62; 32]);
        let a2 = AccountId([0x63; 32]);
        let a3 = AccountId([0x64; 32]);
        let chain_id = 6913u64;
        let ikm1 = [0x71u8; 32];
        let ikm2 = [0x72u8; 32];
        let pk1 = phase27_bls_pubkey_from_ikm(&ikm1).unwrap();
        let pk2 = phase27_bls_pubkey_from_ikm(&ikm2).unwrap();

        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, a1, 1_000_000, 100, 0);
        fund(&mut state, a2, 1_000_000, 100, 0);
        fund(&mut state, a3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                610,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![a1, a2, a3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        // Audit 2026-12-12: the tx's own BLS keys aren't bound to the resolvers, so tx 33 fails
        // from the gate height on.
        vm.set_bls_aggregate_resolve_refused_from(Some(3));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 610,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        let pinned = [a1, a2, a3];
        let pin_commit = phase31_pin_set_commitment(&pinned);
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .pin_set_commitment,
            pin_commit
        );
        let msg = phase31_bls_aggregate_ballot_preimage(chain_id, 1, 610, true, &pin_commit);
        let s1 = phase27_bls_sign(&ikm1, &msg).unwrap();
        let s2 = phase27_bls_sign(&ikm2, &msg).unwrap();
        let agg = phase27_aggregate_bls_signatures(&[s1, s2]).unwrap();
        let bits = phase31_encode_signer_bitset(&pinned, &[a1, a2]).unwrap();

        // Submitter a1 (validator committee member) relays the aggregate.
        let res = vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: a1,
                payload: TransactionPayload::ResolveSlashAppealBlsAggregate {
                    appeal_id: 1,
                    approved: true,
                    signer_bitset: bits,
                    aggregate_signature: agg,
                    signer_bls_pubkeys: vec![pk1, pk2],
                },
                access_list: AccessList::new(vec![a1], vec![a1]),
            },
            &mut state,
            ctx(3),
        );
        let err = res.unwrap_err();
        assert!(err.to_string().contains("not bound"), "{err}");
        assert!(!state.slash_appeals().is_reversed(610));
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .is_empty());
    }

    #[test]
    fn phase18_unattested_31_still_works() {
        let provider = AccountId([50u8; 32]);
        let validator = AccountId([51u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                77,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 77,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: validator,
                payload: TransactionPayload::ResolveSlashAppeal {
                    appeal_id: 1,
                    approved: true,
                },
                access_list: AccessList::new(vec![validator], vec![validator]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(77));
        let v = state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .get(&validator)
            .unwrap();
        assert!(v.ballot_signature.is_none());
    }

    #[test]
    fn phase19_multi_pin_31_rejected() {
        let provider = AccountId([60u8; 32]);
        let v1 = AccountId([61u8; 32]);
        let v2 = AccountId([62u8; 32]);
        let v3 = AccountId([63u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                88,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 88,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: v1,
                    payload: TransactionPayload::ResolveSlashAppeal {
                        appeal_id: 1,
                        approved: true,
                    },
                    access_list: AccessList::new(vec![v1], vec![v1]),
                },
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("ResolveSlashAppealAttested")
                || err.to_string().contains("|slash_appeal_resolvers| > 1"),
            "got {err}"
        );
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .is_empty());
        assert!(!state.slash_appeals().is_reversed(88));
    }

    #[test]
    fn phase19_multi_pin_32_threshold_finalize() {
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([70u8; 32]);
        let key1 = SigningKey::from_bytes(&[71u8; 32]);
        let key2 = SigningKey::from_bytes(&[72u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId([73u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                89,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));

        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 89,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        let sig1 = sign_slash_appeal_resolve_ballot(chain_id, 1, 89, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig1,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(!state.slash_appeals().is_reversed(89));

        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 89, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(89));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
    }

    #[test]
    fn phase19_solo_pinned_one_31_still_works() {
        // |pinned|=1 keeps unattested 31 (Phase 19 committee rule is len > 1 only).
        let provider = AccountId([80u8; 32]);
        let validator = AccountId([81u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                90,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 90,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: validator,
                payload: TransactionPayload::ResolveSlashAppeal {
                    appeal_id: 1,
                    approved: true,
                },
                access_list: AccessList::new(vec![validator], vec![validator]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(90));
    }

    #[test]
    fn phase19_mid_tally_mixed_none_and_some_finalizes() {
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        // Simulate pre-upgrade unattested vote (ballot=None) retained mid-tally, then
        // new multi-pin casts via 32 still finalize without stripping historical weight.
        let provider = AccountId([85u8; 32]);
        let key1 = SigningKey::from_bytes(&[86u8; 32]);
        let key2 = SigningKey::from_bytes(&[87u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId([88u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                91,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));

        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 91,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();

        // Historical unattested cast (pre-Phase-19 / direct registry) — keep weight.
        state
            .slash_appeals_mut()
            .cast_resolve_vote(1, v1, true, 100, 300, None)
            .unwrap();
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .get(&v1)
            .unwrap()
            .ballot_signature
            .is_none());
        assert!(!state.slash_appeals().is_reversed(91));

        // New multi-pin cast must be 32.
        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 91, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(91));
        assert_eq!(state.get(&provider).unwrap().balance, 1_100);
        // Historical unattested weight still present on the finalized appeal.
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .get(&v1)
            .unwrap()
            .ballot_signature
            .is_none());
    }

    #[test]
    fn phase20_submit_snapshots_w300_and_frozen_after_restake() {
        // Pin 100/100/100 → Submit stores W=300. After Submit, inflate one resolver's
        // stake so live W=900 (two×100 would fail live ⌈2×900/3⌉) but still finalize
        // against frozen ⌈2×300/3⌉=200.
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([90u8; 32]);
        let key1 = SigningKey::from_bytes(&[91u8; 32]);
        let key2 = SigningKey::from_bytes(&[92u8; 32]);
        let key3 = SigningKey::from_bytes(&[93u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId(key3.verifying_key().to_bytes());
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                200,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));

        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 200,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        let appeal = state.slash_appeals().get_appeal(1).unwrap();
        assert_eq!(appeal.electorate_w_snapshot, 300);
        assert_ne!(appeal.pin_set_commitment, [0u8; 32]);

        // Inflate v3 after Submit — live W would be 900; frozen snapshot stays 300.
        // Also unbond is covered: live restake must not change the denominator.
        state.get_mut(&v3).unwrap().stake = 700;
        assert!(!boing_primitives::phase20_resolve_threshold_met(200, 900));
        assert!(boing_primitives::phase20_resolve_threshold_met(200, 300));

        let sig1 = sign_slash_appeal_resolve_ballot(chain_id, 1, 200, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig1,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(!state.slash_appeals().is_reversed(200));

        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 200, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(200));
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .electorate_w_snapshot,
            300
        );
    }

    #[test]
    fn phase20_pin_set_change_rejects_resolve() {
        let provider = AccountId([94u8; 32]);
        let validator = AccountId([95u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                201,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(None);
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 201,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .electorate_w_snapshot,
            1
        );
        // Pin set changed vs Submit unpinned commitment → reject.
        state.set_slash_appeal_resolvers(Some(vec![validator]));
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: validator,
                    payload: TransactionPayload::ResolveSlashAppeal {
                        appeal_id: 1,
                        approved: true,
                    },
                    access_list: AccessList::new(vec![validator], vec![validator]),
                },
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(err.to_string().contains("pin set changed"), "got {err}");
    }

    #[test]
    fn phase20_unpinned_submit_resolve_one_shot() {
        let provider = AccountId([96u8; 32]);
        let validator = AccountId([97u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                202,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(None);
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 202,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .electorate_w_snapshot,
            1
        );
        // Unpinned resolve: any consensus validator (validator set membership).
        // With no pin set, sender_may_resolve typically allows bonded validators.
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: validator,
                payload: TransactionPayload::ResolveSlashAppeal {
                    appeal_id: 1,
                    approved: true,
                },
                access_list: AccessList::new(vec![validator], vec![validator]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(202));
    }

    #[test]
    fn phase20_w0_at_submit_stays_pending() {
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([98u8; 32]);
        let key1 = SigningKey::from_bytes(&[99u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId([100u8; 32]);
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 0, 0); // zero stake
        fund(&mut state, v2, 1_000_000, 0, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                203,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                1_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 203,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .electorate_w_snapshot,
            0
        );
        // Rebond after Submit must NOT rewrite snapshot — still Pending at W=0.
        state.get_mut(&v1).unwrap().stake = 1000;
        let sig = sign_slash_appeal_resolve_ballot(chain_id, 1, 203, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(3),
        )
        .unwrap();
        assert!(!state.slash_appeals().is_reversed(203));
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Pending
        );
    }

    #[test]
    fn phase21_submit_stores_resolve_deadline_h_plus_1000() {
        let provider = AccountId([110u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                210,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                5_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(None);
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 210,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(50),
        )
        .unwrap();
        let appeal = state.slash_appeals().get_appeal(1).unwrap();
        assert_eq!(
            appeal.resolve_deadline,
            boing_primitives::phase21_resolve_deadline(50)
        );
        assert_eq!(appeal.resolve_deadline, 1050);
    }

    #[test]
    fn phase21_late_resolve_expires_and_rejects() {
        let provider = AccountId([111u8; 32]);
        let validator = AccountId([112u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, validator, 1_000_000, 1_000, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                211,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                5_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(None);
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 211,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(10),
        )
        .unwrap();
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .resolve_deadline,
            1010
        );
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: validator,
                    payload: TransactionPayload::ResolveSlashAppeal {
                        appeal_id: 1,
                        approved: true,
                    },
                    access_list: AccessList::new(vec![validator], vec![validator]),
                },
                &mut state,
                ctx(1011),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("resolve window closed"),
            "got {err}"
        );
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Expired
        );
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .is_empty());
        assert!(!state.slash_appeals().is_reversed(211));
    }

    #[test]
    fn phase21_housekeeping_expires_stuck_pending() {
        let provider = AccountId([113u8; 32]);
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                212,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                5_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(None);
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 212,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(5),
        )
        .unwrap();
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Pending
        );
        apply_media_blob_block_housekeeping(&mut state, 1006).unwrap();
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Expired
        );
        assert!(!state.slash_appeals().is_reversed(212));
    }

    #[test]
    fn phase21_frozen_w_still_works_before_deadline() {
        // Phase 20 frozen W + Phase 19 multi-pin attested still finalize before deadline.
        use boing_primitives::sign_slash_appeal_resolve_ballot;
        use ed25519_dalek::SigningKey;

        let provider = AccountId([114u8; 32]);
        let key1 = SigningKey::from_bytes(&[115u8; 32]);
        let key2 = SigningKey::from_bytes(&[116u8; 32]);
        let key3 = SigningKey::from_bytes(&[117u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId(key3.verifying_key().to_bytes());
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                213,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                5_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 213,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .electorate_w_snapshot,
            300
        );
        assert_eq!(
            state
                .slash_appeals()
                .get_appeal(1)
                .unwrap()
                .resolve_deadline,
            1002
        );
        // Unattested 31 still rejected for multi-pin (Phase 19).
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: v1,
                    payload: TransactionPayload::ResolveSlashAppeal {
                        appeal_id: 1,
                        approved: true,
                    },
                    access_list: AccessList::new(vec![v1], vec![v1]),
                },
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("ResolveSlashAppealAttested"),
            "got {err}"
        );
        let sig1 = sign_slash_appeal_resolve_ballot(chain_id, 1, 213, true, &key1);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig1,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        let sig2 = sign_slash_appeal_resolve_ballot(chain_id, 1, 213, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig2,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(5),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(213));
        assert_eq!(
            state.slash_appeals().get_appeal(1).unwrap().status,
            boing_state::ConsensusAppealStatus::Approved
        );
    }

    #[test]
    fn phase22_v2_cast_ok_wrong_pin_rejected_v1_dual_ok() {
        use boing_primitives::{
            sign_slash_appeal_resolve_ballot_v1, sign_slash_appeal_resolve_ballot_v2,
        };
        use ed25519_dalek::SigningKey;

        let provider = AccountId([120u8; 32]);
        let key1 = SigningKey::from_bytes(&[121u8; 32]);
        let key2 = SigningKey::from_bytes(&[122u8; 32]);
        let key3 = SigningKey::from_bytes(&[123u8; 32]);
        let v1 = AccountId(key1.verifying_key().to_bytes());
        let v2 = AccountId(key2.verifying_key().to_bytes());
        let v3 = AccountId(key3.verifying_key().to_bytes());
        let chain_id = 6913u64;
        let mut state = StateStore::new();
        fund(&mut state, provider, 100, 0, 0);
        fund(&mut state, v1, 1_000_000, 100, 0);
        fund(&mut state, v2, 1_000_000, 100, 0);
        fund(&mut state, v3, 1_000_000, 100, 0);
        fund(&mut state, boing_tokenomics::FEE_BURN_SINK, 1_000, 0, 0);
        state
            .slash_appeals_mut()
            .record_slash_with_id(
                220,
                provider,
                1_000,
                ConsensusSlashReason::BlobFailedServe,
                1,
                5_000,
            )
            .unwrap();
        state.set_slash_appeal_resolvers(Some(vec![v1, v2, v3]));
        let mut vm = Vm::new();
        vm.set_media_blobs_from(Some(0));
        vm.set_registration_proof_rule(Some(chain_id), 0);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: provider,
                payload: TransactionPayload::SubmitSlashAppeal {
                    slash_id: 220,
                    evidence: vec![],
                },
                access_list: AccessList::new(vec![provider], vec![provider]),
            },
            &mut state,
            ctx(2),
        )
        .unwrap();
        let pin = state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .pin_set_commitment;

        // Wrong pin bind (V2 over different commitment) → reject.
        let wrong_pin = phase20_pin_set_commitment(&[AccountId([9u8; 32])]);
        assert_ne!(wrong_pin, pin);
        let bad = sign_slash_appeal_resolve_ballot_v2(chain_id, 1, 220, true, &key1, &wrong_pin);
        let err = vm
            .execute_with_context(
                &Transaction {
                    nonce: 0,
                    sender: v1,
                    payload: TransactionPayload::ResolveSlashAppealAttested {
                        appeal_id: 1,
                        approved: true,
                        ballot_signature: bad,
                    },
                    access_list: AccessList::new(vec![v1], vec![v1]),
                },
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("invalid resolve ballot"),
            "got {err}"
        );

        // V2 cast with correct pin → ok.
        let sig_v2 = sign_slash_appeal_resolve_ballot_v2(chain_id, 1, 220, true, &key1, &pin);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v1,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig_v2,
                },
                access_list: AccessList::new(vec![v1], vec![v1]),
            },
            &mut state,
            ctx(4),
        )
        .unwrap();
        assert!(state
            .slash_appeals()
            .get_appeal(1)
            .unwrap()
            .votes
            .get(&v1)
            .unwrap()
            .ballot_signature
            .is_some());

        // Historical V1 still dual-verifies for mid-upgrade cast.
        let sig_v1 = sign_slash_appeal_resolve_ballot_v1(chain_id, 1, 220, true, &key2);
        vm.execute_with_context(
            &Transaction {
                nonce: 0,
                sender: v2,
                payload: TransactionPayload::ResolveSlashAppealAttested {
                    appeal_id: 1,
                    approved: true,
                    ballot_signature: sig_v1,
                },
                access_list: AccessList::new(vec![v2], vec![v2]),
            },
            &mut state,
            ctx(5),
        )
        .unwrap();
        assert!(state.slash_appeals().is_reversed(220));
    }
}

#[cfg(test)]
mod governance_consensus_tx_tests {
    use super::*;
    use boing_primitives::{AccessList, Account, AccountId, AccountState, Transaction};
    use boing_state::StateStore;
    use std::time::{Duration, UNIX_EPOCH};

    fn funded(state: &mut StateStore, id: AccountId, stake: u128) {
        state.insert(Account {
            id,
            state: AccountState {
                balance: 1_000_000,
                nonce: 0,
                stake,
                pending_unbond: 0,
                unbond_unlock_height: 0,
            },
        });
    }

    fn tx(sender: AccountId, nonce: u64, payload: TransactionPayload) -> Transaction {
        Transaction {
            nonce,
            sender,
            payload,
            access_list: AccessList::default(),
        }
    }

    #[test]
    fn reject_below_activation() {
        let mut vm = Vm::new();
        vm.set_governance_consensus_from(Some(100));
        let mut state = StateStore::new();
        let sender = AccountId([1u8; 32]);
        funded(&mut state, sender, 10);
        let t = tx(
            sender,
            0,
            TransactionPayload::GovernancePropose {
                target_key: "network_fee_config".into(),
                target_value: br#"{"ok":true}"#.to_vec(),
            },
        );
        let err = vm
            .execute_with_context(
                &t,
                &mut state,
                VmExecutionContext {
                    block_height: 99,
                    block_timestamp: 1,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("activate at height 100"));
    }

    #[test]
    fn propose_vote_cooling_commits_registry() {
        let mut vm = Vm::new();
        vm.set_governance_consensus_from(Some(1));
        let mut state = StateStore::new();
        let a = AccountId([0x11; 32]);
        let b = AccountId([0x22; 32]);
        funded(&mut state, a, 70);
        funded(&mut state, b, 30);
        let root0 = state.state_root();

        let propose = tx(
            a,
            0,
            TransactionPayload::GovernancePropose {
                target_key: "qa_registry".into(),
                target_value: b"{}".to_vec(),
            },
        );
        let r = vm
            .execute_with_context(
                &propose,
                &mut state,
                VmExecutionContext {
                    block_height: 1,
                    block_timestamp: 10,
                    ..Default::default()
                },
            )
            .unwrap();
        let id = u64::from_le_bytes(r.return_data[..8].try_into().unwrap());
        assert_eq!(id, 1);
        assert!(!state.governance().is_empty());
        let root1 = state.state_root();
        assert_ne!(root0, root1);

        vm.execute_with_context(
            &tx(
                a,
                1,
                TransactionPayload::GovernanceVote {
                    proposal_id: id,
                    approve: true,
                },
            ),
            &mut state,
            VmExecutionContext {
                block_height: 2,
                block_timestamp: 11,
                ..Default::default()
            },
        )
        .unwrap();
        vm.execute_with_context(
            &tx(
                b,
                0,
                TransactionPayload::GovernanceVote {
                    proposal_id: id,
                    approve: false,
                },
            ),
            &mut state,
            VmExecutionContext {
                block_height: 2,
                block_timestamp: 11,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(state.governance().engine().quorum_met(id).unwrap());

        vm.execute_with_context(
            &tx(
                a,
                2,
                TransactionPayload::GovernanceAdvanceCooling { proposal_id: id },
            ),
            &mut state,
            VmExecutionContext {
                block_height: 3,
                // After the minimum voting period.
                block_timestamp: 10 + boing_governance::CONSENSUS_MIN_VOTING_PERIOD.as_secs(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            state.governance().engine().get(id).unwrap().phase,
            boing_governance::ProposalPhase::Cooling
        );
        let _ = UNIX_EPOCH + Duration::from_secs(12);
        assert_ne!(root1, state.state_root());
    }

    /// Cooling waits for the minimum voting period, and a small staker alone can't move a proposal
    /// to cooling: cast stake must be at least a third of all bonded stake. Once the big staker
    /// votes too, it advances.
    #[test]
    fn governance_cooling_needs_turnout() {
        let mut vm = Vm::new();
        vm.set_governance_consensus_from(Some(0));
        let mut state = StateStore::new();
        let small = AccountId([0x11; 32]);
        let big = AccountId([0x22; 32]);
        funded(&mut state, small, 10);
        funded(&mut state, big, 90);
        let ctx = |h: u64| VmExecutionContext {
            block_height: h,
            // Blocks two days apart: the voting period (3 days) has passed by height 3.
            block_timestamp: 10 + h * 2 * 86_400,
            ..Default::default()
        };
        let r = vm
            .execute_with_context(
                &tx(
                    small,
                    0,
                    TransactionPayload::GovernancePropose {
                        target_key: "network_fee_config".into(),
                        target_value: b"{}".to_vec(),
                    },
                ),
                &mut state,
                ctx(1),
            )
            .unwrap();
        let id = u64::from_le_bytes(r.return_data[..8].try_into().unwrap());
        vm.execute_with_context(
            &tx(
                small,
                1,
                TransactionPayload::GovernanceVote {
                    proposal_id: id,
                    approve: true,
                },
            ),
            &mut state,
            ctx(2),
        )
        .unwrap();
        // Two days after the proposal: votes are still open, so cooling can't start.
        let err = vm
            .execute_with_context(
                &tx(
                    small,
                    2,
                    TransactionPayload::GovernanceAdvanceCooling { proposal_id: id },
                ),
                &mut state,
                ctx(2),
            )
            .unwrap_err();
        assert!(err.to_string().contains("voting period"), "{err}");
        let err = vm
            .execute_with_context(
                &tx(
                    small,
                    2,
                    TransactionPayload::GovernanceAdvanceCooling { proposal_id: id },
                ),
                &mut state,
                ctx(3),
            )
            .unwrap_err();
        assert!(err.to_string().contains("turnout"), "{err}");
        // A failed attempt after the stake scan still pays for walking every account.
        let (r, failed) = vm.execute_with_context_metered_limit(
            &tx(
                small,
                2,
                TransactionPayload::GovernanceAdvanceCooling { proposal_id: id },
            ),
            &mut state,
            ctx(3),
            0,
        );
        assert!(r.is_err());
        let accounts = state.compute_native_aggregates().account_count;
        assert_eq!(
            failed,
            GAS_PER_TRANSFER + accounts * GAS_PER_GOVERNANCE_ACCOUNT_SCANNED
        );
        vm.execute_with_context(
            &tx(
                big,
                0,
                TransactionPayload::GovernanceVote {
                    proposal_id: id,
                    approve: true,
                },
            ),
            &mut state,
            ctx(4),
        )
        .unwrap();
        vm.execute_with_context(
            &tx(
                small,
                2,
                TransactionPayload::GovernanceAdvanceCooling { proposal_id: id },
            ),
            &mut state,
            ctx(5),
        )
        .unwrap();
        assert_eq!(
            state.governance().engine().get(id).unwrap().phase,
            boing_governance::ProposalPhase::Cooling
        );
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;
    use boing_primitives::{
        bridge_burn_signable_hash, bridge_escrow_account, bridge_fee_split, AccessList, Account,
        BridgeAttestation, BridgeAttestationEvidence, BASE_MAINNET_CHAIN_ID, BASE_SEPOLIA_CHAIN_ID,
    };
    use ed25519_dalek::SigningKey;

    const USER: AccountId = AccountId([0x11; 32]);
    const RECIPIENT: AccountId = AccountId([0x22; 32]);

    fn ctx(h: u64) -> VmExecutionContext {
        VmExecutionContext {
            block_height: h,
            block_timestamp: 0,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        }
    }

    fn validator() -> SigningKey {
        SigningKey::from_bytes(&[5u8; 32])
    }

    /// One validator holding all stake, a funded user, and `locked` BOING already in escrow.
    fn setup(locked: u128) -> StateStore {
        let mut st = StateStore::new();
        let v = AccountId(validator().verifying_key().to_bytes());
        for (id, balance, stake) in [(USER, 1_000_000u128, 0u128), (v, 0, 1_000)] {
            st.insert(Account {
                id,
                state: AccountState {
                    balance,
                    stake,
                    ..Default::default()
                },
            });
        }
        // The block producer / validator pins the consensus set before executing a block.
        st.set_slash_appeal_resolvers(Some(vec![v]));
        st.insert(Account {
            id: bridge_escrow_account(),
            state: AccountState {
                balance: locked,
                ..Default::default()
            },
        });
        st
    }

    fn vm(chain: Option<u64>) -> Vm {
        let mut vm = Vm::new();
        vm.set_bridge(Some(1), chain);
        vm
    }

    fn lock(nonce: u64, dest_chain_id: u64) -> Transaction {
        Transaction {
            nonce,
            sender: USER,
            payload: TransactionPayload::BridgeLockToBase {
                amount: 10_000,
                dest_chain_id,
                dest_recipient: [0xab; 20],
            },
            access_list: AccessList::new(vec![USER], vec![USER]),
        }
    }

    /// A claim whose evidence is signed by the (sole) validator for `signed_for_chain`.
    fn claim(nonce: u64, signed_for_chain: u64, source_chain_id: u64) -> Transaction {
        let burn_id = [0x33; 32];
        let digest = bridge_burn_signable_hash(
            signed_for_chain,
            source_chain_id,
            &burn_id,
            1,
            &RECIPIENT,
            500,
        );
        Transaction {
            nonce,
            sender: USER,
            payload: TransactionPayload::BridgeClaimFromBase {
                amount: 500,
                source_chain_id,
                burn_id,
                burn_nonce: 1,
                recipient: RECIPIENT,
                evidence: BridgeAttestationEvidence {
                    digest,
                    attestations: vec![BridgeAttestation::sign(&digest, &validator())],
                },
            },
            access_list: AccessList::new(vec![USER], vec![USER]),
        }
    }

    #[test]
    fn lock_only_to_the_paired_base_chain() {
        let mut st = setup(0);
        let testnet = vm(Some(6913));
        assert!(testnet
            .execute_with_context(&lock(0, BASE_MAINNET_CHAIN_ID), &mut st, ctx(5))
            .is_err());
        testnet
            .execute_with_context(&lock(0, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .unwrap();
        let (net, _) = bridge_fee_split(10_000);
        assert_eq!(st.get(&bridge_escrow_account()).unwrap().balance, net);

        let mainnet = vm(Some(6914));
        assert!(mainnet
            .execute_with_context(&lock(1, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .is_err());
        mainnet
            .execute_with_context(&lock(1, BASE_MAINNET_CHAIN_ID), &mut st, ctx(5))
            .unwrap();
    }

    #[test]
    fn bridge_without_chain_id_rejects_everything() {
        let mut st = setup(1_000);
        let off = vm(None);
        assert!(off
            .execute_with_context(&lock(0, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .is_err());
        assert!(off
            .execute_with_context(&claim(0, 6913, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .is_err());
    }

    #[test]
    fn claim_is_bound_to_the_boing_chain_and_paired_base_chain() {
        // Testnet claim pays out once.
        let mut st = setup(1_000);
        let testnet = vm(Some(6913));
        testnet
            .execute_with_context(&claim(0, 6913, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, 500);
        assert!(
            testnet
                .execute_with_context(&claim(1, 6913, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
                .is_err(),
            "claim consumed"
        );

        // The same validator's testnet (Base Sepolia) attestation can't unlock mainnet escrow:
        // Base Sepolia is not mainnet's paired chain, and the digest names chain 6913.
        let mut main_st = setup(1_000);
        let mainnet = vm(Some(6914));
        assert!(mainnet
            .execute_with_context(&claim(0, 6913, BASE_SEPOLIA_CHAIN_ID), &mut main_st, ctx(5))
            .is_err());
        assert!(
            mainnet
                .execute_with_context(&claim(0, 6913, BASE_MAINNET_CHAIN_ID), &mut main_st, ctx(5))
                .is_err(),
            "digest signed for another Boing chain"
        );
        assert!(main_st.get(&RECIPIENT).is_none());
        mainnet
            .execute_with_context(&claim(0, 6914, BASE_MAINNET_CHAIN_ID), &mut main_st, ctx(5))
            .unwrap();
        assert_eq!(main_st.get(&RECIPIENT).unwrap().balance, 500);
    }

    /// A claim for `amount` 500 signed by each of `keys`.
    fn claim_signed_by(nonce: u64, keys: &[&ed25519_dalek::SigningKey]) -> Transaction {
        let mut tx = claim(nonce, 6913, BASE_SEPOLIA_CHAIN_ID);
        if let TransactionPayload::BridgeClaimFromBase { evidence, .. } = &mut tx.payload {
            evidence.attestations = keys
                .iter()
                .map(|k| BridgeAttestation::sign(&evidence.digest, k))
                .collect();
        }
        tx
    }

    #[test]
    fn claim_quorum_is_the_validator_set_not_bonded_stake() {
        // A non-validator who bonded far more than 2/3 of all stake can't sign claims.
        let whale = ed25519_dalek::SigningKey::from_bytes(&[0x77; 32]);
        let mut st = setup(1_000);
        st.insert(Account {
            id: AccountId(whale.verifying_key().to_bytes()),
            state: AccountState {
                stake: 1_000_000,
                ..Default::default()
            },
        });
        let testnet = vm(Some(6913));
        assert!(testnet
            .execute_with_context(&claim_signed_by(0, &[&whale]), &mut st, ctx(5))
            .is_err());
        assert!(st.get(&RECIPIENT).is_none());

        // A zero-bond anchor validator (testnet today) can: it is the whole consensus set.
        let mut st = setup(1_000);
        let v = AccountId(validator().verifying_key().to_bytes());
        st.get_mut(&v).unwrap().stake = 0;
        testnet
            .execute_with_context(&claim(0, 6913, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, 500);
    }

    #[test]
    fn claim_needs_two_thirds_of_validators() {
        let k2 = ed25519_dalek::SigningKey::from_bytes(&[0x52; 32]);
        let k3 = ed25519_dalek::SigningKey::from_bytes(&[0x53; 32]);
        let v1 = validator();
        let set = vec![
            AccountId(v1.verifying_key().to_bytes()),
            AccountId(k2.verifying_key().to_bytes()),
            AccountId(k3.verifying_key().to_bytes()),
        ];
        let testnet = vm(Some(6913));

        let mut st = setup(1_000);
        st.set_slash_appeal_resolvers(Some(set.clone()));
        assert!(testnet
            .execute_with_context(&claim_signed_by(0, &[&v1]), &mut st, ctx(5))
            .is_err());
        assert!(
            testnet
                .execute_with_context(&claim_signed_by(0, &[&v1, &v1]), &mut st, ctx(5))
                .is_err(),
            "duplicate attester"
        );
        testnet
            .execute_with_context(&claim_signed_by(0, &[&k2, &k3]), &mut st, ctx(5))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, 500);
    }

    #[test]
    fn open_validators_cannot_outvote_the_anchor_on_claims() {
        // Testnet shape: one anchor plus permissionless open-validator seats. Two open validators
        // are 2 of 3 of the set, but only the anchor decides blocks, so only it may sign claims.
        let o1 = ed25519_dalek::SigningKey::from_bytes(&[0x61; 32]);
        let o2 = ed25519_dalek::SigningKey::from_bytes(&[0x62; 32]);
        let anchor = AccountId(validator().verifying_key().to_bytes());
        let set = vec![
            anchor,
            AccountId(o1.verifying_key().to_bytes()),
            AccountId(o2.verifying_key().to_bytes()),
        ];
        let testnet = vm(Some(6913));
        let with_anchor_mode = || {
            let mut st = setup(1_000);
            st.set_slash_appeal_resolvers(Some(set.clone()));
            st.set_open_validator_params(Some(boing_state::OpenValidatorParams {
                anchors: vec![anchor],
                ..Default::default()
            }));
            st
        };

        let mut st = with_anchor_mode();
        assert!(testnet
            .execute_with_context(&claim_signed_by(0, &[&o1, &o2]), &mut st, ctx(5))
            .is_err());
        assert!(st.get(&RECIPIENT).is_none());

        let mut st = with_anchor_mode();
        testnet
            .execute_with_context(&claim_signed_by(0, &[&validator()]), &mut st, ctx(5))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, 500);
    }

    #[test]
    fn claim_electorate_follows_the_anchor_rotation() {
        // Testnet rotates its anchor at a pinned height. Before it only the old anchor may sign a
        // claim; from it only the new one, as with block commits (both stay in the pinned set).
        let new_key = ed25519_dalek::SigningKey::from_bytes(&[0x71; 32]);
        let old = AccountId(validator().verifying_key().to_bytes());
        let new = AccountId(new_key.verifying_key().to_bytes());
        let testnet = vm(Some(6913));
        let at = |h: u64, key: &ed25519_dalek::SigningKey| {
            let mut st = setup(1_000);
            st.set_slash_appeal_resolvers(Some(vec![old, new]));
            st.set_open_validator_params(Some(boing_state::OpenValidatorParams {
                anchors: vec![old],
                anchor_rotation: Some(boing_state::AnchorRotation {
                    from_height: 10,
                    anchors: vec![new],
                }),
                ..Default::default()
            }));
            testnet.execute_with_context(&claim_signed_by(0, &[key]), &mut st, ctx(h))
        };
        assert!(at(9, &validator()).is_ok());
        assert!(at(9, &new_key).is_err());
        assert!(at(10, &new_key).is_ok());
        assert!(at(10, &validator()).is_err());
    }

    #[test]
    fn claim_without_a_pinned_validator_set_is_rejected() {
        let mut st = setup(1_000);
        st.set_slash_appeal_resolvers(None);
        assert!(vm(Some(6913))
            .execute_with_context(&claim(0, 6913, BASE_SEPOLIA_CHAIN_ID), &mut st, ctx(5))
            .is_err());
    }

    const BOING: u128 = boing_primitives::BASE_UNITS_PER_BOING;

    fn ctx_at(h: u64, ts: u64) -> VmExecutionContext {
        VmExecutionContext {
            block_timestamp: ts,
            ..ctx(h)
        }
    }

    /// A testnet claim of `amount` for burn nonce `burn_nonce`, signed by `key`.
    fn claim_of(nonce: u64, burn_nonce: u64, amount: u128, key: &SigningKey) -> Transaction {
        let burn_id = [0x44; 32];
        let digest = bridge_burn_signable_hash(
            6913,
            BASE_SEPOLIA_CHAIN_ID,
            &burn_id,
            burn_nonce,
            &RECIPIENT,
            amount,
        );
        Transaction {
            nonce,
            sender: USER,
            payload: TransactionPayload::BridgeClaimFromBase {
                amount,
                source_chain_id: BASE_SEPOLIA_CHAIN_ID,
                burn_id,
                burn_nonce,
                recipient: RECIPIENT,
                evidence: BridgeAttestationEvidence {
                    digest,
                    attestations: vec![BridgeAttestation::sign(&digest, key)],
                },
            },
            access_list: AccessList::new(vec![USER], vec![USER]),
        }
    }

    #[test]
    fn claims_are_capped_per_claim_and_per_day() {
        let caps = boing_primitives::bridge_claim_caps(6913);
        assert_eq!(caps.per_claim, 10_000 * BOING);
        assert_eq!(caps.per_day, 50_000 * BOING);
        let mut st = setup(1_000_000 * BOING);
        let testnet = vm(Some(6913));
        let day0 = 1_800_000_000u64 - 1_800_000_000 % 86_400;
        let v = validator();

        let err = testnet
            .execute_with_context(
                &claim_of(0, 1, caps.per_claim + 1, &v),
                &mut st,
                ctx_at(5, day0),
            )
            .unwrap_err();
        assert!(err.to_string().contains("per-claim limit"), "{err}");

        // Five full-size claims fill the day, at any time of that UTC day.
        for i in 0..5u64 {
            testnet
                .execute_with_context(
                    &claim_of(i, 10 + i, caps.per_claim, &v),
                    &mut st,
                    ctx_at(5, day0 + i * 10_000),
                )
                .unwrap();
        }
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, caps.per_day);
        let err = testnet
            .execute_with_context(&claim_of(5, 20, 1, &v), &mut st, ctx_at(5, day0 + 86_399))
            .unwrap_err();
        assert!(err.to_string().contains("today's limit"), "{err}");
        assert_eq!(
            st.get(&USER).unwrap().nonce,
            5,
            "refused claim changes nothing"
        );

        // The next UTC day starts a fresh window.
        testnet
            .execute_with_context(&claim_of(5, 20, 1, &v), &mut st, ctx_at(5, day0 + 86_400))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, caps.per_day + 1);
    }

    fn set_attestor(nonce: u64, attestor: AccountId) -> Transaction {
        let v = AccountId(validator().verifying_key().to_bytes());
        Transaction {
            nonce,
            sender: v,
            payload: TransactionPayload::BridgeSetAttestor { attestor },
            access_list: AccessList::new(vec![v], vec![v]),
        }
    }

    #[test]
    fn a_registered_attestor_key_replaces_the_consensus_key_for_claims() {
        let mut st = setup(1_000_000 * BOING);
        let testnet = vm(Some(6913));
        let v = validator();
        let v_id = AccountId(v.verifying_key().to_bytes());
        let attestor = SigningKey::from_bytes(&[0x99; 32]);
        let a_id = AccountId(attestor.verifying_key().to_bytes());

        // Before activation, and with keys that could never sign, registration fails.
        assert!(vm(Some(6913))
            .execute_with_context(&set_attestor(0, a_id), &mut st, ctx(0))
            .is_err());
        for bad in [AccountId([0; 32]), bridge_escrow_account()] {
            assert!(testnet
                .execute_with_context(&set_attestor(0, bad), &mut st, ctx(5))
                .is_err());
        }
        assert_eq!(bridge_attestor_of(&st, &v_id), v_id);

        testnet
            .execute_with_context(&set_attestor(0, a_id), &mut st, ctx(5))
            .unwrap();
        assert_eq!(bridge_attestor_of(&st, &v_id), a_id);

        // The consensus key no longer counts; the attestor key does.
        assert!(testnet
            .execute_with_context(&claim_of(0, 1, 7, &v), &mut st, ctx(5))
            .is_err());
        testnet
            .execute_with_context(&claim_of(0, 1, 7, &attestor), &mut st, ctx(5))
            .unwrap();
        assert_eq!(st.get(&RECIPIENT).unwrap().balance, 7);

        // Registering the validator's own id goes back to the default.
        testnet
            .execute_with_context(&set_attestor(1, v_id), &mut st, ctx(5))
            .unwrap();
        assert_eq!(bridge_attestor_of(&st, &v_id), v_id);
        assert!(testnet
            .execute_with_context(&claim_of(1, 2, 7, &attestor), &mut st, ctx(5))
            .is_err());
        testnet
            .execute_with_context(&claim_of(1, 2, 7, &v), &mut st, ctx(5))
            .unwrap();
    }

    #[test]
    fn an_attestor_key_shared_by_two_validators_counts_once() {
        // Validators V and W both register K: K's one signature is one vote of two, short of
        // the 2-of-2 quorum.
        let w = SigningKey::from_bytes(&[6u8; 32]);
        let w_id = AccountId(w.verifying_key().to_bytes());
        let v_id = AccountId(validator().verifying_key().to_bytes());
        let mut st = setup(1_000_000 * BOING);
        st.insert(Account {
            id: w_id,
            state: AccountState::default(),
        });
        st.set_slash_appeal_resolvers(Some(vec![v_id, w_id]));
        let testnet = vm(Some(6913));
        let k = SigningKey::from_bytes(&[0x98; 32]);
        let k_id = AccountId(k.verifying_key().to_bytes());
        testnet
            .execute_with_context(&set_attestor(0, k_id), &mut st, ctx(5))
            .unwrap();
        let mut by_w = set_attestor(0, k_id);
        by_w.sender = w_id;
        testnet
            .execute_with_context(&by_w, &mut st, ctx(5))
            .unwrap();
        assert!(testnet
            .execute_with_context(&claim_of(0, 1, 7, &k), &mut st, ctx(5))
            .is_err());
    }
}
