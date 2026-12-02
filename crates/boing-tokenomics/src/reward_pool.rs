//! Staking reward pool: the genesis staking reserve, paid out monthly by validator uptime.
//!
//! The reserve sits in the keyless [`staking_reward_pool_account`]. No transaction can move it; only
//! this block hook does. Each block the hook records, for every validator in the block's validator
//! set, its expected share of block production (`1 / n` of the block) and whether it actually
//! produced the block. On the first block of a new month it settles the previous month:
//!
//! * **uptime** = blocks produced / blocks expected, capped at 100%. With round-robin leaders an
//!   online validator produces its own turns; when it is offline the next validator takes the turn,
//!   so missed turns show up here without any extra reporting;
//! * validators below [`REWARD_POOL_UPTIME_THRESHOLD_BPS`] get nothing for that month;
//! * the month's budget is at most [`REWARD_POOL_MONTHLY_BUDGET_BOING`] (less once the pool runs
//!   low), split into `max(qualifying validators, REWARD_POOL_MIN_SHARES)` equal slots, so with few
//!   validators no one can take more than one slot. Each qualifying validator gets
//!   `slot × uptime × (blocks it was in the set / blocks in the month)`: a validator that joins
//!   halfway through the month gets about half a slot;
//! * whatever is not paid stays in the pool.
//!
//! Months follow the block timestamp (like native vesting), counted from the first block at or after
//! the activation height. Accounts listed as excluded (mainnet beta: the team-run genesis validator)
//! still take block-production turns but are never paid from the pool.
//!
//! All bookkeeping lives in the pool account's contract storage, so it is part of the state root.

use boing_primitives::{hasher, AccountId, Denomination, BASE_UNITS_PER_BOING};
use boing_state::StateStore;

use crate::credit_account;

/// Average Gregorian month in seconds (same as native vesting's `VESTING_MONTH_SECS`).
pub const REWARD_POOL_MONTH_SECS: u64 = 2_629_746;

/// Most the pool pays out in one month, in whole BOING: the 500M genesis reserve over 120 months.
pub const REWARD_POOL_MONTHLY_BUDGET_BOING: u128 = 4_166_666;

/// Minimum uptime (basis points) to be paid for a month.
pub const REWARD_POOL_UPTIME_THRESHOLD_BPS: u16 = 9_000;

/// The month's budget is split into at least this many slots, so one validator can receive at most
/// `1 / REWARD_POOL_MIN_SHARES` of a month's budget however few validators there are.
pub const REWARD_POOL_MIN_SHARES: u128 = 10;

/// Most validators tracked in one month (bounds per-block and settlement work).
pub const REWARD_POOL_MAX_TRACKED: u64 = 1_024;

/// Fixed-point scale for expected / produced block shares.
pub const SHARE_SCALE: u128 = 1_000_000_000_000;

/// Domain of the keyless pool account.
pub const REWARD_POOL_DOMAIN: &[u8] = b"BOING_STAKING_REWARD_POOL_V1";

/// Activation rule for the pool, part of a network's execution history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RewardPoolRule {
    /// First height at which the hook runs.
    pub from: u64,
    /// Validators that take turns but are never paid from the pool.
    pub excluded: Vec<AccountId>,
}

/// Keyless system account holding the staking reward pool.
#[must_use]
pub fn staking_reward_pool_account() -> AccountId {
    let mut h = hasher();
    h.update(REWARD_POOL_DOMAIN);
    AccountId(*h.finalize().as_bytes())
}

/// Monthly budget in the ledger unit `denom`.
#[must_use]
pub fn monthly_budget_in(denom: Denomination) -> u128 {
    match denom {
        Denomination::WholeBoing => REWARD_POOL_MONTHLY_BUDGET_BOING,
        Denomination::BaseUnits => REWARD_POOL_MONTHLY_BUDGET_BOING * BASE_UNITS_PER_BOING,
    }
}

#[derive(Clone, Copy)]
enum Meta {
    /// Start timestamp (u64) + started flag.
    Start = 1,
    /// Month index being accumulated.
    Month = 2,
    /// Blocks recorded this month.
    TotalBlocks = 3,
    /// Validators tracked this month.
    Count = 4,
    /// Last settled month (u64) + 1 (0 = none).
    LastSettledMonth = 5,
    /// Amount paid at the last settlement.
    LastPaid = 6,
    /// Number of settlement records kept (see [`reward_pool_settlement`]).
    SettlementCount = 7,
}

#[derive(Clone, Copy)]
enum Hist {
    /// Month (u64) | settled-at timestamp (u64).
    MonthAndTime = 1,
    /// Total paid (u128).
    Paid = 2,
    /// Budget for the month (u128).
    Budget = 3,
    /// Number of payout entries (u64) | validators tracked that month (u64).
    Counts = 4,
}

#[derive(Clone, Copy)]
enum Stat {
    Produced = 1,
    Expected = 2,
    Present = 3,
}

fn meta_key(m: Meta) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_REWARD_POOL_META_V1");
    h.update(&[m as u8]);
    *h.finalize().as_bytes()
}

fn list_key(i: u64) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_REWARD_POOL_LIST_V1");
    h.update(&i.to_le_bytes());
    *h.finalize().as_bytes()
}

fn stat_key(v: &AccountId, s: Stat) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_REWARD_POOL_STAT_V1");
    h.update(&v.0);
    h.update(&[s as u8]);
    *h.finalize().as_bytes()
}

fn hist_key(index: u64, f: Hist) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_REWARD_POOL_HIST_V1");
    h.update(&index.to_le_bytes());
    h.update(&[f as u8]);
    *h.finalize().as_bytes()
}

/// Payout entry `j` of settlement `index`: `kind` 0 = validator id, 1 = amount (u128) | uptime bps (u16).
fn hist_entry_key(index: u64, j: u64, kind: u8) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_REWARD_POOL_HIST_ENTRY_V1");
    h.update(&index.to_le_bytes());
    h.update(&j.to_le_bytes());
    h.update(&[kind]);
    *h.finalize().as_bytes()
}

fn word_u64_pair(a: u64, b: u64) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[..8].copy_from_slice(&a.to_le_bytes());
    w[8..16].copy_from_slice(&b.to_le_bytes());
    w
}

fn u64_pair(w: &[u8; 32]) -> (u64, u64) {
    let mut a = [0u8; 8];
    a.copy_from_slice(&w[..8]);
    let mut b = [0u8; 8];
    b.copy_from_slice(&w[8..16]);
    (u64::from_le_bytes(a), u64::from_le_bytes(b))
}

fn word_u128(n: u128) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[..16].copy_from_slice(&n.to_le_bytes());
    w
}

fn read_u128(state: &StateStore, key: &[u8; 32]) -> u128 {
    let w = state.get_contract_storage(&staking_reward_pool_account(), key);
    let mut b = [0u8; 16];
    b.copy_from_slice(&w[..16]);
    u128::from_le_bytes(b)
}

fn write_u128(state: &mut StateStore, key: [u8; 32], n: u128) {
    state.merge_contract_storage(staking_reward_pool_account(), key, word_u128(n));
}

fn read_meta(state: &StateStore, m: Meta) -> u128 {
    read_u128(state, &meta_key(m))
}

fn write_meta(state: &mut StateStore, m: Meta, n: u128) {
    write_u128(state, meta_key(m), n);
}

/// One validator's record for the month being accumulated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewardPoolValidatorStat {
    pub validator: AccountId,
    /// Blocks produced × `SHARE_SCALE`.
    pub produced: u128,
    /// Expected blocks × `SHARE_SCALE`.
    pub expected: u128,
    /// Blocks in which the validator was in the set.
    pub present: u128,
}

impl RewardPoolValidatorStat {
    /// Uptime in basis points (capped at 10 000).
    #[must_use]
    pub fn uptime_bps(&self) -> u128 {
        if self.expected == 0 {
            return 0;
        }
        (self.produced.saturating_mul(10_000) / self.expected).min(10_000)
    }
}

/// Snapshot of the pool's current month (for RPC / tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardPoolStatus {
    pub started: bool,
    pub start_time: u64,
    pub month: u64,
    pub total_blocks: u128,
    pub validators: Vec<RewardPoolValidatorStat>,
    /// Last settled month, if any.
    pub last_settled_month: Option<u64>,
    pub last_paid: u128,
}

fn read_tracked(state: &StateStore) -> Vec<RewardPoolValidatorStat> {
    let count = read_meta(state, Meta::Count) as u64;
    let pool = staking_reward_pool_account();
    (0..count)
        .map(|i| {
            let v = AccountId(state.get_contract_storage(&pool, &list_key(i)));
            RewardPoolValidatorStat {
                validator: v,
                produced: read_u128(state, &stat_key(&v, Stat::Produced)),
                expected: read_u128(state, &stat_key(&v, Stat::Expected)),
                present: read_u128(state, &stat_key(&v, Stat::Present)),
            }
        })
        .collect()
}

/// Read the pool's bookkeeping.
#[must_use]
pub fn reward_pool_status(state: &StateStore) -> RewardPoolStatus {
    let start = read_meta(state, Meta::Start);
    let last = read_meta(state, Meta::LastSettledMonth);
    RewardPoolStatus {
        started: start >> 64 == 1,
        start_time: start as u64,
        month: read_meta(state, Meta::Month) as u64,
        total_blocks: read_meta(state, Meta::TotalBlocks),
        validators: read_tracked(state),
        last_settled_month: (last > 0).then(|| (last - 1) as u64),
        last_paid: read_meta(state, Meta::LastPaid),
    }
}

/// One validator's payout in a settled month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewardPoolPayout {
    pub validator: AccountId,
    pub amount: u128,
    pub uptime_bps: u16,
}

/// Record of one monthly settlement (kept forever, in settlement order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardPoolSettlement {
    /// 0-based settlement index.
    pub index: u64,
    /// Pool month that was settled (0 = the month starting at the pool's start time).
    pub month: u64,
    /// Timestamp of the block that settled it (the first block of a later month).
    pub settled_at: u64,
    /// Budget available for the month (monthly budget, capped by the pool balance).
    pub budget: u128,
    pub paid: u128,
    /// Validators with a record that month (paid or not; excluded validators are never tracked).
    pub validators_tracked: u64,
    /// Validators that were paid.
    pub payouts: Vec<RewardPoolPayout>,
}

/// Number of settlements recorded so far.
#[must_use]
pub fn reward_pool_settlement_count(state: &StateStore) -> u64 {
    read_meta(state, Meta::SettlementCount) as u64
}

/// Settlement record `index` (0-based), or `None` if it does not exist yet.
#[must_use]
pub fn reward_pool_settlement(state: &StateStore, index: u64) -> Option<RewardPoolSettlement> {
    if index >= reward_pool_settlement_count(state) {
        return None;
    }
    let pool = staking_reward_pool_account();
    let (month, settled_at) =
        u64_pair(&state.get_contract_storage(&pool, &hist_key(index, Hist::MonthAndTime)));
    let (n, tracked) = u64_pair(&state.get_contract_storage(&pool, &hist_key(index, Hist::Counts)));
    let payouts = (0..n)
        .map(|j| {
            let v = AccountId(state.get_contract_storage(&pool, &hist_entry_key(index, j, 0)));
            let w = state.get_contract_storage(&pool, &hist_entry_key(index, j, 1));
            let mut a = [0u8; 16];
            a.copy_from_slice(&w[..16]);
            RewardPoolPayout {
                validator: v,
                amount: u128::from_le_bytes(a),
                uptime_bps: u16::from_le_bytes([w[16], w[17]]),
            }
        })
        .collect();
    Some(RewardPoolSettlement {
        index,
        month,
        settled_at,
        budget: read_u128(state, &hist_key(index, Hist::Budget)),
        paid: read_u128(state, &hist_key(index, Hist::Paid)),
        validators_tracked: tracked,
        payouts,
    })
}

/// Amounts owed for the accumulated month (validator, amount), given the pool balance.
#[must_use]
pub fn reward_pool_payouts(
    stats: &[RewardPoolValidatorStat],
    total_blocks: u128,
    budget: u128,
) -> Vec<(AccountId, u128)> {
    if total_blocks == 0 || budget == 0 {
        return Vec::new();
    }
    let threshold = u128::from(REWARD_POOL_UPTIME_THRESHOLD_BPS);
    let qualified: Vec<&RewardPoolValidatorStat> = stats
        .iter()
        .filter(|s| s.present > 0 && s.uptime_bps() >= threshold)
        .collect();
    if qualified.is_empty() {
        return Vec::new();
    }
    let slots = (qualified.len() as u128).max(REWARD_POOL_MIN_SHARES);
    let slot = budget / slots;
    qualified
        .into_iter()
        .map(|s| {
            let presence = s.present.min(total_blocks);
            let amount = slot.saturating_mul(s.uptime_bps()) / 10_000;
            let amount = amount.saturating_mul(presence) / total_blocks;
            (s.validator, amount)
        })
        .filter(|(_, a)| *a > 0)
        .collect()
}

/// Pay out the accumulated month, append its settlement record and clear the month's records.
/// Returns the total paid.
fn settle(state: &mut StateStore, month: u64, timestamp: u64, denom: Denomination) -> u128 {
    let pool = staking_reward_pool_account();
    let stats = read_tracked(state);
    let total_blocks = read_meta(state, Meta::TotalBlocks);
    let balance = state.get(&pool).map(|s| s.balance).unwrap_or(0);
    let budget = monthly_budget_in(denom).min(balance);
    let index = reward_pool_settlement_count(state);
    let mut paid: u128 = 0;
    let mut entries: u64 = 0;
    for (v, amount) in reward_pool_payouts(&stats, total_blocks, budget) {
        // Payouts sum to at most `budget` ≤ balance; the guard keeps the pool from going negative
        // even if that ever stopped holding.
        let available = state.get(&pool).map(|s| s.balance).unwrap_or(0);
        let amount = amount.min(available);
        if amount == 0 {
            continue;
        }
        if let Some(p) = state.get_mut(&pool) {
            p.balance -= amount;
        }
        credit_account(state, v, amount);
        paid += amount;
        let uptime = stats
            .iter()
            .find(|s| s.validator == v)
            .map(|s| s.uptime_bps() as u16)
            .unwrap_or(0);
        let mut w = word_u128(amount);
        w[16..18].copy_from_slice(&uptime.to_le_bytes());
        state.merge_contract_storage(pool, hist_entry_key(index, entries, 0), v.0);
        state.merge_contract_storage(pool, hist_entry_key(index, entries, 1), w);
        entries += 1;
    }
    state.merge_contract_storage(
        pool,
        hist_key(index, Hist::MonthAndTime),
        word_u64_pair(month, timestamp),
    );
    state.merge_contract_storage(
        pool,
        hist_key(index, Hist::Counts),
        word_u64_pair(entries, stats.len() as u64),
    );
    write_u128(state, hist_key(index, Hist::Budget), budget);
    write_u128(state, hist_key(index, Hist::Paid), paid);
    write_meta(state, Meta::SettlementCount, u128::from(index) + 1);
    for (i, s) in stats.iter().enumerate() {
        state.merge_contract_storage(pool, list_key(i as u64), [0u8; 32]);
        for f in [Stat::Produced, Stat::Expected, Stat::Present] {
            write_u128(state, stat_key(&s.validator, f), 0);
        }
    }
    write_meta(state, Meta::Count, 0);
    write_meta(state, Meta::TotalBlocks, 0);
    write_meta(state, Meta::LastSettledMonth, u128::from(month) + 1);
    write_meta(state, Meta::LastPaid, paid);
    paid
}

/// Block hook: record this block's production and settle a finished month. Must run identically in
/// the block producer and in block validation (after the block's transactions and emission).
pub fn apply_reward_pool_block(
    state: &mut StateStore,
    timestamp: u64,
    proposer: AccountId,
    validators: &[AccountId],
    excluded: &[AccountId],
    denom: Denomination,
) {
    if validators.is_empty() {
        return;
    }
    let start_word = read_meta(state, Meta::Start);
    let start = if start_word >> 64 == 1 {
        start_word as u64
    } else {
        write_meta(state, Meta::Start, (1u128 << 64) | u128::from(timestamp));
        write_meta(state, Meta::Month, 0);
        timestamp
    };
    let month = timestamp.saturating_sub(start) / REWARD_POOL_MONTH_SECS;
    let current = read_meta(state, Meta::Month) as u64;
    if month > current {
        if read_meta(state, Meta::TotalBlocks) > 0 {
            settle(state, current, timestamp, denom);
        }
        write_meta(state, Meta::Month, u128::from(month));
    }

    let pool = staking_reward_pool_account();
    let share = SHARE_SCALE / validators.len() as u128;
    let mut count = read_meta(state, Meta::Count) as u64;
    for v in validators {
        if excluded.contains(v) {
            continue;
        }
        let present = read_u128(state, &stat_key(v, Stat::Present));
        if present == 0 {
            if count >= REWARD_POOL_MAX_TRACKED {
                continue;
            }
            state.merge_contract_storage(pool, list_key(count), v.0);
            count += 1;
        }
        write_u128(state, stat_key(v, Stat::Present), present + 1);
        let expected = read_u128(state, &stat_key(v, Stat::Expected));
        write_u128(state, stat_key(v, Stat::Expected), expected + share);
        if *v == proposer {
            let produced = read_u128(state, &stat_key(v, Stat::Produced));
            write_u128(state, stat_key(v, Stat::Produced), produced + SHARE_SCALE);
        }
    }
    write_meta(state, Meta::Count, u128::from(count));
    let total = read_meta(state, Meta::TotalBlocks);
    write_meta(state, Meta::TotalBlocks, total + 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{Account, AccountState};

    const D: Denomination = Denomination::BaseUnits;
    const M: u64 = REWARD_POOL_MONTH_SECS;

    fn acct(b: u8) -> AccountId {
        AccountId([b; 32])
    }

    fn funded(boing: u128) -> StateStore {
        let mut s = StateStore::new();
        s.insert(Account {
            id: staking_reward_pool_account(),
            state: AccountState {
                balance: boing * BASE_UNITS_PER_BOING,
                ..Default::default()
            },
        });
        s
    }

    fn bal(s: &StateStore, a: AccountId) -> u128 {
        s.get(&a).map(|x| x.balance).unwrap_or(0)
    }

    /// Round-robin blocks over `set` from `t0`, one per `step` seconds, `n` blocks; `skip` never
    /// produces (its turn goes to the next validator, as after a view change).
    fn run(
        s: &mut StateStore,
        set: &[AccountId],
        excluded: &[AccountId],
        t0: u64,
        step: u64,
        n: u64,
        skip: Option<AccountId>,
    ) {
        for h in 0..n {
            let mut i = (h as usize) % set.len();
            if Some(set[i]) == skip {
                i = (i + 1) % set.len();
            }
            apply_reward_pool_block(s, t0 + h * step, set[i], set, excluded, D);
        }
    }

    fn budget() -> u128 {
        monthly_budget_in(D)
    }

    #[test]
    fn pool_account_is_stable_and_distinct() {
        assert_eq!(staking_reward_pool_account(), staking_reward_pool_account());
        assert_ne!(staking_reward_pool_account(), crate::PROTOCOL_TREASURY);
        assert_ne!(
            staking_reward_pool_account(),
            boing_primitives::vesting_escrow_account()
        );
    }

    #[test]
    fn few_validators_get_at_most_one_slot_each() {
        let mut s = funded(500_000_000);
        let set = [acct(1), acct(2), acct(3)];
        run(&mut s, &set, &[], 1_000, 60, 3_000, None);
        // First block of month 1 settles month 0.
        apply_reward_pool_block(&mut s, 1_000 + M, set[0], &set, &[], D);
        let slot = budget() / REWARD_POOL_MIN_SHARES;
        for v in set {
            assert_eq!(bal(&s, v), slot, "full uptime, full month = one slot");
        }
        let st = reward_pool_status(&s);
        assert_eq!(st.last_settled_month, Some(0));
        assert_eq!(st.last_paid, slot * 3);
        assert_eq!(reward_pool_settlement_count(&s), 1);
        let rec = reward_pool_settlement(&s, 0).unwrap();
        assert_eq!(rec.month, 0);
        assert_eq!(rec.settled_at, 1_000 + M);
        assert_eq!(rec.budget, budget());
        assert_eq!(rec.paid, slot * 3);
        assert_eq!(rec.validators_tracked, 3);
        assert_eq!(rec.payouts.len(), 3);
        assert!(rec
            .payouts
            .iter()
            .all(|p| p.amount == slot && p.uptime_bps == 10_000));
        assert!(reward_pool_settlement(&s, 1).is_none());
        assert_eq!(
            bal(&s, staking_reward_pool_account()),
            500_000_000 * BASE_UNITS_PER_BOING - slot * 3,
            "unpaid budget stays in the pool"
        );
    }

    #[test]
    fn low_uptime_gets_nothing() {
        let mut s = funded(500_000_000);
        let set = [acct(1), acct(2), acct(3), acct(4)];
        run(&mut s, &set, &[], 1_000, 60, 4_000, Some(acct(4)));
        apply_reward_pool_block(&mut s, 1_000 + M, set[0], &set, &[], D);
        assert_eq!(bal(&s, acct(4)), 0);
        assert!(bal(&s, acct(1)) > 0);
        let rec = reward_pool_settlement(&s, 0).unwrap();
        assert_eq!(rec.validators_tracked, 4);
        assert_eq!(
            rec.payouts.len(),
            3,
            "low-uptime validator has no payout entry"
        );
    }

    #[test]
    fn uptime_scales_payout() {
        let stats = [RewardPoolValidatorStat {
            validator: acct(1),
            produced: 95 * SHARE_SCALE,
            expected: 100 * SHARE_SCALE,
            present: 400,
        }];
        let p = reward_pool_payouts(&stats, 400, 1_000_000);
        assert_eq!(p, vec![(acct(1), 100_000 * 9_500 / 10_000)]);
    }

    #[test]
    fn many_validators_share_whole_budget() {
        let stats: Vec<_> = (0..20u8)
            .map(|i| RewardPoolValidatorStat {
                validator: acct(i + 1),
                produced: SHARE_SCALE,
                expected: SHARE_SCALE,
                present: 10,
            })
            .collect();
        let p = reward_pool_payouts(&stats, 10, 2_000_000);
        assert_eq!(p.len(), 20);
        assert!(p.iter().all(|(_, a)| *a == 100_000));
    }

    #[test]
    fn late_joiner_paid_for_time_in_set() {
        let mut s = funded(500_000_000);
        let early = [acct(1), acct(2)];
        let all = [acct(1), acct(2), acct(3)];
        // Half the month with two validators, half with three.
        run(&mut s, &early, &[], 1_000, 600, 2_000, None);
        run(&mut s, &all, &[], 1_000 + 2_000 * 600, 600, 2_100, None);
        apply_reward_pool_block(&mut s, 1_000 + M, acct(1), &all, &[], D);
        let slot = budget() / REWARD_POOL_MIN_SHARES;
        let late = bal(&s, acct(3));
        assert!(late > slot * 45 / 100 && late < slot * 55 / 100, "{late}");
        assert!(bal(&s, acct(1)) > slot * 99 / 100);
    }

    #[test]
    fn excluded_validator_is_never_paid() {
        let mut s = funded(500_000_000);
        let set = [acct(9)];
        run(&mut s, &set, &set, 1_000, 60, 100, None);
        apply_reward_pool_block(&mut s, 1_000 + M, acct(9), &set, &set, D);
        assert_eq!(bal(&s, acct(9)), 0);
        assert_eq!(
            bal(&s, staking_reward_pool_account()),
            500_000_000 * BASE_UNITS_PER_BOING
        );
        assert!(reward_pool_status(&s).validators.is_empty());
    }

    #[test]
    fn payouts_stop_when_pool_is_empty() {
        let mut s = funded(1_000);
        let set: Vec<_> = (1..=10u8).map(acct).collect();
        run(&mut s, &set, &[], 1_000, 60, 1_000, None);
        apply_reward_pool_block(&mut s, 1_000 + M, set[0], &set, &[], D);
        assert_eq!(bal(&s, staking_reward_pool_account()), 0);
        assert_eq!(bal(&s, acct(1)), 100 * BASE_UNITS_PER_BOING);
        run(&mut s, &set, &[], 1_000 + M + 1, 60, 1_000, None);
        apply_reward_pool_block(&mut s, 1_000 + 2 * M, set[0], &set, &[], D);
        assert_eq!(bal(&s, acct(1)), 100 * BASE_UNITS_PER_BOING);
        let rec = reward_pool_settlement(&s, 1).unwrap();
        assert_eq!((rec.month, rec.budget, rec.paid), (1, 0, 0));
        assert!(rec.payouts.is_empty());
    }

    #[test]
    fn skipped_months_do_not_accumulate() {
        let mut s = funded(500_000_000);
        let set = [acct(1)];
        run(&mut s, &set, &[], 1_000, 60, 10, None);
        // No blocks for three months.
        apply_reward_pool_block(&mut s, 1_000 + 4 * M, acct(1), &set, &[], D);
        assert_eq!(bal(&s, acct(1)), budget() / REWARD_POOL_MIN_SHARES);
        assert_eq!(reward_pool_status(&s).month, 4);
    }

    #[test]
    fn records_are_cleared_after_settlement() {
        let mut s = funded(500_000_000);
        let set = [acct(1), acct(2)];
        run(&mut s, &set, &[], 1_000, 60, 100, None);
        apply_reward_pool_block(&mut s, 1_000 + M, acct(1), &set, &[], D);
        let st = reward_pool_status(&s);
        assert_eq!(st.total_blocks, 1);
        assert_eq!(st.validators.len(), 2);
        assert!(st.validators.iter().all(|v| v.present == 1));
    }
}
