//! `boing vesting …` — native vesting schedules (docs/BOING-NATIVE-VESTING.md).
//!
//! `show <id>` reads a schedule. `create` locks the signer's BOING for a beneficiary (cannot be
//! undone). `claim <id>` releases what has unlocked to the beneficiary (the signer). Writes are signed
//! with `--secret-hex` / `BOING_SECRET_HEX` (never printed); `--dry-run` prints the signed tx only.

use std::time::Duration;

use boing_primitives::{
    parse_boing, AccessList, SignedTransaction, Transaction, TransactionPayload, VESTING_MONTH_SECS,
};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

use crate::token::{account_of, nonce_for, parse_account, rpc, submit};

pub async fn show(rpc_url: &str, id: u64) -> anyhow::Result<()> {
    let v = rpc(rpc_url, "boing_getVestingSchedule", json!([id])).await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `1800000000` (unix seconds) or `YYYY-MM-DD` (00:00 UTC).
pub fn parse_time(s: &str) -> anyhow::Result<u64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u64>() {
        return Ok(n);
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        let (y, m, d) = (
            parts[0].parse::<i64>()?,
            parts[1].parse::<i64>()?,
            parts[2].parse::<i64>()?,
        );
        if (1970..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
            return Ok((days_from_civil(y, m, d) * 86_400) as u64);
        }
    }
    anyhow::bail!("time must be unix seconds or YYYY-MM-DD, got {s:?}")
}

pub fn payload_create(
    to: &str,
    amount_boing: &str,
    first_unlock: &str,
    steps: u32,
    period_secs: Option<u64>,
) -> anyhow::Result<TransactionPayload> {
    let amount = parse_boing(amount_boing)
        .map_err(|e| anyhow::anyhow!("invalid amount {amount_boing:?}: {e}"))?;
    Ok(TransactionPayload::VestingCreate {
        beneficiary: parse_account(to)?,
        amount,
        first_unlock_time: parse_time(first_unlock)?,
        period_secs: period_secs.unwrap_or(if steps > 1 { VESTING_MONTH_SECS } else { 0 }),
        period_count: steps,
    })
}

/// Sign, submit, wait for inclusion and print the receipt's `return_data`.
pub async fn send(
    rpc_url: &str,
    key: &SigningKey,
    payload: TransactionPayload,
    nonce: Option<u64>,
    dry_run: bool,
) -> anyhow::Result<()> {
    let n = nonce_for(rpc_url, key, nonce).await?;
    let mut tx = Transaction {
        nonce: n,
        sender: account_of(key),
        payload,
        access_list: AccessList::default(),
    };
    tx.access_list = tx.suggested_parallel_access_list();
    let is_create = matches!(tx.payload, TransactionPayload::VestingCreate { .. });
    let stx = SignedTransaction::new(tx, key);
    println!("{}", stx.tx.display_for_signing());
    submit(rpc_url, &stx, dry_run).await?;
    if dry_run {
        return Ok(());
    }
    let r = crate::name::wait_for_receipt(rpc_url, &stx, Duration::from_secs(180)).await?;
    let data = r
        .get("return_data")
        .and_then(Value::as_str)
        .map(|s| hex::decode(s.trim_start_matches("0x")).unwrap_or_default())
        .unwrap_or_default();
    if is_create && data.len() == 8 {
        let id = u64::from_le_bytes(data[..8].try_into().unwrap_or_default());
        println!("  included: vesting schedule id {id}");
    } else if data.len() == 16 {
        let amount = u128::from_le_bytes(data[..16].try_into().unwrap_or_default());
        println!(
            "  included: released {} BOING",
            boing_primitives::format_boing(amount)
        );
    } else {
        println!("  included");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dates_and_unix_times() {
        assert_eq!(parse_time("0").unwrap(), 0);
        assert_eq!(parse_time("1970-01-01").unwrap(), 0);
        assert_eq!(
            parse_time("2027-01-15").unwrap(),
            1_484_438_400 + 10 * 365 * 86_400 + 2 * 86_400
        );
        assert_eq!(parse_time("2000-03-01").unwrap(), 951_868_800);
        assert!(parse_time("2027-13-01").is_err());
        assert!(parse_time("soon").is_err());
    }

    #[test]
    fn monthly_default_period() {
        let p = payload_create(&"11".repeat(32), "360000", "2027-02-01", 36, None).unwrap();
        match p {
            TransactionPayload::VestingCreate {
                amount,
                period_secs,
                period_count,
                ..
            } => {
                assert_eq!(amount, 360_000 * boing_primitives::BASE_UNITS_PER_BOING);
                assert_eq!(period_secs, VESTING_MONTH_SECS);
                assert_eq!(period_count, 36);
            }
            _ => unreachable!(),
        }
    }
}
