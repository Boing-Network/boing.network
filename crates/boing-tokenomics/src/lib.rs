//! BOING Tokenomics — Sustainable Value Design
//!
//! Parameters for supply, emission, fees, and incentives.
//! See BOING-BLOCKCHAIN-DESIGN-PLAN.md for full design.

pub mod dapp_incentives;
pub mod fee_policy;
pub mod reward_pool;

pub use fee_policy::{
    network_fee_policy_from_json, NetworkFeePolicy, GOVERNANCE_NETWORK_FEE_CONFIG_KEY,
    MICRO_FEE_EXECUTION_GAS_BPS,
};

use boing_primitives::{Account, AccountId, AccountState, TransactionPayload};
pub use boing_primitives::{Denomination, BASE_UNITS_PER_BOING, BOING_DECIMALS};
use boing_state::StateStore;
pub use reward_pool::{
    apply_reward_pool_block, reward_pool_payouts, reward_pool_settlement,
    reward_pool_settlement_count, reward_pool_status, staking_reward_pool_account,
    RewardPoolPayout, RewardPoolRule, RewardPoolSettlement, RewardPoolStatus,
};

/// Genesis / initial supply (1 billion BOING).
///
/// **Locked (BN-155):** this is the **initial** supply at genesis only — **not** a hard ceiling.
/// Supply is **uncapped** afterward; block emissions continue under the declining schedule + floor
/// and are **not** clamped against this constant.
pub const INITIAL_SUPPLY: u128 = 1_000_000_000;

/// Historical name for [`INITIAL_SUPPLY`]. Prefer [`INITIAL_SUPPLY`]; this is **not** a minting ceiling.
pub const MAX_SUPPLY: u128 = INITIAL_SUPPLY;

/// [`INITIAL_SUPPLY`] in the ledger unit `denom`.
#[inline]
pub fn initial_supply_in(denom: Denomination) -> u128 {
    match denom {
        Denomination::WholeBoing => INITIAL_SUPPLY,
        Denomination::BaseUnits => INITIAL_SUPPLY.saturating_mul(BASE_UNITS_PER_BOING),
    }
}

/// Historical alias for [`initial_supply_in`]. Prefer [`initial_supply_in`].
#[inline]
pub fn max_supply_in(denom: Denomination) -> u128 {
    initial_supply_in(denom)
}

/// Target block time in seconds.
pub const BLOCK_TIME_SECS: u64 = 2;

/// Canonical 32-byte hex of [`PROTOCOL_TREASURY`] (`TREASURY` ASCII prefix + 0x01).
pub const PROTOCOL_TREASURY_HEX: &str =
    "5452454153555259000000000000000000000000000000000000000000000001";

/// Default fee split when no [`NetworkFeePolicy`] is supplied: 100% to treasury.
/// Runtime governance overrides these via [`NetworkFeePolicy`].
pub const FEE_VALIDATORS_BPS: u16 = 0;
/// Fee split: share to treasury (basis points). Default **100%**.
pub const FEE_TREASURY_BPS: u16 = 10_000;
/// Fee split: share to burn (basis points). Default **0%**.
pub const FEE_BURN_BPS: u16 = 0;

/// Share of the *emission formula* minted to the round proposer (independent of tx-fee split).
/// Kept at 70% of the year-N emission so changing fee BPS does not zero mining rewards.
pub const BLOCK_EMISSION_PROPOSER_BPS: u16 = 7_000;

/// Historical gas price (whole-BOING ledger, testnet before its migration height): BOING per
/// [`GAS_UNITS_PER_BOING`] gas, rounded up, so any tx paid at least 1 BOING.
pub const GAS_PRICE: u128 = 1;

/// Gas price once the ledger is in base units: **10^12 base units per gas = 0.000001 BOING/gas**.
/// A 21,000-gas transfer at **full** schedule (`execution_gas_fee_bps = 10000`) costs **0.021 BOING**;
/// at the recommended micro fee ([`MICRO_FEE_EXECUTION_GAS_BPS`] = 100) it costs **0.00021 BOING**.
/// A ~380k-gas deploy is ~0.38 BOING full / ~0.0038 BOING micro. Fixed price + optional tip (no EIP-1559).
pub const GAS_PRICE_BASE_UNITS: u128 = 1_000_000_000_000;

/// Gas units that cost [`GAS_PRICE`] BOING (ceil). Matches `GAS_PER_TRANSFER` in
/// `boing-execution` so a simple transfer costs **1 BOING**.
pub const GAS_UNITS_PER_BOING: u64 = 21_000;

/// Protocol treasury AccountId (receives the treasury share of tx fees and pays QA voter rewards).
/// Distinct from the all-zero burn sink.
pub const PROTOCOL_TREASURY: AccountId = AccountId([
    0x54, 0x52, 0x45, 0x41, 0x53, 0x55, 0x52, 0x59, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 1,
]);

/// Fee-burn sink AccountId (`FEE_BURN_BPS` of tx fees land here).
///
/// **Fee burns stay here permanently** (not spent for protocol payouts). Slash / FailedServe
/// penalties use a **separate** per-slash escrow ([`slash_escrow_account`]) so fee burns cannot
/// under-fund approved restores. Pre-escrow rows may still reverse from this sink (legacy).
/// Distinct from the all-zero id so it does not collide with common test/dev accounts.
pub const FEE_BURN_SINK: AccountId = AccountId([
    b'B', b'U', b'R', b'N', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 1,
]);

/// Deterministic escrow account holding one consensus slash / FailedServe penalty until
/// approve-restore or permanent burn (reject / expire leaves the balance stranded as burned).
#[inline]
#[must_use]
pub fn slash_escrow_account(slash_id: u64) -> AccountId {
    let mut id = [0u8; 32];
    id[..5].copy_from_slice(b"SLASH");
    id[8..16].copy_from_slice(&slash_id.to_le_bytes());
    id[31] = 1;
    AccountId(id)
}

/// Error when an approved slash restore cannot cover the full recorded amount.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SlashRestoreError {
    #[error(
        "slash escrow underfunded for slash_id={slash_id}: need {needed}, have {available} (fail-closed)"
    )]
    InsufficientEscrow {
        slash_id: u64,
        needed: u128,
        available: u128,
    },
}

/// Emission decay factor per year. Year N emission = Year 1 * DECAY^(N-1).
pub const EMISSION_DECAY: f64 = 0.85;
/// Year 1 annual inflation (basis points, 800 = 8%).
pub const EMISSION_YEAR_1_BPS: u16 = 800;
/// Long-term inflation floor (basis points, 100 = 1%).
pub const EMISSION_FLOOR_BPS: u16 = 100;

/// Typical validator commission range (basis points).
pub const VALIDATOR_COMMISSION_MIN_BPS: u16 = 500; // 5%
pub const VALIDATOR_COMMISSION_MAX_BPS: u16 = 1_000; // 10%

/// Minimum active stake to enter the stake-derived validator set (BOING units).
pub const MIN_VALIDATOR_STAKE: u128 = 10_000;

/// Blocks after `Unbond` before `ClaimUnbond` may move funds back to balance.
pub const UNBONDING_DELAY_BLOCKS: u64 = 100;

/// Fraction of active stake burned on detected consensus equivocation (basis points).
pub const EQUIVOCATION_SLASH_BPS: u16 = 5_000; // 50%

/// Blocks after an equivocation slash during which an appeal may be submitted.
pub const EQUIVOCATION_APPEAL_WINDOW_BLOCKS: u64 = 1_000;

/// Consecutive missed quorum votes before a liveness slash (multi-validator only).
pub const LIVENESS_MISS_THRESHOLD: u32 = 3;

/// Fraction of active stake burned on liveness slash (basis points) — milder than equivocation.
pub const LIVENESS_SLASH_BPS: u16 = 1_000; // 10%

/// Stake burned by a consensus v2 liveness report (`ReportLivenessV2`; three timed-out views led
/// by the validator): 1%, decided 2026-12-12. Honest validators on a bad network also miss views,
/// so the burn starts small; the jail (stake set skips the validator) does the real work.
pub const LIVENESS_V2_SLASH_BPS: u16 = 100; // 1%

/// Blocks after a v2 liveness slash during which the stake-derived validator set skips the
/// validator (it keeps its remaining stake and rejoins at the first refresh after this).
pub const LIVENESS_V2_JAIL_BLOCKS: u64 = 1_000;

/// Appeal window for liveness slashes (same length as equivocation for the thin MVP).
pub const LIVENESS_APPEAL_WINDOW_BLOCKS: u64 = EQUIVOCATION_APPEAL_WINDOW_BLOCKS;

/// How long a non-leader waits for a proposal (with local pending txs) before counting a leader miss.
/// Default: 3× [`BLOCK_TIME_SECS`].
pub const LIVENESS_LEADER_TIMEOUT_SECS: u64 = BLOCK_TIME_SECS.saturating_mul(3);

/// Slashable bonded capital: active stake plus unbonding bucket.
///
/// `Unbond` moves stake into `pending_unbond` immediately. Equivocation (and any future
/// consensus-ordered liveness slash) must cover that bucket so validators cannot escape a
/// slash by unbonding before evidence executes.
#[inline]
fn slashable_stake(st: &boing_primitives::AccountState) -> u128 {
    st.stake.saturating_add(st.pending_unbond)
}

/// Debit `amount` from `stake` first, then `pending_unbond`.
fn debit_slashable(st: &mut boing_primitives::AccountState, amount: u128) {
    let from_stake = amount.min(st.stake);
    st.stake = st.stake.saturating_sub(from_stake);
    let from_pending = amount.saturating_sub(from_stake);
    st.pending_unbond = st.pending_unbond.saturating_sub(from_pending);
}

/// Slash bonded stake for consensus equivocation; amount is credited to
/// [`slash_escrow_account`] for `slash_id` (not [`FEE_BURN_SINK`]).
/// Covers **`stake + pending_unbond`** (unbond does not escape slash). Restores credit
/// `stake` via [`restore_equivocation_slash`].
/// Returns the amount slashed (0 if account missing or slashable balance is 0).
pub fn slash_equivocation_stake(
    state: &mut StateStore,
    validator: &AccountId,
    slash_id: u64,
) -> u128 {
    let amount = {
        let Some(st) = state.get_mut(validator) else {
            return 0;
        };
        let slashable = slashable_stake(st);
        if slashable == 0 {
            return 0;
        }
        let mut amount = slashable.saturating_mul(EQUIVOCATION_SLASH_BPS as u128) / 10_000;
        if amount == 0 {
            amount = 1u128.min(slashable);
        }
        debit_slashable(st, amount);
        amount
    };
    credit_account(state, slash_escrow_account(slash_id), amount);
    amount
}

/// Slash bonded stake for liveness failure; amount is credited to [`slash_escrow_account`].
/// Same slashable base as [`slash_equivocation_stake`]. Called from consensus-ordered
/// [`boing_primitives::TransactionPayload::ReportLiveness`] when the activation height is live.
pub fn slash_liveness_stake(state: &mut StateStore, validator: &AccountId, slash_id: u64) -> u128 {
    slash_liveness_stake_bps(state, validator, slash_id, LIVENESS_SLASH_BPS)
}

/// [`slash_liveness_stake`] at `bps` (v2 reports use [`LIVENESS_V2_SLASH_BPS`]).
pub fn slash_liveness_stake_bps(
    state: &mut StateStore,
    validator: &AccountId,
    slash_id: u64,
    bps: u16,
) -> u128 {
    let amount = {
        let Some(st) = state.get_mut(validator) else {
            return 0;
        };
        let slashable = slashable_stake(st);
        if slashable == 0 {
            return 0;
        }
        let mut amount = slashable.saturating_mul(u128::from(bps)) / 10_000;
        if amount == 0 {
            amount = 1u128.min(slashable);
        }
        debit_slashable(st, amount);
        amount
    };
    credit_account(state, slash_escrow_account(slash_id), amount);
    amount
}

/// Debit the full `amount` from per-slash escrow (or legacy [`FEE_BURN_SINK`] when escrow is empty).
/// Fail-closed: returns [`SlashRestoreError`] if funds are short — never partially restores.
fn debit_slash_restore_source(
    state: &mut StateStore,
    slash_id: u64,
    amount: u128,
) -> Result<(), SlashRestoreError> {
    if amount == 0 {
        return Ok(());
    }
    let escrow = slash_escrow_account(slash_id);
    let escrow_bal = state.get(&escrow).map(|s| s.balance).unwrap_or(0);
    if escrow_bal >= amount {
        if let Some(sink) = state.get_mut(&escrow) {
            sink.balance = sink.balance.saturating_sub(amount);
        }
        return Ok(());
    }
    // Legacy pre-escrow rows credited [`FEE_BURN_SINK`] and left escrow empty.
    // Do not mix partial escrow + sink (ambiguous / under-fund risk) — fail closed.
    if escrow_bal > 0 {
        return Err(SlashRestoreError::InsufficientEscrow {
            slash_id,
            needed: amount,
            available: escrow_bal,
        });
    }
    let sink_bal = state.get(&FEE_BURN_SINK).map(|s| s.balance).unwrap_or(0);
    if sink_bal < amount {
        return Err(SlashRestoreError::InsufficientEscrow {
            slash_id,
            needed: amount,
            available: sink_bal,
        });
    }
    if let Some(sink) = state.get_mut(&FEE_BURN_SINK) {
        sink.balance = sink.balance.saturating_sub(amount);
    }
    Ok(())
}

/// Reverse an equivocation slash: debit per-slash escrow (legacy: [`FEE_BURN_SINK`]) and restore
/// `amount` to the validator's stake. **Fail-closed** if underfunded.
pub fn restore_equivocation_slash(
    state: &mut StateStore,
    validator: &AccountId,
    slash_id: u64,
    amount: u128,
) -> Result<u128, SlashRestoreError> {
    debit_slash_restore_source(state, slash_id, amount)?;
    if amount == 0 {
        return Ok(0);
    }
    if let Some(st) = state.get_mut(validator) {
        st.stake = st.stake.saturating_add(amount);
    } else {
        state.insert(Account {
            id: *validator,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: amount,
                ..Default::default()
            },
        });
    }
    Ok(amount)
}

/// Reverse a media-blob FailedServe penalty: debit per-slash escrow (legacy: [`FEE_BURN_SINK`])
/// and credit provider **balance**. **Fail-closed** if underfunded.
pub fn restore_failed_serve_penalty(
    state: &mut StateStore,
    provider: &AccountId,
    slash_id: u64,
    amount: u128,
) -> Result<u128, SlashRestoreError> {
    debit_slash_restore_source(state, slash_id, amount)?;
    if amount == 0 {
        return Ok(0);
    }
    if let Some(st) = state.get_mut(provider) {
        st.balance = st.balance.saturating_add(amount);
    } else {
        state.insert(Account {
            id: *provider,
            state: AccountState {
                balance: amount,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
    }
    Ok(amount)
}

/// dApp incentive cap per epoch (governance parameter; placeholder).
pub const DAPP_CAP_PER_EPOCH: u128 = 50_000;

/// Blocks per year (approximate).
pub const BLOCKS_PER_YEAR: u64 = 365 * 24 * 3600 / BLOCK_TIME_SECS;

/// Split a fee using compile-time [`FEE_*_BPS`] defaults (treasury-first).
/// Remainder from integer division goes to the **treasury** share so parts sum to `fee`.
pub fn split_fee(fee: u128) -> (u128, u128, u128) {
    split_fee_with_policy(fee, &NetworkFeePolicy::treasury_default())
}

/// Split `fee` using an explicit [`NetworkFeePolicy`]. Remainder goes to treasury.
pub fn split_fee_with_policy(fee: u128, policy: &NetworkFeePolicy) -> (u128, u128, u128) {
    split_fee_with_remainder(fee, policy, FeeRemainder::Treasury)
}

/// Who receives the integer-division remainder of a fee split.
///
/// Current rule: [`FeeRemainder::Treasury`]. [`FeeRemainder::Validators`] (remainder to the block
/// proposer) is the historical rule kept only to replay early public-testnet blocks; see
/// `boing_execution::ExecutionHistory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FeeRemainder {
    Treasury,
    Validators,
}

/// Split `fee` per `policy`, sending the rounding remainder to `remainder`.
///
/// Callers should [`NetworkFeePolicy::validate`] first. If fee BPS sum to more than 10_000, this
/// helper refuses to over-allocate and routes the whole fee to the treasury (issue #61 item 45).
pub fn split_fee_with_remainder(
    fee: u128,
    policy: &NetworkFeePolicy,
    remainder: FeeRemainder,
) -> (u128, u128, u128) {
    let validators = fee.saturating_mul(policy.fee_validators_bps as u128) / 10_000;
    let treasury = fee.saturating_mul(policy.fee_treasury_bps as u128) / 10_000;
    let burn = fee.saturating_mul(policy.fee_burn_bps as u128) / 10_000;
    let allocated = validators.saturating_add(treasury).saturating_add(burn);
    if allocated > fee {
        // Invalid / over-subscribed policy: never mint more than `fee` across sinks.
        return (0, fee, 0);
    }
    let rest = fee - allocated;
    match remainder {
        FeeRemainder::Treasury => (validators, treasury.saturating_add(rest), burn),
        FeeRemainder::Validators => (validators.saturating_add(rest), treasury, burn),
    }
}

/// Total native fee for a successful included tx: gas fee + extra fixed + optional transfer BPS.
pub fn network_fee_amount(
    gas_used: u64,
    payload: &TransactionPayload,
    policy: &NetworkFeePolicy,
) -> u128 {
    network_fee_amount_in(gas_used, payload, policy, Denomination::WholeBoing)
}

/// [`network_fee_amount`] in the ledger unit `denom` (gas at [`fee_for_gas_in`] scaled by
/// [`NetworkFeePolicy::execution_gas_fee_bps`]; `extra_fixed_fee` and the transfer bps are already
/// ledger amounts). Does **not** include a priority tip — see [`total_fee_with_tip_in`].
pub fn network_fee_amount_in(
    gas_used: u64,
    payload: &TransactionPayload,
    policy: &NetworkFeePolicy,
    denom: Denomination,
) -> u128 {
    let gas_fee = execution_gas_fee_in(gas_used, policy, denom);
    let bps_fee = match payload {
        TransactionPayload::Transfer { .. }
        | TransactionPayload::ContractCallWithValue { .. }
        | TransactionPayload::Batch { .. }
            if policy.transfer_amount_bps > 0 =>
        {
            payload
                .native_transfer_total()
                .saturating_mul(policy.transfer_amount_bps as u128)
                / 10_000
        }
        _ => 0,
    };
    let blob_fee = blob_data_fee(payload, policy);
    gas_fee
        .saturating_add(policy.extra_fixed_fee)
        .saturating_add(bps_fee)
        .saturating_add(blob_fee)
}

/// Protocol fee plus an optional priority tip (tip split follows [`NetworkFeePolicy`] tip BPS).
pub fn total_fee_with_tip_in(
    gas_used: u64,
    payload: &TransactionPayload,
    policy: &NetworkFeePolicy,
    denom: Denomination,
    priority_tip: u128,
) -> u128 {
    network_fee_amount_in(gas_used, payload, policy, denom).saturating_add(priority_tip)
}

/// Execution-gas portion only, after [`NetworkFeePolicy::execution_gas_fee_bps`].
pub fn execution_gas_fee_in(gas_used: u64, policy: &NetworkFeePolicy, denom: Denomination) -> u128 {
    let full = fee_for_gas_in(gas_used, denom);
    if policy.execution_gas_fee_bps == 0 {
        return 0;
    }
    if policy.execution_gas_fee_bps >= 10_000 {
        return full;
    }
    full.saturating_mul(policy.execution_gas_fee_bps as u128) / 10_000
}

/// Debit `tip` from `sender` and split per [`NetworkFeePolicy`] tip BPS
/// (`tip_proposer_bps` / `tip_treasury_bps` / `tip_burn_bps`). Default policy pays **100% to the
/// block proposer** (`fee_recipient`). Rounding remainder goes to the proposer.
pub fn charge_priority_tip(
    state: &mut StateStore,
    sender: &AccountId,
    tip: u128,
    fee_recipient: &AccountId,
    policy: &NetworkFeePolicy,
) -> Result<(), FeeError> {
    if tip == 0 {
        return Ok(());
    }
    let sender_state = state.get_mut(sender).ok_or(FeeError::SenderMissing)?;
    if sender_state.balance < tip {
        return Err(FeeError::InsufficientBalance {
            have: sender_state.balance,
            need: tip,
        });
    }
    sender_state.balance -= tip;
    let to_proposer = tip.saturating_mul(policy.tip_proposer_bps as u128) / 10_000;
    let to_treasury = tip.saturating_mul(policy.tip_treasury_bps as u128) / 10_000;
    let to_burn = tip.saturating_mul(policy.tip_burn_bps as u128) / 10_000;
    let allocated = to_proposer
        .saturating_add(to_treasury)
        .saturating_add(to_burn);
    // Mirror fee-split defense: over-subscribed tip BPS pay the whole tip to the proposer.
    let (to_proposer, to_treasury, to_burn) = if allocated > tip {
        (tip, 0, 0)
    } else {
        let rest = tip - allocated;
        (to_proposer.saturating_add(rest), to_treasury, to_burn)
    };
    credit_account(state, *fee_recipient, to_proposer);
    credit_account(state, PROTOCOL_TREASURY, to_treasury);
    credit_account(state, FEE_BURN_SINK, to_burn);
    Ok(())
}

/// Blob data fee + Forever pin / renew / sample fees (Phase 4–5).
fn blob_data_fee(payload: &TransactionPayload, policy: &NetworkFeePolicy) -> u128 {
    match payload {
        TransactionPayload::PutBlob {
            data, retention, ..
        } => {
            let kib = (data.len() as u128).div_ceil(1024).max(1);
            let mut fee = 0u128;
            if policy.blob_base_fee_per_kib > 0 {
                fee = fee.saturating_add(kib.saturating_mul(policy.blob_base_fee_per_kib));
            }
            if retention.is_forever() && policy.blob_forever_pin_fee_per_kib > 0 {
                fee = fee.saturating_add(kib.saturating_mul(policy.blob_forever_pin_fee_per_kib));
            }
            fee
        }
        TransactionPayload::BlobAnnounce {
            size, retention, ..
        } => {
            let kib = (*size as u128).div_ceil(1024).max(1);
            let mut fee = 0u128;
            if policy.blob_base_fee_per_kib > 0 {
                fee = fee.saturating_add(kib.saturating_mul(policy.blob_base_fee_per_kib));
            }
            if retention.is_forever() && policy.blob_forever_pin_fee_per_kib > 0 {
                fee = fee.saturating_add(kib.saturating_mul(policy.blob_forever_pin_fee_per_kib));
            }
            fee
        }
        TransactionPayload::RenewMediaBlobPin {
            size,
            extend_blocks,
            ..
        } => {
            if policy.blob_pin_renew_fee_per_kib_block == 0 {
                return 0;
            }
            let kib = (*size as u128).div_ceil(1024).max(1);
            kib.saturating_mul(*extend_blocks as u128)
                .saturating_mul(policy.blob_pin_renew_fee_per_kib_block)
        }
        TransactionPayload::PayBlobSample { .. }
        | TransactionPayload::SettleBlobSampleMatch { .. } => policy.blob_sample_fee_per_chunk,
        // Register/Cancel: gas only; ask_fee is SMT-escrowed (Phase 9), not the protocol sample fee.
        TransactionPayload::RegisterBlobSampleOffer { .. }
        | TransactionPayload::CancelBlobSampleOffer { .. }
        | TransactionPayload::ChallengeBlobSampleServe { .. }
        | TransactionPayload::RespondBlobSampleServe { .. }
        | TransactionPayload::SubmitSlashAppeal { .. }
        | TransactionPayload::ResolveSlashAppeal { .. }
        | TransactionPayload::ResolveSlashAppealAttested { .. }
        | TransactionPayload::ResolveSlashAppealBlsAggregate { .. }
        | TransactionPayload::GrantBlobDownload { .. }
        | TransactionPayload::RevokeBlobDownload { .. }
        | TransactionPayload::ReportEquivocation { .. }
        | TransactionPayload::ReportLiveness { .. }
        | TransactionPayload::BridgeLockToBase { .. }
        | TransactionPayload::BridgeClaimFromBase { .. }
        | TransactionPayload::GovernancePropose { .. }
        | TransactionPayload::GovernanceVote { .. }
        | TransactionPayload::GovernanceAdvanceCooling { .. } => 0,
        _ => 0,
    }
}

/// Fee charged for `gas_used` at the fixed [`GAS_PRICE`].
///
/// `fee = ceil(gas_used × GAS_PRICE / GAS_UNITS_PER_BOING)`. Any non-zero gas pays
/// at least 1 BOING when `GAS_PRICE >= 1`.
/// Gas fee in the ledger unit `denom`: whole BOING uses the historical [`fee_for_gas`] rule; base
/// units use `gas_used × GAS_PRICE_BASE_UNITS` (exact, no rounding).
pub fn fee_for_gas_in(gas_used: u64, denom: Denomination) -> u128 {
    match denom {
        Denomination::WholeBoing => fee_for_gas(gas_used),
        Denomination::BaseUnits => (gas_used as u128).saturating_mul(GAS_PRICE_BASE_UNITS),
    }
}

pub fn fee_for_gas(gas_used: u64) -> u128 {
    if gas_used == 0 {
        return 0;
    }
    let num = (gas_used as u128).saturating_mul(GAS_PRICE);
    let den = GAS_UNITS_PER_BOING as u128;
    num.saturating_add(den.saturating_sub(1)) / den
}

/// Credit `amount` to `id`, creating the account if needed.
pub fn credit_account(state: &mut StateStore, id: AccountId, amount: u128) {
    if amount == 0 {
        return;
    }
    match state.get_mut(&id) {
        Some(s) => s.balance = s.balance.saturating_add(amount),
        None => {
            state.insert(Account {
                id,
                state: AccountState {
                    balance: amount,
                    nonce: 0,
                    stake: 0,
                    ..Default::default()
                },
            });
        }
    }
}

/// Deduct `fee` from `sender` and credit validator / treasury / burn shares using default policy.
/// Returns an error if the sender cannot pay (fail closed).
pub fn charge_and_distribute_fee(
    state: &mut StateStore,
    sender: &AccountId,
    fee: u128,
    fee_recipient: &AccountId,
) -> Result<(), FeeError> {
    charge_and_distribute_fee_with_policy(
        state,
        sender,
        fee,
        fee_recipient,
        &NetworkFeePolicy::treasury_default(),
    )
}

/// Same as [`charge_and_distribute_fee`] with an explicit fee-split policy.
pub fn charge_and_distribute_fee_with_policy(
    state: &mut StateStore,
    sender: &AccountId,
    fee: u128,
    fee_recipient: &AccountId,
    policy: &NetworkFeePolicy,
) -> Result<(), FeeError> {
    charge_and_distribute_fee_with_remainder(
        state,
        sender,
        fee,
        fee_recipient,
        policy,
        FeeRemainder::Treasury,
    )
}

/// [`charge_and_distribute_fee_with_policy`] with an explicit remainder rule.
pub fn charge_and_distribute_fee_with_remainder(
    state: &mut StateStore,
    sender: &AccountId,
    fee: u128,
    fee_recipient: &AccountId,
    policy: &NetworkFeePolicy,
    remainder: FeeRemainder,
) -> Result<(), FeeError> {
    if fee == 0 {
        return Ok(());
    }
    let sender_state = state.get_mut(sender).ok_or(FeeError::SenderMissing)?;
    if sender_state.balance < fee {
        return Err(FeeError::InsufficientBalance {
            have: sender_state.balance,
            need: fee,
        });
    }
    sender_state.balance -= fee;
    let (to_validators, to_treasury, to_burn) = split_fee_with_remainder(fee, policy, remainder);
    credit_account(state, *fee_recipient, to_validators);
    credit_account(state, PROTOCOL_TREASURY, to_treasury);
    credit_account(state, FEE_BURN_SINK, to_burn);
    Ok(())
}

/// Pay QA pool voters from [`PROTOCOL_TREASURY`].
///
/// Each voter is owed `reward_each`. If the treasury cannot cover the full amount, remaining
/// balance is split evenly (integer division; remainder stays in the treasury). Returns total paid.
/// Does not fail the surrounding transaction.
pub fn pay_qa_counted_voters(
    state: &mut StateStore,
    voters: &[AccountId],
    reward_each: u128,
) -> u128 {
    if voters.is_empty() || reward_each == 0 {
        return 0;
    }
    let n = voters.len() as u128;
    let want = reward_each.saturating_mul(n);
    let available = state
        .get(&PROTOCOL_TREASURY)
        .map(|s| s.balance)
        .unwrap_or(0);
    if available == 0 {
        return 0;
    }
    let (per, total) = if available >= want {
        (reward_each, want)
    } else {
        let per = available / n;
        (per, per.saturating_mul(n))
    };
    if per == 0 {
        return 0;
    }
    if let Some(t) = state.get_mut(&PROTOCOL_TREASURY) {
        t.balance = t.balance.saturating_sub(total);
    }
    for voter in voters {
        credit_account(state, *voter, per);
    }
    total
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FeeError {
    #[error("sender account missing")]
    SenderMissing,
    #[error("insufficient balance for fee: have {have}, need {need}")]
    InsufficientBalance { have: u128, need: u128 },
}

/// Block emission (proposer share) in the ledger unit `denom`.
///
/// Both denominations share one integer schedule (no `f64`): year-1 emission per block from
/// [`INITIAL_SUPPLY`] (× `10^18` for base units), decayed by [`EMISSION_DECAY_BPS`] per year, floored at
/// [`EMISSION_FLOOR_BPS`] of initial supply per year, times the proposer share. Whole-BOING is the
/// base-unit result truncated by `BASE_UNITS_PER_BOING` so the paths cannot diverge (audit #61 item 44).
/// Emissions are **uncapped** relative to circulating supply (BN-155); [`INITIAL_SUPPLY`] is only the
/// schedule base / genesis amount. (The mainnet schedule replaces this; see MAINNET-READINESS plan item 2.)
pub fn block_emission_validators_in(block_height: u64, denom: Denomination) -> u128 {
    let base = block_emission_validators_base_units(block_height);
    match denom {
        Denomination::BaseUnits => base,
        Denomination::WholeBoing => base / BASE_UNITS_PER_BOING,
    }
}

/// [`EMISSION_DECAY`] in basis points (integer path).
pub const EMISSION_DECAY_BPS: u16 = 8_500;

fn block_emission_validators_base_units(block_height: u64) -> u128 {
    if block_height == 0 {
        return 0;
    }
    let supply = INITIAL_SUPPLY.saturating_mul(BASE_UNITS_PER_BOING);
    let per_year = BLOCKS_PER_YEAR as u128;
    let floor = supply * EMISSION_FLOOR_BPS as u128 / 10_000 / per_year;
    let mut emission = supply * EMISSION_YEAR_1_BPS as u128 / 10_000 / per_year;
    let year = (block_height - 1) / BLOCKS_PER_YEAR;
    for _ in 0..year {
        emission = emission * EMISSION_DECAY_BPS as u128 / 10_000;
        if emission <= floor {
            break;
        }
    }
    emission.max(floor) * BLOCK_EMISSION_PROPOSER_BPS as u128 / 10_000
}

/// Block emission reward (validators' share), whole-BOING ledger.
///
/// Derived from the base-unit schedule (integer only). Sub-BOING floor dust truncates to `0` in
/// this denomination; use [`Denomination::BaseUnits`] when the 1% floor must remain nonzero.
pub fn block_emission_validators(block_height: u64) -> u128 {
    block_emission_validators_in(block_height, Denomination::WholeBoing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forever_pin_fee_charged_only_for_forever() {
        let mut policy = NetworkFeePolicy::treasury_default();
        policy.blob_base_fee_per_kib = 10;
        policy.blob_forever_pin_fee_per_kib = 100;
        let data = vec![0u8; 2048]; // 2 KiB
        let forever = TransactionPayload::PutBlob {
            retention: boing_primitives::BlobRetention::Forever,
            content_type: String::new(),
            data: data.clone(),
        };
        let prunable = TransactionPayload::PutBlob {
            retention: boing_primitives::BlobRetention::Prunable { ttl_blocks: 10 },
            content_type: String::new(),
            data,
        };
        let d = Denomination::BaseUnits;
        let gas = 21_000u64;
        let f = network_fee_amount_in(gas, &forever, &policy, d);
        let p = network_fee_amount_in(gas, &prunable, &policy, d);
        // Forever: gas + 2*10 base + 2*100 pin; Prunable: gas + 2*10 base
        assert_eq!(f.saturating_sub(p), 200);
        assert_eq!(
            p.saturating_sub(fee_for_gas_in(gas, d)),
            20,
            "prunable still pays blob_base_fee only"
        );
    }

    #[test]
    fn fee_for_gas_scales_meter_to_whole_boing() {
        assert_eq!(fee_for_gas(0), 0);
        assert_eq!(fee_for_gas(1), 1);
        assert_eq!(fee_for_gas(GAS_UNITS_PER_BOING), 1);
        assert_eq!(fee_for_gas(21_000), 1);
        // Reference fungible init is typically ~381k gas → 19 BOING, not 381_612.
        assert_eq!(fee_for_gas(381_612), 19);
    }

    #[test]
    fn base_unit_fees_are_exact_and_fractional() {
        let d = Denomination::BaseUnits;
        assert_eq!(fee_for_gas_in(0, d), 0);
        assert_eq!(
            fee_for_gas_in(21_000, d),
            21_000_000_000_000_000,
            "transfer = 0.021 BOING"
        );
        assert_eq!(fee_for_gas_in(381_612, d), 381_612 * GAS_PRICE_BASE_UNITS);
        assert_eq!(
            fee_for_gas_in(21_000, Denomination::WholeBoing),
            1,
            "historical rule kept"
        );
        let p = NetworkFeePolicy::treasury_default();
        let tx = TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 5,
        };
        assert_eq!(
            network_fee_amount_in(21_000, &tx, &p, d),
            21_000 * GAS_PRICE_BASE_UNITS
        );
        assert_eq!(network_fee_amount(21_000, &tx, &p), 1);
    }

    #[test]
    fn micro_fee_is_one_percent_of_full_schedule() {
        let d = Denomination::BaseUnits;
        let p = NetworkFeePolicy::micro_fee_default();
        let tx = TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 5,
        };
        let full = 21_000 * GAS_PRICE_BASE_UNITS;
        let micro = network_fee_amount_in(21_000, &tx, &p, d);
        assert_eq!(micro, full / 100, "100 bps → 0.00021 BOING per transfer");
        assert_eq!(execution_gas_fee_in(21_000, &p, d), micro);
        assert_eq!(
            total_fee_with_tip_in(21_000, &tx, &p, d, 1_000),
            micro + 1_000
        );
    }

    #[test]
    fn waived_execution_gas_leaves_extras_and_tips() {
        let d = Denomination::BaseUnits;
        let mut p = NetworkFeePolicy::waived_execution_gas_for_tests();
        p.extra_fixed_fee = 7;
        let tx = TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 5,
        };
        assert_eq!(network_fee_amount_in(21_000, &tx, &p, d), 7);
        assert_eq!(total_fee_with_tip_in(21_000, &tx, &p, d, 100), 107);
        assert_eq!(execution_gas_fee_in(21_000, &p, d), 0);
    }

    #[test]
    fn transfer_bps_applies_to_contract_call_with_value() {
        let d = Denomination::BaseUnits;
        let mut p = NetworkFeePolicy::waived_execution_gas_for_tests();
        p.transfer_amount_bps = 100; // 1%
        let tx = TransactionPayload::ContractCallWithValue {
            contract: AccountId([9; 32]),
            calldata: vec![],
            value: 10_000,
        };
        // 1% of 10_000 = 100; no gas fee (waived)
        assert_eq!(network_fee_amount_in(21_000, &tx, &p, d), 100);
    }

    #[test]
    fn charge_priority_tip_credits_proposer_only_by_default() {
        let sender = AccountId([1u8; 32]);
        let proposer = AccountId([2u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 50,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let policy = NetworkFeePolicy::micro_fee_default();
        charge_priority_tip(&mut state, &sender, 10, &proposer, &policy).unwrap();
        assert_eq!(state.get(&sender).unwrap().balance, 40);
        assert_eq!(state.get(&proposer).unwrap().balance, 10);
        assert!(state.get(&PROTOCOL_TREASURY).is_none());
    }

    #[test]
    fn charge_priority_tip_honors_treasury_and_burn_share() {
        let sender = AccountId([1u8; 32]);
        let proposer = AccountId([2u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 100,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let mut policy = NetworkFeePolicy::micro_fee_default();
        policy.tip_proposer_bps = 7_000;
        policy.tip_treasury_bps = 2_000;
        policy.tip_burn_bps = 1_000;
        policy.validate().unwrap();
        charge_priority_tip(&mut state, &sender, 100, &proposer, &policy).unwrap();
        assert_eq!(state.get(&sender).unwrap().balance, 0);
        assert_eq!(state.get(&proposer).unwrap().balance, 70);
        assert_eq!(state.get(&PROTOCOL_TREASURY).unwrap().balance, 20);
        assert_eq!(state.get(&FEE_BURN_SINK).unwrap().balance, 10);
    }

    #[test]
    fn base_unit_emission_is_integer_and_decays() {
        let d = Denomination::BaseUnits;
        assert_eq!(block_emission_validators_in(0, d), 0);
        let y1 = block_emission_validators_in(1, d);
        // 1e27 × 8% / 15,768,000 blocks × 70% ≈ 3.55 BOING per block
        assert_eq!(
            y1,
            1_000_000_000u128 * BASE_UNITS_PER_BOING * 800 / 10_000 / BLOCKS_PER_YEAR as u128
                * 7_000
                / 10_000
        );
        assert!(y1 > 3 * BASE_UNITS_PER_BOING && y1 < 4 * BASE_UNITS_PER_BOING);
        let y2 = block_emission_validators_in(BLOCKS_PER_YEAR + 1, d);
        assert!(y2 < y1);
        let far = block_emission_validators_in(BLOCKS_PER_YEAR * 200 + 1, d);
        let floor =
            1_000_000_000u128 * BASE_UNITS_PER_BOING * 100 / 10_000 / BLOCKS_PER_YEAR as u128
                * 7_000
                / 10_000;
        assert_eq!(
            far, floor,
            "floor formula stays nonzero; supply is uncapped so floor can keep minting"
        );
        assert!(far > 0);
        assert_eq!(
            block_emission_validators_in(5, Denomination::WholeBoing),
            block_emission_validators(5)
        );
        // Whole BOING is a truncation of the base-unit schedule (no separate f64 path).
        assert_eq!(
            block_emission_validators_in(1, Denomination::WholeBoing),
            block_emission_validators_in(1, Denomination::BaseUnits) / BASE_UNITS_PER_BOING
        );
        assert_eq!(
            block_emission_validators_in(BLOCKS_PER_YEAR * 200 + 1, Denomination::WholeBoing),
            block_emission_validators_in(BLOCKS_PER_YEAR * 200 + 1, Denomination::BaseUnits)
                / BASE_UNITS_PER_BOING
        );
    }

    #[test]
    fn whole_and_base_emission_paths_stay_aligned() {
        for h in [
            1u64,
            2,
            BLOCKS_PER_YEAR,
            BLOCKS_PER_YEAR + 1,
            BLOCKS_PER_YEAR * 50 + 7,
        ] {
            let base = block_emission_validators_in(h, Denomination::BaseUnits);
            let whole = block_emission_validators_in(h, Denomination::WholeBoing);
            assert_eq!(whole, base / BASE_UNITS_PER_BOING);
        }
    }

    #[test]
    fn emission_decay_bps_matches_documented_f64() {
        assert!((EMISSION_DECAY * 10_000.0 - f64::from(EMISSION_DECAY_BPS)).abs() < 1e-9);
    }

    #[test]
    fn initial_supply_is_one_billion_and_not_a_ceiling() {
        assert_eq!(INITIAL_SUPPLY, 1_000_000_000);
        assert_eq!(MAX_SUPPLY, INITIAL_SUPPLY);
        assert_eq!(initial_supply_in(Denomination::WholeBoing), INITIAL_SUPPLY);
        assert_eq!(
            initial_supply_in(Denomination::BaseUnits),
            INITIAL_SUPPLY.saturating_mul(BASE_UNITS_PER_BOING)
        );
        // Emission schedule still references INITIAL_SUPPLY as the % base, and remains
        // nonzero at "past 1B held" heights — there is no clamp against circulating supply.
        let y1 = block_emission_validators_in(1, Denomination::BaseUnits);
        assert!(y1 > 0);
        let far = block_emission_validators_in(BLOCKS_PER_YEAR * 200 + 1, Denomination::BaseUnits);
        assert!(far > 0, "uncapped: floor emission continues indefinitely");
    }

    #[test]
    fn test_block_emission_year1() {
        assert_eq!(block_emission_validators(0), 0);
        let r1 = block_emission_validators(1);
        assert!(r1 > 0);
        assert!(r1 < 100); // sanity: per-block reward small
    }

    #[test]
    fn split_fee_sums_to_input() {
        for fee in [0u128, 1, 10, 21_000, 100_000] {
            let (v, t, b) = split_fee(fee);
            assert_eq!(v + t + b, fee);
            if fee >= 10_000 {
                assert_eq!(v, 0);
                assert_eq!(t, fee);
                assert_eq!(b, 0);
            }
        }
    }

    #[test]
    fn split_fee_oversubscribed_bps_does_not_over_allocate() {
        let mut policy = NetworkFeePolicy::treasury_default();
        policy.fee_validators_bps = 10_000;
        policy.fee_treasury_bps = 10_000;
        policy.fee_burn_bps = 10_000;
        let fee = 10_000u128;
        let (v, t, b) = split_fee_with_remainder(fee, &policy, FeeRemainder::Treasury);
        assert_eq!(v + t + b, fee);
        assert_eq!((v, t, b), (0, fee, 0));
    }

    #[test]
    fn charge_fee_distributes() {
        let sender = AccountId([1u8; 32]);
        let proposer = AccountId([2u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: sender,
            state: AccountState {
                balance: 100_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });
        let fee = 10_000u128;
        charge_and_distribute_fee(&mut state, &sender, fee, &proposer).unwrap();
        let (v, t, b) = split_fee(fee);
        assert_eq!(v + t + b, fee);
        assert_eq!(state.get(&sender).unwrap().balance, 100_000 - fee);
        assert_eq!(state.get(&proposer).map(|s| s.balance).unwrap_or(0), v);
        assert_eq!(state.get(&PROTOCOL_TREASURY).unwrap().balance, t);
        assert_eq!(state.get(&FEE_BURN_SINK).map(|s| s.balance).unwrap_or(0), b);
        assert_eq!(fee_for_gas(21_000), 1);
        assert_eq!(t, fee);
        assert_eq!(v, 0);
    }

    #[test]
    fn protocol_treasury_canonical_bytes() {
        assert_eq!(&PROTOCOL_TREASURY.0[..8], b"TREASURY");
        assert_eq!(PROTOCOL_TREASURY.0[31], 1);
        assert_eq!(
            PROTOCOL_TREASURY_HEX.to_ascii_lowercase(),
            "5452454153555259000000000000000000000000000000000000000000000001"
        );
    }

    #[test]
    fn pay_qa_voters_debits_treasury() {
        let voter = AccountId([3u8; 32]);
        let mut state = StateStore::new();
        credit_account(&mut state, PROTOCOL_TREASURY, 10);
        let paid = pay_qa_counted_voters(&mut state, &[voter], 1);
        assert_eq!(paid, 1);
        assert_eq!(state.get(&PROTOCOL_TREASURY).unwrap().balance, 9);
        assert_eq!(state.get(&voter).unwrap().balance, 1);
    }

    #[test]
    fn slash_equivocation_burns_half_stake() {
        let v = AccountId([9u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: v,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: 10_000,
                ..Default::default()
            },
        });
        let burned = slash_equivocation_stake(&mut state, &v, 42);
        assert_eq!(burned, 5_000);
        assert_eq!(state.get(&v).unwrap().stake, 5_000);
        assert_eq!(state.get(&slash_escrow_account(42)).unwrap().balance, 5_000);
        assert_eq!(state.get(&FEE_BURN_SINK).map(|s| s.balance).unwrap_or(0), 0);
    }

    #[test]
    fn slash_equivocation_covers_pending_unbond() {
        let v = AccountId([9u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: v,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: 0,
                pending_unbond: 10_000,
                ..Default::default()
            },
        });
        let burned = slash_equivocation_stake(&mut state, &v, 7);
        assert_eq!(burned, 5_000);
        assert_eq!(state.get(&v).unwrap().stake, 0);
        assert_eq!(state.get(&v).unwrap().pending_unbond, 5_000);
        assert_eq!(state.get(&slash_escrow_account(7)).unwrap().balance, 5_000);
    }

    #[test]
    fn slash_equivocation_drains_stake_then_pending_unbond() {
        let v = AccountId([9u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: v,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: 1_000,
                pending_unbond: 9_000,
                ..Default::default()
            },
        });
        let burned = slash_equivocation_stake(&mut state, &v, 1);
        assert_eq!(burned, 5_000);
        assert_eq!(state.get(&v).unwrap().stake, 0);
        assert_eq!(state.get(&v).unwrap().pending_unbond, 5_000);
    }

    #[test]
    fn restore_equivocation_returns_stake_from_slash_escrow() {
        let v = AccountId([9u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: v,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: 10_000,
                ..Default::default()
            },
        });
        let burned = slash_equivocation_stake(&mut state, &v, 9);
        // Competing fee burn must not under-fund the restore.
        credit_account(&mut state, FEE_BURN_SINK, 1);
        let restored = restore_equivocation_slash(&mut state, &v, 9, burned).unwrap();
        assert_eq!(restored, burned);
        assert_eq!(state.get(&v).unwrap().stake, 10_000);
        assert_eq!(
            state
                .get(&slash_escrow_account(9))
                .map(|s| s.balance)
                .unwrap_or(0),
            0
        );
        assert_eq!(state.get(&FEE_BURN_SINK).unwrap().balance, 1);
    }

    #[test]
    fn restore_fail_closed_when_escrow_short() {
        let v = AccountId([9u8; 32]);
        let mut state = StateStore::new();
        credit_account(&mut state, slash_escrow_account(3), 100);
        credit_account(&mut state, FEE_BURN_SINK, 10_000);
        let err = restore_equivocation_slash(&mut state, &v, 3, 500).unwrap_err();
        assert!(matches!(
            err,
            SlashRestoreError::InsufficientEscrow {
                slash_id: 3,
                needed: 500,
                available: 100
            }
        ));
        assert_eq!(state.get(&FEE_BURN_SINK).unwrap().balance, 10_000);
    }

    #[test]
    fn restore_failed_serve_legacy_from_fee_burn_sink() {
        let p = AccountId([7u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: p,
            state: AccountState {
                balance: 100,
                nonce: 0,
                stake: 50,
                ..Default::default()
            },
        });
        // Empty escrow + funded FEE_BURN_SINK = pre-escrow slash row.
        credit_account(&mut state, FEE_BURN_SINK, 1_000);
        let restored = restore_failed_serve_penalty(&mut state, &p, 99, 1_000).unwrap();
        assert_eq!(restored, 1_000);
        assert_eq!(state.get(&p).unwrap().balance, 1_100);
        assert_eq!(state.get(&p).unwrap().stake, 50);
        assert_eq!(state.get(&FEE_BURN_SINK).unwrap().balance, 0);
    }

    #[test]
    fn slash_liveness_burns_ten_percent_stake() {
        let v = AccountId([8u8; 32]);
        let mut state = StateStore::new();
        state.insert(Account {
            id: v,
            state: AccountState {
                balance: 0,
                nonce: 0,
                stake: 10_000,
                ..Default::default()
            },
        });
        let burned = slash_liveness_stake(&mut state, &v, 11);
        assert_eq!(burned, 1_000);
        assert_eq!(state.get(&v).unwrap().stake, 9_000);
        assert_eq!(state.get(&slash_escrow_account(11)).unwrap().balance, 1_000);
    }
}
