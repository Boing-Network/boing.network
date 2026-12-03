//! Built-in Hub wallet: key custody and signing.
//!
//! The secret (a BIP-39 recovery phrase or a raw Ed25519 private key) is encrypted with a key
//! derived from the user's password (Argon2id → XChaCha20-Poly1305) and the resulting vault is
//! stored in the OS credential store. The webview never holds a private key: it builds a
//! transaction with boing-sdk, asks `wallet_sign` to sign the 32-byte signing hash, and gets the
//! signature back. The recovery phrase only crosses to the UI when the user creates a wallet
//! (to write it down) or explicitly reveals it with their password.
//!
//! Derivation matches Boing Express (`src/crypto/recoveryPhrase.ts`): BIP-39 seed with an empty
//! passphrase, then SLIP-0010 ed25519 at `m/44'/1112492366'/<account>'/0'/0'`. The same phrase
//! opens the same accounts in both wallets.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::{Algorithm, Argon2, Params, Version};
use bip39::{Language, Mnemonic};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use zeroize::{Zeroize, Zeroizing};

/// "BOIN" — wallet-defined coin type shared with Boing Express. Frozen: changing it changes every account.
const BOING_COIN_TYPE: u32 = 0x424f_494e;
const HARDENED: u32 = 0x8000_0000;
const VAULT_VERSION: u32 = 1;
const MIN_PASSWORD_CHARS: usize = 8;
const MAX_ACCOUNTS: usize = 50;
/// The unlocked secret is dropped after this long without a signature or other use.
const IDLE_LOCK: Duration = Duration::from_secs(15 * 60);

const KEYRING_SERVICE: &str = "network.boing.hub";
const KEYRING_ACCOUNT: &str = "wallet-vault";

// ---------------------------------------------------------------------------------------------
// Derivation
// ---------------------------------------------------------------------------------------------

/// SLIP-0010 ed25519 private key at `m/44'/BOIN'/<account>'/0'/0'` from a 64-byte BIP-39 seed.
fn slip10_boing_key(seed: &[u8], account: u32) -> Result<Zeroizing<[u8; 32]>, String> {
    if account >= HARDENED {
        return Err("Account index out of range".into());
    }
    let mut mac =
        <Hmac<Sha512> as Mac>::new_from_slice(b"ed25519 seed").map_err(|e| e.to_string())?;
    mac.update(seed);
    let mut i = Zeroizing::new(mac.finalize().into_bytes().to_vec());
    let mut key = Zeroizing::new([0u8; 32]);
    let mut chain = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&i[..32]);
    chain.copy_from_slice(&i[32..]);
    for index in [44, BOING_COIN_TYPE, account, 0, 0] {
        let mut data = Zeroizing::new([0u8; 37]);
        data[1..33].copy_from_slice(&key[..]);
        data[33..].copy_from_slice(&(index | HARDENED).to_be_bytes());
        let mut mac =
            <Hmac<Sha512> as Mac>::new_from_slice(&chain[..]).map_err(|e| e.to_string())?;
        mac.update(&data[..]);
        i.zeroize();
        i = Zeroizing::new(mac.finalize().into_bytes().to_vec());
        key.copy_from_slice(&i[..32]);
        chain.copy_from_slice(&i[32..]);
    }
    Ok(key)
}

/// Canonical form of a typed phrase: lowercase words separated by single spaces, 12 or 24 words,
/// valid BIP-39 English words and checksum. Errors never name a word (shoulder-surfing).
fn parse_phrase(input: &str) -> Result<Zeroizing<String>, String> {
    let words: Vec<String> = input.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.len() != 12 && words.len() != 24 {
        return Err("A recovery phrase has 12 or 24 words.".into());
    }
    let canonical = Zeroizing::new(words.join(" "));
    Mnemonic::parse_in_normalized(Language::English, &canonical).map_err(|_| {
        "That recovery phrase isn't valid. Check each word and their order.".to_string()
    })?;
    Ok(canonical)
}

fn key_from_phrase(phrase: &str, account: u32) -> Result<SigningKey, String> {
    let mnemonic =
        Mnemonic::parse_in_normalized(Language::English, phrase).map_err(|e| e.to_string())?;
    let seed = Zeroizing::new(mnemonic.to_seed_normalized(""));
    let key = slip10_boing_key(&seed[..], account)?;
    Ok(SigningKey::from_bytes(&key))
}

fn parse_private_key(input: &str) -> Result<Zeroizing<[u8; 32]>, String> {
    let h = input.trim();
    let h = h
        .strip_prefix("0x")
        .or_else(|| h.strip_prefix("0X"))
        .unwrap_or(h);
    let mut out = Zeroizing::new([0u8; 32]);
    if h.len() != 64 || hex::decode_to_slice(h, &mut out[..]).is_err() {
        return Err("A private key is 64 hex characters (32 bytes).".into());
    }
    Ok(out)
}

fn address_of(key: &SigningKey) -> String {
    format!("0x{}", hex::encode(key.verifying_key().as_bytes()))
}

// ---------------------------------------------------------------------------------------------
// Vault (encrypted at rest)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SecretKind {
    /// BIP-39 phrase: many accounts.
    Phrase,
    /// One raw Ed25519 private key: a single account.
    Key,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub index: u32,
    pub label: String,
    pub address: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct KdfParams {
    m_kib: u32,
    t: u32,
    p: u32,
    salt: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Vault {
    v: u32,
    kind: SecretKind,
    kdf: KdfParams,
    nonce: String,
    ciphertext: String,
    /// Public data, readable while locked so the UI can show balances.
    accounts: Vec<Account>,
}

#[derive(Clone, Copy)]
struct KdfCost {
    m_kib: u32,
    t: u32,
    p: u32,
}

const PRODUCTION_KDF: KdfCost = KdfCost {
    m_kib: 64 * 1024,
    t: 3,
    p: 1,
};

fn derive_key(password: &str, kdf: &KdfParams) -> Result<Zeroizing<[u8; 32]>, String> {
    let salt = hex::decode(&kdf.salt).map_err(|_| "Wallet data is damaged (salt).".to_string())?;
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32)).map_err(|e| e.to_string())?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), &salt, &mut out[..])
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|e| format!("No secure randomness available: {e}"))?;
    Ok(b)
}

fn seal(
    secret: &str,
    password: &str,
    kind: SecretKind,
    accounts: Vec<Account>,
    cost: KdfCost,
) -> Result<Vault, String> {
    let kdf = KdfParams {
        m_kib: cost.m_kib,
        t: cost.t,
        p: cost.p,
        salt: hex::encode(random_bytes::<16>()?),
    };
    let key = derive_key(password, &kdf)?;
    let nonce = random_bytes::<24>()?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key[..]).map_err(|e| e.to_string())?;
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&nonce), secret.as_bytes())
        .map_err(|_| "Encryption failed.".to_string())?;
    Ok(Vault {
        v: VAULT_VERSION,
        kind,
        kdf,
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(ciphertext),
        accounts,
    })
}

fn open(vault: &Vault, password: &str) -> Result<Zeroizing<String>, String> {
    if vault.v != VAULT_VERSION {
        return Err("This wallet was saved by a newer Hub. Update the Hub to open it.".into());
    }
    let key = derive_key(password, &vault.kdf)?;
    let nonce =
        hex::decode(&vault.nonce).map_err(|_| "Wallet data is damaged (nonce).".to_string())?;
    let ct = hex::decode(&vault.ciphertext).map_err(|_| "Wallet data is damaged.".to_string())?;
    if nonce.len() != 24 {
        return Err("Wallet data is damaged (nonce).".into());
    }
    let cipher = XChaCha20Poly1305::new_from_slice(&key[..]).map_err(|e| e.to_string())?;
    let plain = Zeroizing::new(
        cipher
            .decrypt(XNonce::from_slice(&nonce), ct.as_ref())
            .map_err(|_| "Wrong password.".to_string())?,
    );
    String::from_utf8(plain.to_vec())
        .map(Zeroizing::new)
        .map_err(|_| "Wallet data is damaged.".to_string())
}

// ---------------------------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------------------------

pub trait VaultStore: Send + Sync {
    fn load(&self) -> Result<Option<String>, String>;
    fn save(&self, data: &str) -> Result<(), String>;
    fn delete(&self) -> Result<(), String>;
}

pub struct KeyringStore;

impl KeyringStore {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT).map_err(|e| e.to_string())
    }
}

impl VaultStore for KeyringStore {
    fn load(&self) -> Result<Option<String>, String> {
        match Self::entry()?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!(
                "Couldn't read the wallet from the system keychain: {e}"
            )),
        }
    }
    fn save(&self, data: &str) -> Result<(), String> {
        Self::entry()?
            .set_password(data)
            .map_err(|e| format!("Couldn't save the wallet to the system keychain: {e}"))
    }
    fn delete(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Wallet state
// ---------------------------------------------------------------------------------------------

struct Unlocked {
    secret: Zeroizing<String>,
    last_used: Instant,
}

pub struct WalletState {
    store: Box<dyn VaultStore>,
    cost: KdfCost,
    unlocked: Mutex<Option<Unlocked>>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WalletStatus {
    pub exists: bool,
    pub unlocked: bool,
    pub kind: Option<SecretKind>,
    pub accounts: Vec<Account>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignResult {
    pub signature: String,
    pub public_key: String,
}

impl Default for WalletState {
    fn default() -> Self {
        Self::new(Box::new(KeyringStore), PRODUCTION_KDF)
    }
}

impl WalletState {
    fn new(store: Box<dyn VaultStore>, cost: KdfCost) -> Self {
        Self {
            store,
            cost,
            unlocked: Mutex::new(None),
        }
    }

    fn vault(&self) -> Result<Option<Vault>, String> {
        match self.store.load()? {
            None => Ok(None),
            Some(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|_| "Wallet data in the keychain is damaged.".to_string()),
        }
    }

    fn save_vault(&self, vault: &Vault) -> Result<(), String> {
        self.store
            .save(&serde_json::to_string(vault).map_err(|e| e.to_string())?)
    }

    /// The unlocked secret, if any and not idle-expired. Refreshes the idle timer.
    fn with_secret<T>(&self, f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let mut guard = self
            .unlocked
            .lock()
            .map_err(|_| "Wallet state poisoned".to_string())?;
        if guard
            .as_ref()
            .is_some_and(|u| u.last_used.elapsed() > IDLE_LOCK)
        {
            *guard = None;
        }
        let u = guard
            .as_mut()
            .ok_or_else(|| "The wallet is locked.".to_string())?;
        u.last_used = Instant::now();
        f(&u.secret)
    }

    fn is_unlocked(&self) -> bool {
        let mut guard = match self.unlocked.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        if guard
            .as_ref()
            .is_some_and(|u| u.last_used.elapsed() > IDLE_LOCK)
        {
            *guard = None;
        }
        guard.is_some()
    }

    fn set_unlocked(&self, secret: Zeroizing<String>) {
        if let Ok(mut g) = self.unlocked.lock() {
            *g = Some(Unlocked {
                secret,
                last_used: Instant::now(),
            });
        }
    }

    pub fn status(&self) -> Result<WalletStatus, String> {
        let vault = self.vault()?;
        Ok(WalletStatus {
            exists: vault.is_some(),
            unlocked: vault.is_some() && self.is_unlocked(),
            kind: vault.as_ref().map(|v| v.kind),
            accounts: vault.map(|v| v.accounts).unwrap_or_default(),
        })
    }

    fn check_new_password(password: &str) -> Result<(), String> {
        if password.chars().count() < MIN_PASSWORD_CHARS {
            return Err(format!(
                "Use a password of at least {MIN_PASSWORD_CHARS} characters."
            ));
        }
        Ok(())
    }

    fn ensure_absent(&self) -> Result<(), String> {
        if self.vault()?.is_some() {
            return Err("A wallet already exists. Remove it first to set up a new one.".into());
        }
        Ok(())
    }

    pub fn create_from_phrase(&self, phrase: &str, password: &str) -> Result<WalletStatus, String> {
        Self::check_new_password(password)?;
        self.ensure_absent()?;
        let canonical = parse_phrase(phrase)?;
        let key = key_from_phrase(&canonical, 0)?;
        let accounts = vec![Account {
            index: 0,
            label: "Account 1".into(),
            address: address_of(&key),
        }];
        let vault = seal(
            &canonical,
            password,
            SecretKind::Phrase,
            accounts,
            self.cost,
        )?;
        self.save_vault(&vault)?;
        self.set_unlocked(canonical);
        self.status()
    }

    pub fn create_from_key(
        &self,
        private_key: &str,
        password: &str,
    ) -> Result<WalletStatus, String> {
        Self::check_new_password(password)?;
        self.ensure_absent()?;
        let bytes = parse_private_key(private_key)?;
        let key = SigningKey::from_bytes(&bytes);
        let secret = Zeroizing::new(hex::encode(&bytes[..]));
        let accounts = vec![Account {
            index: 0,
            label: "Account 1".into(),
            address: address_of(&key),
        }];
        let vault = seal(&secret, password, SecretKind::Key, accounts, self.cost)?;
        self.save_vault(&vault)?;
        self.set_unlocked(secret);
        self.status()
    }

    pub fn unlock(&self, password: &str) -> Result<WalletStatus, String> {
        let vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet to unlock.".to_string())?;
        let secret = open(&vault, password)?;
        self.set_unlocked(secret);
        self.status()
    }

    pub fn lock(&self) {
        if let Ok(mut g) = self.unlocked.lock() {
            *g = None;
        }
    }

    fn signing_key(kind: SecretKind, secret: &str, index: u32) -> Result<SigningKey, String> {
        match kind {
            SecretKind::Phrase => key_from_phrase(secret, index),
            SecretKind::Key if index == 0 => {
                Ok(SigningKey::from_bytes(&*parse_private_key(secret)?))
            }
            SecretKind::Key => Err("This wallet holds a single imported key.".into()),
        }
    }

    pub fn add_account(&self, label: &str) -> Result<WalletStatus, String> {
        let mut vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet.".to_string())?;
        if vault.kind != SecretKind::Phrase {
            return Err("A wallet imported from a private key has one account. Import a recovery phrase to use several.".into());
        }
        if vault.accounts.len() >= MAX_ACCOUNTS {
            return Err(format!("A wallet can hold up to {MAX_ACCOUNTS} accounts."));
        }
        let index = vault
            .accounts
            .iter()
            .map(|a| a.index + 1)
            .max()
            .unwrap_or(0);
        let key = self.with_secret(|s| Self::signing_key(vault.kind, s, index))?;
        let label = clean_label(label).unwrap_or_else(|| format!("Account {}", index + 1));
        vault.accounts.push(Account {
            index,
            label,
            address: address_of(&key),
        });
        self.save_vault(&vault)?;
        self.status()
    }

    pub fn rename_account(&self, index: u32, label: &str) -> Result<WalletStatus, String> {
        let mut vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet.".to_string())?;
        let label = clean_label(label).ok_or_else(|| "Give the account a name.".to_string())?;
        let acct = vault
            .accounts
            .iter_mut()
            .find(|a| a.index == index)
            .ok_or_else(|| "No such account.".to_string())?;
        acct.label = label;
        self.save_vault(&vault)?;
        self.status()
    }

    /// Sign a 32-byte transaction signing hash (from boing-sdk `signingHashFor`) or message hash.
    pub fn sign(&self, index: u32, hash_hex: &str) -> Result<SignResult, String> {
        let vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet.".to_string())?;
        let account = vault
            .accounts
            .iter()
            .find(|a| a.index == index)
            .ok_or_else(|| "No such account.".to_string())?;
        let h = hash_hex.trim();
        let h = h.strip_prefix("0x").unwrap_or(h);
        let mut hash = [0u8; 32];
        if h.len() != 64 || hex::decode_to_slice(h, &mut hash).is_err() {
            return Err("Expected a 32-byte hash to sign.".into());
        }
        let key = self.with_secret(|s| Self::signing_key(vault.kind, s, index))?;
        let address = address_of(&key);
        if address != account.address {
            return Err(
                "The stored account doesn't match its key. Remove and re-import the wallet.".into(),
            );
        }
        Ok(SignResult {
            signature: format!("0x{}", hex::encode(key.sign(&hash).to_bytes())),
            public_key: address,
        })
    }

    /// Sign a text message the way Boing Express `boing_signMessage` does: Ed25519 over
    /// BLAKE3(utf8(message)). Used for Boing Portal sign-in and ownership proofs.
    pub fn sign_message(&self, index: u32, message: &str) -> Result<SignResult, String> {
        if message.is_empty() || message.len() > 4096 {
            return Err("Expected a message of 1 to 4096 bytes.".into());
        }
        let hash = blake3::hash(message.as_bytes());
        self.sign(index, &hex::encode(hash.as_bytes()))
    }

    /// The recovery phrase or private key, after checking the password again.
    pub fn reveal(&self, password: &str) -> Result<String, String> {
        let vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet.".to_string())?;
        let secret = open(&vault, password)?;
        Ok(match vault.kind {
            SecretKind::Phrase => secret.to_string(),
            SecretKind::Key => format!("0x{}", secret.as_str()),
        })
    }

    pub fn change_password(&self, old: &str, new: &str) -> Result<(), String> {
        Self::check_new_password(new)?;
        let vault = self
            .vault()?
            .ok_or_else(|| "There is no wallet.".to_string())?;
        let secret = open(&vault, old)?;
        let resealed = seal(&secret, new, vault.kind, vault.accounts.clone(), self.cost)?;
        self.save_vault(&resealed)
    }

    pub fn remove(&self, password: &str) -> Result<(), String> {
        if let Some(vault) = self.vault()? {
            open(&vault, password)?;
        }
        self.lock();
        self.store.delete()
    }
}

impl WalletState {
    /// Delete the wallet without its password (forgotten password). The funds stay on chain and
    /// come back with the recovery phrase or private key; the UI makes the user confirm that.
    pub fn forget(&self) -> Result<(), String> {
        self.lock();
        self.store.delete()
    }
}

fn clean_label(label: &str) -> Option<String> {
    let t: String = label
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    (!t.is_empty()).then_some(t)
}

/// A fresh 24-word phrase (256 bits of OS randomness). Not stored until `wallet_create`.
pub fn generate_phrase() -> Result<String, String> {
    let mut entropy = Zeroizing::new(random_bytes::<32>()?);
    let m =
        Mnemonic::from_entropy_in(Language::English, &entropy[..]).map_err(|e| e.to_string())?;
    entropy.zeroize();
    Ok(m.to_string())
}

// ---------------------------------------------------------------------------------------------
// Tauri commands. Argon2 takes a few hundred ms, so password commands run off the main thread.
// ---------------------------------------------------------------------------------------------

type State<'a> = tauri::State<'a, WalletState>;

#[tauri::command]
pub fn wallet_status(state: State<'_>) -> Result<WalletStatus, String> {
    state.status()
}

#[tauri::command]
pub fn wallet_generate_phrase() -> Result<String, String> {
    generate_phrase()
}

#[tauri::command]
pub async fn wallet_create(
    state: State<'_>,
    phrase: String,
    password: String,
) -> Result<WalletStatus, String> {
    state.create_from_phrase(&Zeroizing::new(phrase), &Zeroizing::new(password))
}

#[tauri::command]
pub async fn wallet_import_key(
    state: State<'_>,
    private_key: String,
    password: String,
) -> Result<WalletStatus, String> {
    state.create_from_key(&Zeroizing::new(private_key), &Zeroizing::new(password))
}

#[tauri::command]
pub async fn wallet_unlock(state: State<'_>, password: String) -> Result<WalletStatus, String> {
    state.unlock(&Zeroizing::new(password))
}

#[tauri::command]
pub fn wallet_lock(state: State<'_>) {
    state.lock();
}

#[tauri::command]
pub fn wallet_add_account(state: State<'_>, label: String) -> Result<WalletStatus, String> {
    state.add_account(&label)
}

#[tauri::command]
pub fn wallet_rename_account(
    state: State<'_>,
    index: u32,
    label: String,
) -> Result<WalletStatus, String> {
    state.rename_account(index, &label)
}

#[tauri::command]
pub fn wallet_sign(state: State<'_>, index: u32, hash: String) -> Result<SignResult, String> {
    state.sign(index, &hash)
}

#[tauri::command]
pub fn wallet_sign_message(
    state: State<'_>,
    index: u32,
    message: String,
) -> Result<SignResult, String> {
    state.sign_message(index, &message)
}

#[tauri::command]
pub async fn wallet_reveal(state: State<'_>, password: String) -> Result<String, String> {
    state.reveal(&Zeroizing::new(password))
}

#[tauri::command]
pub async fn wallet_change_password(
    state: State<'_>,
    old_password: String,
    new_password: String,
) -> Result<(), String> {
    state.change_password(&Zeroizing::new(old_password), &Zeroizing::new(new_password))
}

#[tauri::command]
pub async fn wallet_remove(state: State<'_>, password: String) -> Result<(), String> {
    state.remove(&Zeroizing::new(password))
}

#[tauri::command]
pub fn wallet_forget(state: State<'_>) -> Result<(), String> {
    state.forget()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier};

    const GOLDENS: &str = include_str!("../tests/fixtures/recovery-phrase-goldens.json");
    const FAST: KdfCost = KdfCost {
        m_kib: 64,
        t: 1,
        p: 1,
    };

    #[derive(Default)]
    struct MemStore(Mutex<Option<String>>);
    impl VaultStore for MemStore {
        fn load(&self) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn save(&self, data: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(data.to_string());
            Ok(())
        }
        fn delete(&self) -> Result<(), String> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    fn wallet() -> WalletState {
        WalletState::new(Box::new(MemStore::default()), FAST)
    }

    #[test]
    fn derivation_matches_boing_express_goldens() {
        let doc: serde_json::Value = serde_json::from_str(GOLDENS).unwrap();
        let vectors = doc["vectors"].as_array().unwrap();
        assert!(!vectors.is_empty());
        for v in vectors {
            let phrase = v["phrase"].as_str().unwrap();
            let account = v["account"].as_u64().unwrap() as u32;
            let key = key_from_phrase(&parse_phrase(phrase).unwrap(), account).unwrap();
            assert_eq!(
                hex::encode(key.to_bytes()),
                v["privateKey"].as_str().unwrap(),
                "{}",
                v["name"]
            );
            assert_eq!(
                address_of(&key),
                v["address"].as_str().unwrap(),
                "{}",
                v["name"]
            );
        }
    }

    #[test]
    fn phrase_parsing_normalizes_and_rejects() {
        let doc: serde_json::Value = serde_json::from_str(GOLDENS).unwrap();
        let phrase = doc["vectors"][0]["phrase"].as_str().unwrap();
        let messy = format!("  {}  ", phrase.to_uppercase().replace(' ', "   "));
        assert_eq!(parse_phrase(&messy).unwrap().as_str(), phrase);
        assert!(parse_phrase("abandon abandon").is_err());
        let mut words: Vec<&str> = phrase.split(' ').collect();
        words.swap(0, 1);
        assert!(
            parse_phrase(&words.join(" ")).is_err(),
            "checksum must catch swapped words"
        );
    }

    #[test]
    fn generated_phrases_are_valid_and_distinct() {
        let a = generate_phrase().unwrap();
        let b = generate_phrase().unwrap();
        assert_eq!(a.split(' ').count(), 24);
        assert!(parse_phrase(&a).is_ok());
        assert_ne!(a, b);
    }

    #[test]
    fn create_lock_unlock_sign() {
        let w = wallet();
        let phrase = generate_phrase().unwrap();
        assert!(w.create_from_phrase(&phrase, "short").is_err());
        let status = w.create_from_phrase(&phrase, "correct horse").unwrap();
        assert!(status.exists && status.unlocked);
        assert_eq!(status.kind, Some(SecretKind::Phrase));

        let hash = "0x".to_string() + &"ab".repeat(32);
        let sig = w.sign(0, &hash).unwrap();
        let vk = SigningKey::from_bytes(&key_from_phrase(&phrase, 0).unwrap().to_bytes())
            .verifying_key();
        let sig_bytes: [u8; 64] = hex::decode(&sig.signature[2..])
            .unwrap()
            .try_into()
            .unwrap();
        vk.verify(&[0xab; 32], &Signature::from_bytes(&sig_bytes))
            .unwrap();
        assert_eq!(sig.public_key, status.accounts[0].address);

        w.lock();
        assert!(!w.status().unwrap().unlocked);
        assert_eq!(w.sign(0, &hash).unwrap_err(), "The wallet is locked.");
        assert_eq!(w.unlock("wrong password").unwrap_err(), "Wrong password.");
        assert!(w.unlock("correct horse").unwrap().unlocked);
        assert!(w.sign(0, "0x1234").is_err());
        assert!(w.sign(7, &hash).is_err());
    }

    #[test]
    fn sign_message_matches_boing_express() {
        let w = wallet();
        let phrase = generate_phrase().unwrap();
        w.create_from_phrase(&phrase, "correct horse").unwrap();
        let msg = "Sign in to Boing Portal\nOrigin: http://tauri.localhost\nTimestamp: 2026-12-03T20:00:00.000Z\nNonce: abc";
        let sig = w.sign_message(0, msg).unwrap();
        let vk = key_from_phrase(&phrase, 0).unwrap().verifying_key();
        let sig_bytes: [u8; 64] = hex::decode(&sig.signature[2..])
            .unwrap()
            .try_into()
            .unwrap();
        // Ed25519 over BLAKE3(utf8(message)), as Boing Express signs and the portal verifies.
        vk.verify(
            blake3::hash(msg.as_bytes()).as_bytes(),
            &Signature::from_bytes(&sig_bytes),
        )
        .unwrap();
        assert!(w.sign_message(0, "").is_err());
    }

    #[test]
    fn vault_does_not_store_the_secret_in_clear() {
        let store = std::sync::Arc::new(MemStore::default());
        struct Shared(std::sync::Arc<MemStore>);
        impl VaultStore for Shared {
            fn load(&self) -> Result<Option<String>, String> {
                self.0.load()
            }
            fn save(&self, d: &str) -> Result<(), String> {
                self.0.save(d)
            }
            fn delete(&self) -> Result<(), String> {
                self.0.delete()
            }
        }
        let w = WalletState::new(Box::new(Shared(store.clone())), FAST);
        let phrase = generate_phrase().unwrap();
        w.create_from_phrase(&phrase, "correct horse").unwrap();
        let raw = store.load().unwrap().unwrap();
        let first_word = phrase.split(' ').next().unwrap();
        assert!(!raw.contains(&phrase));
        assert!(!raw.contains(&format!("\"{first_word} ")));
    }

    #[test]
    fn accounts_follow_the_phrase_derivation() {
        let w = wallet();
        let doc: serde_json::Value = serde_json::from_str(GOLDENS).unwrap();
        let phrase = doc["vectors"][0]["phrase"].as_str().unwrap();
        w.create_from_phrase(phrase, "correct horse").unwrap();
        let status = w.add_account("Savings").unwrap();
        assert_eq!(status.accounts.len(), 2);
        assert_eq!(status.accounts[1].index, 1);
        assert_eq!(status.accounts[1].label, "Savings");
        assert_eq!(
            status.accounts[1].address,
            address_of(&key_from_phrase(phrase, 1).unwrap())
        );
        let status = w.rename_account(1, "  Cold\n").unwrap();
        assert_eq!(status.accounts[1].label, "Cold");
        assert!(
            w.create_from_phrase(phrase, "correct horse").is_err(),
            "no silent overwrite"
        );
    }

    #[test]
    fn private_key_wallets_have_one_account() {
        let w = wallet();
        let key_hex = "2d8d11c826d46e0f8942d5072ee088afdc7ef185ccd3e28e030dd7c754254536";
        let status = w
            .create_from_key(&format!("0x{key_hex}"), "correct horse")
            .unwrap();
        assert_eq!(
            status.accounts[0].address,
            "0x1676d0170b299e45c05bc167244f90fc6aa02f621fa5496c363d7ec9e7beab98"
        );
        assert!(w.add_account("x").is_err());
        assert_eq!(w.reveal("correct horse").unwrap(), format!("0x{key_hex}"));
        assert!(w.create_from_key("0x1234", "correct horse").is_err());
    }

    #[test]
    fn change_password_and_remove() {
        let w = wallet();
        let phrase = generate_phrase().unwrap();
        w.create_from_phrase(&phrase, "correct horse").unwrap();
        assert!(w.change_password("nope nope", "battery staple").is_err());
        w.change_password("correct horse", "battery staple")
            .unwrap();
        w.lock();
        assert!(w.unlock("correct horse").is_err());
        assert_eq!(w.reveal("battery staple").unwrap(), phrase);
        assert!(w.remove("correct horse").is_err());
        w.remove("battery staple").unwrap();
        assert!(!w.status().unwrap().exists);
        w.create_from_phrase(&phrase, "correct horse").unwrap();
        w.forget().unwrap();
        assert_eq!(
            w.status().unwrap(),
            WalletStatus {
                exists: false,
                unlocked: false,
                kind: None,
                accounts: vec![]
            }
        );
    }
}
