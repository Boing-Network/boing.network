//! Native vesting (on-chain lockups released on a fixed schedule).
//!
//! Wire indices (append-only after [`crate::TransactionPayload::ReportEquivocationV2`] = 43):
//! - [`VESTING_CREATE_TX_INDEX`] = 44 — lock the sender's BOING into a new schedule for a beneficiary
//! - [`VESTING_CLAIM_TX_INDEX`] = 45 — the beneficiary releases whatever has unlocked so far
//!
//! A schedule unlocks `amount` in `period_count` equal steps. The first step unlocks at
//! `first_unlock_time` (unix seconds, compared with the block timestamp), then one step every
//! `period_secs`. Any integer remainder unlocks with the last step, so the full amount is always
//! released. Examples:
//!
//! * Bug bounty award, 36 monthly payments, the first on the award date:
//!   `first_unlock_time = award date`, `period_secs = VESTING_MONTH_SECS`, `period_count = 36`.
//! * 12-month cliff then 36 months linear (monthly steps): `first_unlock_time = start + 13 months`,
//!   `period_secs = VESTING_MONTH_SECS`, `period_count = 36` (fully vested at month 48).
//!
//! Schedules cannot be cancelled, shortened or redirected by anyone, including the creator. The
//! locked BOING sits in the keyless [`vesting_escrow_account`] and only [`crate::TransactionPayload::VestingClaim`]
//! by the beneficiary moves it out. Schedule data lives in that account's contract storage, so it is
//! part of the state root.
//!
//! Time is the block timestamp, not the height: blocks are produced only when there are
//! transactions, so heights do not track wall-clock time. Block timestamps never decrease and may run
//! at most a small, bounded amount ahead of the wall clock (see `boing-node` block validation).

use crate::hash::hasher;
use crate::types::AccountId;

/// Bincode / payload index for [`crate::TransactionPayload::VestingCreate`].
pub const VESTING_CREATE_TX_INDEX: u32 = 44;
/// Bincode / payload index for [`crate::TransactionPayload::VestingClaim`].
pub const VESTING_CLAIM_TX_INDEX: u32 = 45;

/// Env var for the height from which vesting txs are admitted on networks with a history preset
/// (public testnet). Unset keeps the preset (testnet: off); `off` / `never` turns it off. Refused on
/// mainnet, where vesting is on from genesis.
pub const VESTING_ACTIVATION_ENV: &str = "BOING_VESTING_ACTIVATION_HEIGHT";

/// Average Gregorian month (365.2425 days / 12) in seconds. Recommended `period_secs` for monthly
/// schedules.
pub const VESTING_MONTH_SECS: u64 = 2_629_746;

/// Most steps one schedule may have (100 years of monthly steps).
pub const VESTING_MAX_PERIODS: u32 = 1_200;
/// Longest step (10 years).
pub const VESTING_MAX_PERIOD_SECS: u64 = 10 * 31_556_952;
/// How far after the creating block's timestamp the first step may be (20 years).
pub const VESTING_MAX_START_DELAY_SECS: u64 = 20 * 31_556_952;

/// Domain of the keyless escrow account that holds every locked balance.
pub const VESTING_ESCROW_DOMAIN: &[u8] = b"BOING_VESTING_ESCROW_V1";

/// Keyless system account holding all unclaimed vesting balances.
#[must_use]
pub fn vesting_escrow_account() -> AccountId {
    let mut h = hasher();
    h.update(VESTING_ESCROW_DOMAIN);
    AccountId(*h.finalize().as_bytes())
}

/// Storage key (in the escrow account) of the last schedule id issued (ids start at 1).
#[must_use]
pub fn vesting_last_id_key() -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_VESTING_LAST_ID_V1");
    *h.finalize().as_bytes()
}

/// Field of a stored schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VestingField {
    Beneficiary,
    Creator,
    Amount,
    Claimed,
    /// `first_unlock_time` (u64 LE) | `period_secs` (u64 LE) | `period_count` (u32 LE), zero padded.
    Terms,
}

impl VestingField {
    fn tag(self) -> u8 {
        match self {
            Self::Beneficiary => 1,
            Self::Creator => 2,
            Self::Amount => 3,
            Self::Claimed => 4,
            Self::Terms => 5,
        }
    }
}

/// Storage key (in the escrow account) of one field of schedule `id`.
#[must_use]
pub fn vesting_field_key(id: u64, field: VestingField) -> [u8; 32] {
    let mut h = hasher();
    h.update(b"BOING_VESTING_SCHEDULE_V1");
    h.update(&id.to_le_bytes());
    h.update(&[field.tag()]);
    *h.finalize().as_bytes()
}

#[must_use]
pub fn u128_to_storage_word(n: u128) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[..16].copy_from_slice(&n.to_le_bytes());
    w
}

#[must_use]
pub fn u128_from_storage_word(word: &[u8; 32]) -> u128 {
    let mut b = [0u8; 16];
    b.copy_from_slice(&word[..16]);
    u128::from_le_bytes(b)
}

/// Release terms of a schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VestingTerms {
    pub first_unlock_time: u64,
    pub period_secs: u64,
    pub period_count: u32,
}

impl VestingTerms {
    #[must_use]
    pub fn to_storage_word(&self) -> [u8; 32] {
        let mut w = [0u8; 32];
        w[..8].copy_from_slice(&self.first_unlock_time.to_le_bytes());
        w[8..16].copy_from_slice(&self.period_secs.to_le_bytes());
        w[16..20].copy_from_slice(&self.period_count.to_le_bytes());
        w
    }

    #[must_use]
    pub fn from_storage_word(w: &[u8; 32]) -> Self {
        let mut a = [0u8; 8];
        a.copy_from_slice(&w[..8]);
        let mut b = [0u8; 8];
        b.copy_from_slice(&w[8..16]);
        let mut c = [0u8; 4];
        c.copy_from_slice(&w[16..20]);
        Self {
            first_unlock_time: u64::from_le_bytes(a),
            period_secs: u64::from_le_bytes(b),
            period_count: u32::from_le_bytes(c),
        }
    }

    /// Number of steps unlocked at `now` (0..=`period_count`).
    #[must_use]
    pub fn steps_unlocked(&self, now: u64) -> u32 {
        if now < self.first_unlock_time || self.period_count == 0 {
            return 0;
        }
        let elapsed = now - self.first_unlock_time;
        let steps = match elapsed.checked_div(self.period_secs) {
            Some(done) => done.saturating_add(1),
            None => u64::from(self.period_count), // period_secs == 0: single step / all at once
        };
        steps.min(u64::from(self.period_count)) as u32
    }

    /// Amount of `total` unlocked at `now`: `floor(total × steps / period_count)`, exactly `total`
    /// once every step has unlocked. Never overflows.
    #[must_use]
    pub fn unlocked_amount(&self, total: u128, now: u64) -> u128 {
        let steps = u128::from(self.steps_unlocked(now));
        let n = u128::from(self.period_count);
        if n == 0 || steps == 0 {
            return 0;
        }
        if steps >= n {
            return total;
        }
        (total / n) * steps + (total % n) * steps / n
    }

    /// Timestamp at which step `k` (1-based) unlocks.
    #[must_use]
    pub fn step_time(&self, k: u32) -> u64 {
        self.first_unlock_time.saturating_add(
            self.period_secs
                .saturating_mul(u64::from(k.saturating_sub(1))),
        )
    }

    /// Timestamp of the next step after `now`, or `None` when fully unlocked.
    #[must_use]
    pub fn next_unlock_time(&self, now: u64) -> Option<u64> {
        let done = self.steps_unlocked(now);
        (done < self.period_count).then(|| self.step_time(done + 1))
    }

    /// Timestamp at which the whole amount is unlocked.
    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.step_time(self.period_count)
    }
}

/// Why a `VestingCreate` is invalid regardless of state.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VestingTermsError {
    #[error("vesting amount must be > 0")]
    ZeroAmount,
    #[error("vesting beneficiary must not be the zero account or a protocol account")]
    BadBeneficiary,
    #[error("vesting period_count must be 1..={VESTING_MAX_PERIODS} (got {0})")]
    PeriodCount(u32),
    #[error(
        "vesting period_secs must be 1..={VESTING_MAX_PERIOD_SECS} when period_count > 1 (got {0})"
    )]
    PeriodSecs(u64),
    #[error(
        "vesting amount must be at least period_count base units so every step releases something"
    )]
    AmountBelowSteps,
}

/// Checks on a `VestingCreate` that need no state. `reserved` lists keyless protocol accounts that
/// must not be beneficiaries (funds sent there could never be claimed).
pub fn validate_vesting_terms(
    beneficiary: &AccountId,
    amount: u128,
    terms: &VestingTerms,
    reserved: &[AccountId],
) -> Result<(), VestingTermsError> {
    if amount == 0 {
        return Err(VestingTermsError::ZeroAmount);
    }
    if beneficiary.0 == [0u8; 32]
        || *beneficiary == vesting_escrow_account()
        || reserved.contains(beneficiary)
    {
        return Err(VestingTermsError::BadBeneficiary);
    }
    if terms.period_count == 0 || terms.period_count > VESTING_MAX_PERIODS {
        return Err(VestingTermsError::PeriodCount(terms.period_count));
    }
    if terms.period_count > 1
        && (terms.period_secs == 0 || terms.period_secs > VESTING_MAX_PERIOD_SECS)
    {
        return Err(VestingTermsError::PeriodSecs(terms.period_secs));
    }
    if amount < u128::from(terms.period_count) {
        return Err(VestingTermsError::AmountBelowSteps);
    }
    Ok(())
}

/// Parse an activation height override (`None` / empty → keep preset; `off` / `never` → `Some(None)`).
pub fn parse_vesting_activation_height(raw: Option<&str>) -> Result<Option<Option<u64>>, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.eq_ignore_ascii_case("never") || s.eq_ignore_ascii_case("off") {
        return Ok(Some(None));
    }
    s.parse::<u64>()
        .map(|h| Some(Some(h)))
        .map_err(|e| format!("invalid {VESTING_ACTIVATION_ENV}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monthly(first: u64, n: u32) -> VestingTerms {
        VestingTerms {
            first_unlock_time: first,
            period_secs: VESTING_MONTH_SECS,
            period_count: n,
        }
    }

    #[test]
    fn bounty_schedule_pays_first_step_on_award_date() {
        let t = monthly(1_000, 36);
        let total = 500_000u128 * 10u128.pow(18);
        assert_eq!(t.unlocked_amount(total, 999), 0);
        assert_eq!(t.unlocked_amount(total, 1_000), total / 36);
        assert_eq!(
            t.unlocked_amount(total, 1_000 + VESTING_MONTH_SECS - 1),
            total / 36
        );
        assert_eq!(
            t.unlocked_amount(total, 1_000 + VESTING_MONTH_SECS),
            total * 2 / 36
        );
        assert_eq!(t.unlocked_amount(total, t.end_time() - 1), total * 35 / 36);
        assert_eq!(t.unlocked_amount(total, t.end_time()), total);
        assert_eq!(t.unlocked_amount(total, u64::MAX), total);
        assert_eq!(t.next_unlock_time(1_000), Some(1_000 + VESTING_MONTH_SECS));
        assert_eq!(t.next_unlock_time(t.end_time()), None);
    }

    #[test]
    fn remainder_unlocks_with_last_step_and_never_overflows() {
        let t = monthly(0, 3);
        assert_eq!(t.unlocked_amount(10, 0), 3);
        assert_eq!(t.unlocked_amount(10, VESTING_MONTH_SECS), 6);
        assert_eq!(t.unlocked_amount(10, 2 * VESTING_MONTH_SECS), 10);
        let big = monthly(0, VESTING_MAX_PERIODS);
        let a = big.unlocked_amount(u128::MAX, VESTING_MONTH_SECS * 10);
        assert!(a > 0 && a < u128::MAX);
        assert_eq!(big.unlocked_amount(u128::MAX, u64::MAX), u128::MAX);
    }

    #[test]
    fn unlocked_amount_is_monotonic() {
        let t = VestingTerms {
            first_unlock_time: 50,
            period_secs: 7,
            period_count: 13,
        };
        let mut prev = 0;
        for now in 0..200 {
            let a = t.unlocked_amount(1_000_003, now);
            assert!(a >= prev);
            prev = a;
        }
        assert_eq!(prev, 1_000_003);
    }

    #[test]
    fn single_step_is_a_plain_timelock() {
        let t = VestingTerms {
            first_unlock_time: 77,
            period_secs: 0,
            period_count: 1,
        };
        assert_eq!(t.unlocked_amount(5, 76), 0);
        assert_eq!(t.unlocked_amount(5, 77), 5);
        assert_eq!(t.end_time(), 77);
    }

    #[test]
    fn terms_round_trip_storage() {
        let t = VestingTerms {
            first_unlock_time: u64::MAX - 1,
            period_secs: 123,
            period_count: 1_200,
        };
        assert_eq!(VestingTerms::from_storage_word(&t.to_storage_word()), t);
        assert_eq!(
            u128_from_storage_word(&u128_to_storage_word(u128::MAX)),
            u128::MAX
        );
        assert_ne!(
            vesting_field_key(1, VestingField::Amount),
            vesting_field_key(2, VestingField::Amount)
        );
        assert_ne!(
            vesting_field_key(1, VestingField::Amount),
            vesting_field_key(1, VestingField::Claimed)
        );
    }

    #[test]
    fn validation() {
        let b = AccountId([7u8; 32]);
        let ok = monthly(0, 36);
        assert!(validate_vesting_terms(&b, 36, &ok, &[]).is_ok());
        assert_eq!(
            validate_vesting_terms(&b, 0, &ok, &[]),
            Err(VestingTermsError::ZeroAmount)
        );
        assert_eq!(
            validate_vesting_terms(&b, 35, &ok, &[]),
            Err(VestingTermsError::AmountBelowSteps)
        );
        assert_eq!(
            validate_vesting_terms(&AccountId([0u8; 32]), 36, &ok, &[]),
            Err(VestingTermsError::BadBeneficiary)
        );
        assert_eq!(
            validate_vesting_terms(&vesting_escrow_account(), 36, &ok, &[]),
            Err(VestingTermsError::BadBeneficiary)
        );
        assert_eq!(
            validate_vesting_terms(&b, 36, &ok, &[b]),
            Err(VestingTermsError::BadBeneficiary)
        );
        assert_eq!(
            validate_vesting_terms(&b, 36, &monthly(0, 0), &[]),
            Err(VestingTermsError::PeriodCount(0))
        );
        assert_eq!(
            validate_vesting_terms(&b, 5_000, &monthly(0, VESTING_MAX_PERIODS + 1), &[]),
            Err(VestingTermsError::PeriodCount(VESTING_MAX_PERIODS + 1))
        );
        let zero_period = VestingTerms {
            period_secs: 0,
            ..ok
        };
        assert_eq!(
            validate_vesting_terms(&b, 36, &zero_period, &[]),
            Err(VestingTermsError::PeriodSecs(0))
        );
    }

    #[test]
    fn wire_indices_are_appended() {
        let create = crate::TransactionPayload::VestingCreate {
            beneficiary: AccountId([1u8; 32]),
            amount: 36,
            first_unlock_time: 1,
            period_secs: VESTING_MONTH_SECS,
            period_count: 36,
        };
        let claim = crate::TransactionPayload::VestingClaim { schedule_id: 9 };
        let c = bincode::serialize(&create).unwrap();
        assert_eq!(c[..4], VESTING_CREATE_TX_INDEX.to_le_bytes());
        // beneficiary 32 + amount 16 + first_unlock 8 + period_secs 8 + period_count 4
        assert_eq!(c.len(), 4 + 32 + 16 + 8 + 8 + 4);
        let k = bincode::serialize(&claim).unwrap();
        assert_eq!(k[..4], VESTING_CLAIM_TX_INDEX.to_le_bytes());
        assert_eq!(k[4..], 9u64.to_le_bytes());
        let back: crate::TransactionPayload = bincode::deserialize(&c).unwrap();
        assert_eq!(back, create);
    }

    #[test]
    fn activation_parse() {
        assert_eq!(parse_vesting_activation_height(None), Ok(None));
        assert_eq!(parse_vesting_activation_height(Some(" ")), Ok(None));
        assert_eq!(parse_vesting_activation_height(Some("off")), Ok(Some(None)));
        assert_eq!(
            parse_vesting_activation_height(Some("42")),
            Ok(Some(Some(42)))
        );
        assert!(parse_vesting_activation_height(Some("x")).is_err());
    }
}
