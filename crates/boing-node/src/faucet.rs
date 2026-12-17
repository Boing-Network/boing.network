//! Testnet faucet: signing key and account for the boing_faucetRequest RPC.
//! **Use only on testnet.** Do not enable on mainnet.
//!
//! The faucet signs with a secret key from [`FAUCET_SECRET_KEY_FILE_ENV`] (or
//! [`FAUCET_SECRET_KEY_HEX_ENV`]). The genesis faucet key ([`testnet_faucet_signing_key`]) is derived
//! from a public seed, so anyone can spend from its account; the public testnet refuses to sign with
//! it unless [`FAUCET_ALLOW_PUBLIC_SEED_ENV`] is set (local devnets fall back to it).

use boing_primitives::{hash::hasher, AccountId};
use ed25519_dalek::SigningKey;

/// Genesis faucet key, derived from a **public** seed: anyone can compute it. Its account is funded in
/// the testnet genesis and reserved on mainnet. Only local devnets should sign with it; see
/// [`resolve_faucet_signing_key`].
pub fn testnet_faucet_signing_key() -> SigningKey {
    let mut h = hasher();
    h.update(b"boing-testnet-faucet-v1");
    let out = h.finalize();
    let bytes: [u8; 32] = *out.as_bytes();
    SigningKey::from_bytes(&bytes)
}

/// Account of the genesis (public-seed) faucet key.
pub fn testnet_faucet_account_id() -> AccountId {
    let key = testnet_faucet_signing_key();
    AccountId(key.verifying_key().to_bytes())
}

/// File holding the faucet's secret key: 32 bytes as hex (`0x` optional, whitespace ignored).
pub const FAUCET_SECRET_KEY_FILE_ENV: &str = "BOING_FAUCET_SECRET_KEY_FILE";
/// The faucet's secret key as hex, when a file can't be mounted. Prefer the file.
pub const FAUCET_SECRET_KEY_HEX_ENV: &str = "BOING_FAUCET_SECRET_KEY_HEX";
/// `1` lets the public testnet faucet sign with the public-seed genesis key (not recommended).
pub const FAUCET_ALLOW_PUBLIC_SEED_ENV: &str = "BOING_FAUCET_ALLOW_PUBLIC_SEED";

/// Account a faucet key pays from.
pub fn faucet_account_of(key: &SigningKey) -> AccountId {
    AccountId(key.verifying_key().to_bytes())
}

fn parse_secret_hex(raw: &str, source: &str) -> Result<SigningKey, String> {
    let t: String = raw.split_whitespace().collect();
    let t = t.trim_start_matches("0x");
    let bytes = hex::decode(t).map_err(|e| format!("{source}: invalid hex ({e})"))?;
    let arr: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("{source}: expected 32 bytes, got {}", bytes.len()))?;
    let key = SigningKey::from_bytes(&arr);
    if key.verifying_key() == testnet_faucet_signing_key().verifying_key() {
        return Err(format!(
            "{source}: this is the public-seed genesis faucet key; generate a new random key"
        ));
    }
    Ok(key)
}

/// Faucet signing key from the environment. Order: [`FAUCET_SECRET_KEY_FILE_ENV`], then
/// [`FAUCET_SECRET_KEY_HEX_ENV`]. Without either, the public-seed genesis key is used only off the
/// public testnet (`chain_id` other than 6913) or when [`FAUCET_ALLOW_PUBLIC_SEED_ENV`] is `1`.
/// Returns `(key, uses_public_seed)`.
pub fn resolve_faucet_signing_key(chain_id: Option<u64>) -> Result<(SigningKey, bool), String> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    resolve_faucet_signing_key_with(
        chain_id,
        get(FAUCET_SECRET_KEY_FILE_ENV),
        get(FAUCET_SECRET_KEY_HEX_ENV),
        get(FAUCET_ALLOW_PUBLIC_SEED_ENV).is_some_and(|v| v.trim() == "1"),
    )
}

fn resolve_faucet_signing_key_with(
    chain_id: Option<u64>,
    file: Option<String>,
    hex_value: Option<String>,
    allow_public_seed: bool,
) -> Result<(SigningKey, bool), String> {
    if let Some(path) = file {
        let raw = std::fs::read_to_string(path.trim())
            .map_err(|e| format!("{FAUCET_SECRET_KEY_FILE_ENV}={path}: {e}"))?;
        return parse_secret_hex(&raw, FAUCET_SECRET_KEY_FILE_ENV).map(|k| (k, false));
    }
    if let Some(v) = hex_value {
        return parse_secret_hex(&v, FAUCET_SECRET_KEY_HEX_ENV).map(|k| (k, false));
    }
    if chain_id == Some(crate::network_preset::BOING_TESTNET_CHAIN_ID) && !allow_public_seed {
        return Err(format!(
            "--faucet-enable on the public testnet needs a secret faucet key: set {FAUCET_SECRET_KEY_FILE_ENV} \
             (or {FAUCET_SECRET_KEY_HEX_ENV}). The genesis faucet key is derived from a public seed, so anyone \
             can spend from its account ({FAUCET_ALLOW_PUBLIC_SEED_ENV}=1 overrides)."
        ));
    }
    Ok((testnet_faucet_signing_key(), true))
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
mod key_tests {
    use super::*;

    const TESTNET: Option<u64> = Some(crate::network_preset::BOING_TESTNET_CHAIN_ID);

    #[test]
    fn public_testnet_refuses_the_public_seed_key() {
        let err = resolve_faucet_signing_key_with(TESTNET, None, None, false).unwrap_err();
        assert!(err.contains(FAUCET_SECRET_KEY_FILE_ENV), "{err}");
        let (k, public) = resolve_faucet_signing_key_with(TESTNET, None, None, true).unwrap();
        assert!(public);
        assert_eq!(faucet_account_of(&k), testnet_faucet_account_id());
        // Local devnets keep working without configuration.
        let (_, public) = resolve_faucet_signing_key_with(Some(31337), None, None, false).unwrap();
        assert!(public);
        let (_, public) = resolve_faucet_signing_key_with(None, None, None, false).unwrap();
        assert!(public);
    }

    #[test]
    fn secret_key_from_hex_or_file() {
        let secret = [0x5au8; 32];
        let want = faucet_account_of(&SigningKey::from_bytes(&secret));
        let (k, public) = resolve_faucet_signing_key_with(
            TESTNET,
            None,
            Some(format!("0x{}", hex::encode(secret))),
            false,
        )
        .unwrap();
        assert!(!public);
        assert_eq!(faucet_account_of(&k), want);
        assert_ne!(want, testnet_faucet_account_id());

        let path = std::env::temp_dir().join(format!("boing-faucet-key-{}", std::process::id()));
        std::fs::write(&path, format!("{}\n", hex::encode(secret))).unwrap();
        let (k, _) = resolve_faucet_signing_key_with(
            TESTNET,
            Some(path.display().to_string()),
            Some("00".into()),
            false,
        )
        .unwrap();
        assert_eq!(
            faucet_account_of(&k),
            want,
            "the file wins over the hex variable"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_bad_or_public_secrets() {
        assert!(
            resolve_faucet_signing_key_with(TESTNET, None, Some("abcd".into()), false).is_err()
        );
        assert!(
            resolve_faucet_signing_key_with(TESTNET, None, Some("zz".repeat(32)), false).is_err()
        );
        let public = hex::encode(testnet_faucet_signing_key().to_bytes());
        let err = resolve_faucet_signing_key_with(TESTNET, None, Some(public), false).unwrap_err();
        assert!(err.contains("public-seed"), "{err}");
        assert!(resolve_faucet_signing_key_with(
            TESTNET,
            Some("/nonexistent/boing-faucet".into()),
            None,
            false
        )
        .is_err());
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
