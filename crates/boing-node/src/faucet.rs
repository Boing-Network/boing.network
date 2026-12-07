//! Testnet faucet: deterministic key and account for boing_faucetRequest RPC.
//! **Use only on testnet.** Do not enable on mainnet.

use boing_primitives::{hash::hasher, AccountId};
use ed25519_dalek::SigningKey;

/// Deterministic testnet faucet key (from seed). Same account everywhere for testnet.
pub fn testnet_faucet_signing_key() -> SigningKey {
    let mut h = hasher();
    h.update(b"boing-testnet-faucet-v1");
    let out = h.finalize();
    let bytes: [u8; 32] = *out.as_bytes();
    SigningKey::from_bytes(&bytes)
}

/// Faucet account ID (public key of the testnet faucet key).
pub fn testnet_faucet_account_id() -> AccountId {
    let key = testnet_faucet_signing_key();
    AccountId(key.verifying_key().to_bytes())
}

/// Initial balance for the faucet account when created (testnet only).
pub const FAUCET_INITIAL_BALANCE: u128 = 10_000_000;

/// Amount sent per faucet request.
///
/// Dispense amount is **20 whole BOING** (scaled to ledger units by denomination at send time).
/// After the 18-decimal switch a transfer is ~0.021 BOING at full fee schedule; this fill
/// covers many transfers. Not enough for min validator stake
/// ([`boing_tokenomics::MIN_VALIDATOR_STAKE`] = 10_000).
pub const FAUCET_DISPENSE_AMOUNT: u128 = 20;

/// One-time validator grant (`boing_faucetValidatorGrant`): tops an address up to this many whole BOING,
/// enough for the 100 BOING open-validator bond plus fees. `BOING_FAUCET_VALIDATOR_GRANT`, default 102.
pub const DEFAULT_VALIDATOR_GRANT_BOING: u128 = 102;

pub fn validator_grant_boing() -> u128 {
    std::env::var("BOING_FAUCET_VALIDATOR_GRANT")
        .ok()
        .and_then(|s| s.trim().parse::<u128>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_VALIDATOR_GRANT_BOING)
}

/// How much to send so `have` reaches `target` (both in ledger units); 0 when already there.
pub fn validator_grant_amount(target: u128, have: u128) -> u128 {
    target.saturating_sub(have)
}

/// Addresses that already received the one-time validator grant. Kept in memory and, when the node runs
/// with a data dir, appended to `faucet_validator_grants.txt` (one hex address per line) so a restart
/// doesn't hand out a second grant.
pub struct ValidatorGrantLedger {
    granted: std::collections::HashSet<AccountId>,
    path: Option<std::path::PathBuf>,
}

impl ValidatorGrantLedger {
    pub fn load(path: Option<std::path::PathBuf>) -> Self {
        let mut granted = std::collections::HashSet::new();
        if let Some(text) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            for line in text.lines() {
                if let Ok(b) = hex::decode(line.trim().trim_start_matches("0x")) {
                    if let Ok(arr) = <[u8; 32]>::try_from(b.as_slice()) {
                        granted.insert(AccountId(arr));
                    }
                }
            }
        }
        Self { granted, path }
    }

    pub fn contains(&self, id: &AccountId) -> bool {
        self.granted.contains(id)
    }

    pub fn len(&self) -> usize {
        self.granted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.granted.is_empty()
    }

    /// Record a grant. A failed file write is logged; the in-memory record still applies.
    pub fn record(&mut self, id: AccountId) {
        if !self.granted.insert(id) {
            return;
        }
        if let Some(p) = &self.path {
            use std::io::Write;
            let res = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .and_then(|mut f| writeln!(f, "{}", hex::encode(id.0)));
            if let Err(e) = res {
                tracing::warn!(
                    "faucet: could not persist validator grant to {}: {e}",
                    p.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod grant_tests {
    use super::*;

    #[test]
    fn grant_tops_up_to_the_target() {
        assert_eq!(validator_grant_amount(102, 20), 82);
        assert_eq!(validator_grant_amount(102, 0), 102);
        assert_eq!(validator_grant_amount(102, 150), 0);
    }

    #[test]
    fn ledger_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("boing-grant-ledger-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("faucet_validator_grants.txt");
        let _ = std::fs::remove_file(&path);
        let a = AccountId([7u8; 32]);
        let b = AccountId([9u8; 32]);
        {
            let mut l = ValidatorGrantLedger::load(Some(path.clone()));
            assert!(l.is_empty());
            l.record(a);
            l.record(a);
        }
        let l = ValidatorGrantLedger::load(Some(path.clone()));
        assert!(l.contains(&a) && !l.contains(&b));
        assert_eq!(l.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
