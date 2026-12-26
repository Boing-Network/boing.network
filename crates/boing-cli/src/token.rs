//! `boing token` -- Boing-native fungible token deploy / mint / transfer / balance.
//!
//! Uses only Boing primitives and the canonical **reference fungible template**
//! (`boing_execution::reference_fungible_template_bytecode`, `docs/BOING-REFERENCE-TOKEN.md`).
//! No EVM / Solana / third-party chain runtime is involved: bytecode is Boing VM, transactions are
//! bincode `SignedTransaction` (Ed25519) submitted via `boing_submitTransaction`, and balances are
//! read with `boing_getContractStorage` at `holder ^ REF_FUNGIBLE_BALANCE_XOR`.
//!
//! Signer: 32-byte Ed25519 secret seed (hex) from `--secret-hex` or env `BOING_SECRET_HEX`
//! (same variable the tutorial scripts use). `--dry-run` prints signed tx hex without submitting.

use boing_execution::{
    encode_approve_calldata, encode_mint_first_calldata, encode_transfer_calldata,
    ref_fungible_allowance_key, ref_fungible_allowance_key_v3,
    reference_fungible_template_bytecode, reference_fungible_template_v2_bytecode,
    reference_fungible_template_v3_bytecode, reference_fungible_template_v4_bytecode,
    reference_fungible_template_v5_bytecode, REF_FUNGIBLE_BALANCE_XOR,
};
use boing_primitives::{
    nonce_derived_contract_address, AccessList, AccountId, SignedTransaction, Transaction,
    TransactionPayload,
};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

/// QA purpose category for fungible deploys (`QUALITY-ASSURANCE-NETWORK.md`).
pub const TOKEN_PURPOSE: &str = "token";

/// Reference fungible template version: `v4` (default), `v2`, `v3` (Blake3 keys), or `v1` (retired).
///
/// **New deploys:** v4 (v2 that faults on every rejected call, security review M3), so a
/// successful receipt means the transfer or mint happened. v2 stays available for tooling that
/// expects it; v3 only after `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT`. v1 remains parseable for
/// forensics (audit #61 item 24). v4 shares v2's selectors, balance and allowance layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenVersion(pub u8);

impl std::str::FromStr for TokenVersion {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().trim_start_matches(['v', 'V']) {
            "1" => Ok(TokenVersion(1)),
            "2" => Ok(TokenVersion(2)),
            "3" => Ok(TokenVersion(3)),
            "4" => Ok(TokenVersion(4)),
            "5" => Ok(TokenVersion(5)),
            _ => Err(format!(
                "invalid token version `{s}` (expected v1, v2, v3, v4 or v5)"
            )),
        }
    }
}

impl TokenVersion {
    /// Template for new deploys.
    pub const DEFAULT: TokenVersion = TokenVersion(4);

    pub fn bytecode(self) -> Vec<u8> {
        match self.0 {
            1 => reference_fungible_template_bytecode(),
            3 => reference_fungible_template_v3_bytecode(),
            4 => reference_fungible_template_v4_bytecode(),
            5 => reference_fungible_template_v5_bytecode(),
            _ => reference_fungible_template_v2_bytecode(),
        }
    }

    /// Refuse known-broken templates for new deploys: v1 (self-transfer credits without
    /// debiting) and v3 (XOR balance keys can be aimed at its hashed allowance slots once Blake3 is
    /// live, GHSA-rc7f-6m44-f4j9; the SDK refuses it too).
    pub fn assert_deployable(self) -> anyhow::Result<()> {
        if self.0 == 1 {
            anyhow::bail!(
                "token template v1 is retired (known self-transfer mint bug); deploy with --version v5 (after Blake3 activation) or v4"
            );
        }
        if self.0 == 3 {
            anyhow::bail!(
                "token template v3 is retired (XOR balance keys can forge allowances, GHSA-rc7f-6m44-f4j9); deploy with --version v5"
            );
        }
        Ok(())
    }

    /// Deploy payload: for v2, v4 and v5 the runtime wrapped in the `0xFD` init that sets
    /// admin = deployer inside the deploy and, with `amount > 0`, mints the fixed supply to `mint_to`
    /// in the same transaction (audit 2026-12-13, M1: a separate `mint_first` could be front-run by
    /// anyone who calls the predictable token address first). Retired v1/v3 (never deployable, kept
    /// for forensics) return the raw runtime.
    pub fn deploy_bytecode(self, mint_to: &AccountId, amount: u128) -> Vec<u8> {
        boing_execution::reference_fungible_deploy_bytecode(self.0, mint_to, amount)
            .unwrap_or_else(|| self.bytecode())
    }

    pub fn allowance_key(self, owner: &AccountId, spender: &AccountId) -> [u8; 32] {
        match self.0 {
            3 => ref_fungible_allowance_key_v3(owner, spender),
            5 => boing_execution::ref_fungible_v5_allowance_key(owner, spender),
            _ => ref_fungible_allowance_key(owner, spender),
        }
    }
}

pub fn parse_account(s: &str) -> anyhow::Result<AccountId> {
    let b = hex::decode(s.trim().trim_start_matches("0x"))
        .map_err(|e| anyhow::anyhow!("invalid account hex: {e}"))?;
    let arr: [u8; 32] = b
        .try_into()
        .map_err(|_| anyhow::anyhow!("account id must be 32 bytes (64 hex chars)"))?;
    Ok(AccountId(arr))
}

pub fn parse_signing_key(s: &str) -> anyhow::Result<SigningKey> {
    let b = hex::decode(s.trim().trim_start_matches("0x"))
        .map_err(|_| anyhow::anyhow!("secret must be hex"))?;
    let arr: [u8; 32] = b
        .try_into()
        .map_err(|_| anyhow::anyhow!("secret must be a 32-byte Ed25519 seed (64 hex chars)"))?;
    Ok(SigningKey::from_bytes(&arr))
}

pub fn resolve_signing_key(
    arg: Option<String>,
    file: Option<String>,
) -> anyhow::Result<SigningKey> {
    let s = crate::secrets::read_secret_string(
        arg,
        file,
        "BOING_SECRET_HEX",
        "BOING_SECRET_FILE",
        "signer secret",
    )?;
    parse_signing_key(&s)
}

pub fn account_of(key: &SigningKey) -> AccountId {
    AccountId(key.verifying_key().to_bytes())
}

pub fn hex_account(a: &AccountId) -> String {
    format!("0x{}", hex::encode(a.0))
}

/// Balance slot of `holder` for a token whose installed code is `code`: hashed keys for fungible v5 /
/// wBOING v2 and secured v3, the secured XOR mask for secured v1 / v2, else the reference fungible
/// XOR key (v1..v4, wBOING v1).
pub fn balance_storage_key_for_code(code: &[u8], holder: &AccountId) -> [u8; 32] {
    use boing_execution::reference_fungible_secured::{
        ref_sec_v3_balance_key, reference_fungible_secured_runtime_bytecode,
        reference_fungible_secured_runtime_bytecode_v2,
        reference_fungible_secured_runtime_bytecode_v3, REF_SECURED_BALANCE_XOR,
    };
    if code == reference_fungible_template_v5_bytecode().as_slice()
        || code == boing_execution::wrapped_boing_v2_bytecode().as_slice()
    {
        return boing_execution::ref_fungible_v5_balance_key(holder);
    }
    if code == reference_fungible_secured_runtime_bytecode_v3().as_slice() {
        return ref_sec_v3_balance_key(holder);
    }
    if code == reference_fungible_secured_runtime_bytecode().as_slice()
        || code == reference_fungible_secured_runtime_bytecode_v2().as_slice()
    {
        let mut k = [0u8; 32];
        for (i, b) in k.iter_mut().enumerate() {
            *b = holder.0[i] ^ REF_SECURED_BALANCE_XOR[i];
        }
        return k;
    }
    balance_storage_key(holder)
}

/// Storage key of `holder`'s balance in the reference fungible template (XOR layout, v1..v4).
pub fn balance_storage_key(holder: &AccountId) -> [u8; 32] {
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = holder.0[i] ^ REF_FUNGIBLE_BALANCE_XOR[i];
    }
    k
}

/// Decode a 32-byte big-endian storage word into `u128` (errors if the high 16 bytes are non-zero).
pub fn decode_balance_word(hex_word: &str) -> anyhow::Result<u128> {
    let b = hex::decode(hex_word.trim().trim_start_matches("0x"))
        .map_err(|e| anyhow::anyhow!("invalid storage word hex: {e}"))?;
    if b.len() != 32 {
        anyhow::bail!("storage word must be 32 bytes, got {}", b.len());
    }
    if b[..16].iter().any(|x| *x != 0) {
        anyhow::bail!("balance exceeds u128");
    }
    let mut lo = [0u8; 16];
    lo.copy_from_slice(&b[16..]);
    Ok(u128::from_be_bytes(lo))
}

fn sign(tx: Transaction, key: &SigningKey) -> SignedTransaction {
    SignedTransaction::new(tx, key)
}

fn with_access_list(mut tx: Transaction) -> Transaction {
    tx.access_list = tx.suggested_parallel_access_list();
    tx
}

/// Signed `ContractDeployWithPurposeAndMetadata` for the default reference fungible template (**v4**).
#[allow(dead_code)] // tests / back-compat helper
pub fn build_deploy_tx(
    key: &SigningKey,
    nonce: u64,
    name: Option<String>,
    symbol: Option<String>,
) -> SignedTransaction {
    build_deploy_tx_versioned(key, nonce, name, symbol, TokenVersion::DEFAULT)
}

/// Deploy tx for the chosen template version with no supply yet: the deploy init makes the
/// deployer admin, and only the deployer can `mint_first` later.
pub fn build_deploy_tx_versioned(
    key: &SigningKey,
    nonce: u64,
    name: Option<String>,
    symbol: Option<String>,
    version: TokenVersion,
) -> SignedTransaction {
    build_deploy_tx_with_supply(key, nonce, name, symbol, version, None)
}

/// Deploy tx that also mints `(to, amount)` inside the deploy (admin = deployer, mint-once spent).
pub fn build_deploy_tx_with_supply(
    key: &SigningKey,
    nonce: u64,
    name: Option<String>,
    symbol: Option<String>,
    version: TokenVersion,
    mint: Option<(AccountId, u128)>,
) -> SignedTransaction {
    let (to, amount) = mint.unwrap_or((AccountId([0; 32]), 0));
    let tx = with_access_list(Transaction {
        nonce,
        sender: account_of(key),
        payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
            bytecode: version.deploy_bytecode(&to, amount),
            purpose_category: TOKEN_PURPOSE.to_string(),
            description_hash: None,
            asset_name: name,
            asset_symbol: symbol,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    });
    sign(tx, key)
}

pub fn build_call_tx(
    key: &SigningKey,
    nonce: u64,
    contract: AccountId,
    calldata: Vec<u8>,
) -> SignedTransaction {
    let tx = with_access_list(Transaction {
        nonce,
        sender: account_of(key),
        payload: TransactionPayload::ContractCall { contract, calldata },
        access_list: AccessList::default(),
    });
    sign(tx, key)
}

pub fn build_mint_tx(
    key: &SigningKey,
    nonce: u64,
    token: AccountId,
    to: AccountId,
    amount: u128,
) -> SignedTransaction {
    build_call_tx(key, nonce, token, encode_mint_first_calldata(&to, amount))
}

pub fn build_transfer_tx(
    key: &SigningKey,
    nonce: u64,
    token: AccountId,
    to: AccountId,
    amount: u128,
) -> SignedTransaction {
    build_call_tx(key, nonce, token, encode_transfer_calldata(&to, amount))
}

/// Refuse `transfer` to the signer itself: reference fungible **v1**, the secured template v1 and LP share v1
/// credit the recipient without debiting when `to == caller` (balance doubling). On v2 it is a
/// no-op, and on v4 it fails the transaction, so refusing is always safe.
pub fn check_not_self_transfer(sender: &AccountId, to: &AccountId) -> anyhow::Result<()> {
    if sender == to {
        anyhow::bail!(
            "refusing self-transfer (--to is the signer): v1 reference tokens double the balance on self-transfer (known bug); it is a no-op on v2"
        );
    }
    Ok(())
}

/// v2 / v4 `approve(spender, amount)` (overwrites the allowance).
pub fn build_approve_tx(
    key: &SigningKey,
    nonce: u64,
    token: AccountId,
    spender: AccountId,
    amount: u128,
) -> SignedTransaction {
    build_call_tx(key, nonce, token, encode_approve_calldata(&spender, amount))
}

pub fn encode_signed(stx: &SignedTransaction) -> anyhow::Result<String> {
    Ok(format!("0x{}", hex::encode(bincode::serialize(stx)?)))
}

pub fn validate_metadata(name: &Option<String>, symbol: &Option<String>) -> anyhow::Result<()> {
    if let Some(n) = name {
        if n.len() > TransactionPayload::MAX_ASSET_NAME_LEN {
            anyhow::bail!(
                "name exceeds {} bytes",
                TransactionPayload::MAX_ASSET_NAME_LEN
            );
        }
    }
    if let Some(s) = symbol {
        if s.len() > TransactionPayload::MAX_ASSET_SYMBOL_LEN {
            anyhow::bail!(
                "symbol exceeds {} bytes",
                TransactionPayload::MAX_ASSET_SYMBOL_LEN
            );
        }
    }
    Ok(())
}

// --- RPC ---

pub(crate) async fn rpc(rpc_url: &str, method: &str, params: Value) -> anyhow::Result<Value> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let resp = reqwest::Client::new()
        .post(rpc_url)
        .json(&body)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("cannot reach {rpc_url}: {e}. Run `boing dev` first."))?;
    let v: Value = resp.json().await?;
    if let Some(err) = v.get("error") {
        anyhow::bail!("{method} failed: {err}");
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

async fn fetch_nonce(rpc_url: &str, account: &AccountId) -> anyhow::Result<u64> {
    let r = rpc(rpc_url, "boing_getAccount", json!([hex_account(account)])).await?;
    Ok(r.get("nonce").and_then(Value::as_u64).unwrap_or(0))
}

pub(crate) async fn submit(
    rpc_url: &str,
    stx: &SignedTransaction,
    dry_run: bool,
) -> anyhow::Result<()> {
    let hex_tx = encode_signed(stx)?;
    let id = format!("0x{}", hex::encode(stx.tx.id().0));
    if dry_run {
        println!("  tx_id {id}");
        println!("  signed {hex_tx}");
        return Ok(());
    }
    match rpc(rpc_url, "boing_submitTransaction", json!([hex_tx])).await {
        Ok(v) => {
            // Current nodes return the real id; older ones returned "ok" (ignored).
            if let Some(h) = v.get("tx_hash").and_then(|h| h.as_str()) {
                if h.starts_with("0x") && !h.eq_ignore_ascii_case(&id) {
                    eprintln!("  warning: node reported tx_hash {h}, expected {id}");
                }
            }
            println!("  submitted tx_id {id}")
        }
        // Same signed bytes already in the mempool (e.g. gateway fan-out raced P2P gossip): it was accepted.
        Err(e) if is_already_in_mempool(&e.to_string()) => {
            println!("  submitted tx_id {id} (already pending in mempool)")
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// The node's duplicate-signed-payload rejection (`-32000`, `data.reason = "already_in_mempool"`).
pub(crate) fn is_already_in_mempool(err: &str) -> bool {
    err.contains("already_in_mempool") || err.contains("Duplicate transaction")
}

pub(crate) async fn nonce_for(
    rpc_url: &str,
    key: &SigningKey,
    nonce: Option<u64>,
) -> anyhow::Result<u64> {
    match nonce {
        Some(n) => Ok(n),
        None => fetch_nonce(rpc_url, &account_of(key)).await,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn deploy(
    rpc_url: &str,
    secret: Option<String>,
    secret_file: Option<String>,
    name: Option<String>,
    symbol: Option<String>,
    initial_supply: Option<u128>,
    mint_to: Option<String>,
    nonce: Option<u64>,
    dry_run: bool,
    version: TokenVersion,
) -> anyhow::Result<()> {
    version.assert_deployable()?;
    validate_metadata(&name, &symbol)?;
    let key = resolve_signing_key(secret, secret_file)?;
    let me = account_of(&key);
    let n = nonce_for(rpc_url, &key, nonce).await?;
    let token = nonce_derived_contract_address(&me, n);
    println!(
        "Deploying Boing reference fungible token (template v{})",
        version.0
    );
    println!("  deployer {}", hex_account(&me));
    println!("  token    {}", hex_account(&token));
    let mint = match initial_supply.filter(|s| *s > 0) {
        Some(supply) => {
            let to = match mint_to {
                Some(s) => parse_account(&s)?,
                None => me,
            };
            println!(
                "  supply   {supply} to {} (minted inside the deploy)",
                hex_account(&to)
            );
            Some((to, supply))
        }
        None => None,
    };
    submit(
        rpc_url,
        &build_deploy_tx_with_supply(&key, n, name, symbol, version, mint),
        dry_run,
    )
    .await?;
    if mint.is_some() {
        println!("Note: the whole fixed supply exists from the deploy on; no further mint_first is possible.");
    } else {
        println!(
            "Note: you are the admin from the deploy on. Mint the fixed supply once with `boing token mint`."
        );
    }
    Ok(())
}

pub struct TokenActionSigner {
    pub secret: Option<String>,
    pub secret_file: Option<String>,
    pub nonce: Option<u64>,
    pub dry_run: bool,
}

pub async fn mint(
    rpc_url: &str,
    signer: TokenActionSigner,
    token: &str,
    to: Option<String>,
    amount: u128,
) -> anyhow::Result<()> {
    let key = resolve_signing_key(signer.secret, signer.secret_file)?;
    let token = parse_account(token)?;
    let to = match to {
        Some(s) => parse_account(&s)?,
        None => account_of(&key),
    };
    let n = nonce_for(rpc_url, &key, signer.nonce).await?;
    submit(
        rpc_url,
        &build_mint_tx(&key, n, token, to, amount),
        signer.dry_run,
    )
    .await
}

pub async fn transfer(
    rpc_url: &str,
    signer: TokenActionSigner,
    token: &str,
    to: &str,
    amount: u128,
) -> anyhow::Result<()> {
    if amount == 0 {
        anyhow::bail!("amount must be > 0");
    }
    let key = resolve_signing_key(signer.secret, signer.secret_file)?;
    let (token, to) = (parse_account(token)?, parse_account(to)?);
    check_not_self_transfer(&account_of(&key), &to)?;
    let n = nonce_for(rpc_url, &key, signer.nonce).await?;
    submit(
        rpc_url,
        &build_transfer_tx(&key, n, token, to, amount),
        signer.dry_run,
    )
    .await
}

pub async fn balance(rpc_url: &str, token: &str, holder: &str) -> anyhow::Result<()> {
    let (token, holder) = (parse_account(token)?, parse_account(holder)?);
    // The installed code decides the slot layout (hashed-key templates since December 2026).
    let c = rpc(
        rpc_url,
        "boing_getContractCode",
        json!([hex_account(&token)]),
    )
    .await?;
    let code_hex = c
        .as_str()
        .or_else(|| c.get("bytecode").and_then(Value::as_str))
        .or_else(|| c.get("code").and_then(Value::as_str))
        .unwrap_or("");
    let code = hex::decode(code_hex.trim_start_matches("0x")).unwrap_or_default();
    let key = format!(
        "0x{}",
        hex::encode(balance_storage_key_for_code(&code, &holder))
    );
    let r = rpc(
        rpc_url,
        "boing_getContractStorage",
        json!([hex_account(&token), key]),
    )
    .await?;
    let word = r
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("unexpected boing_getContractStorage result: {r}"))?;
    println!("{}", decode_balance_word(word)?);
    Ok(())
}

/// `boing token approve` (templates v2, v3, v4).
pub async fn approve(
    rpc_url: &str,
    signer: TokenActionSigner,
    token: &str,
    spender: &str,
    amount: u128,
) -> anyhow::Result<()> {
    let key = resolve_signing_key(signer.secret, signer.secret_file)?;
    let (token, spender) = (parse_account(token)?, parse_account(spender)?);
    let n = nonce_for(rpc_url, &key, signer.nonce).await?;
    submit(
        rpc_url,
        &build_approve_tx(&key, n, token, spender, amount),
        signer.dry_run,
    )
    .await
}

/// `boing token allowance`: read `allowance[owner][spender]` from storage using the
/// key layout of the token's template version (v3 uses Blake3 keys).
pub async fn allowance(
    rpc_url: &str,
    token: &str,
    owner: &str,
    spender: &str,
    version: TokenVersion,
) -> anyhow::Result<()> {
    let token = parse_account(token)?;
    let (owner, spender) = (parse_account(owner)?, parse_account(spender)?);
    let key = format!("0x{}", hex::encode(version.allowance_key(&owner, &spender)));
    let r = rpc(
        rpc_url,
        "boing_getContractStorage",
        json!([hex_account(&token), key]),
    )
    .await?;
    let word = r
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("unexpected boing_getContractStorage result: {r}"))?;
    println!("{}", decode_balance_word(word)?);
    Ok(())
}

pub fn print_bytecode(version: TokenVersion) {
    if version.0 == 1 {
        eprintln!(
            "warning: token template v1 is retired for new deploys (self-transfer mint bug); use v4"
        );
    }
    println!("0x{}", hex::encode(version.bytecode()));
}

/// Test helper: apply a token deploy like the VM does. A `0xFD` payload runs its init as the
/// deployer against the new address (Blake3 active) and installs the returned runtime.
#[cfg(test)]
pub(crate) fn install_deploy(
    state: &mut boing_state::StateStore,
    stx: &SignedTransaction,
) -> Result<AccountId, String> {
    use boing_execution::{Interpreter, VmExecutionContext};
    let id = nonce_derived_contract_address(&stx.tx.sender, stx.tx.nonce);
    let bytecode = match &stx.tx.payload {
        TransactionPayload::ContractDeployWithPurpose { bytecode, .. }
        | TransactionPayload::ContractDeployWithPurposeAndMetadata { bytecode, .. } => {
            bytecode.clone()
        }
        p => return Err(format!("not a deploy: {p:?}")),
    };
    state.insert(boing_primitives::Account {
        id,
        state: Default::default(),
    });
    if bytecode.first() != Some(&boing_primitives::CONTRACT_DEPLOY_INIT_CODE_MARKER) {
        state.set_contract_code(id, bytecode);
        return Ok(id);
    }
    let cp = state.checkpoint();
    let mut it = Interpreter::new(bytecode[1..].to_vec(), 5_000_000);
    let ctx = VmExecutionContext {
        block_height: 260_000,
        block_timestamp: 1,
        native_value: true,
        vm_hardening: true,
        blake3_opcode: true,
        jump_strict: true,
        qa_canonical: false,
        execution_safety: false,
    };
    match it.run_with_qa(
        stx.tx.sender,
        id,
        &[],
        state,
        &boing_qa::RuleRegistry::new(),
        ctx,
    ) {
        Ok(_) => {
            let rt = it.return_data.ok_or("init returned no runtime")?;
            state.set_contract_code(id, rt);
            Ok(id)
        }
        Err(e) => {
            state.revert(cp);
            Err(format!("{e:?}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_execution::Interpreter;
    use boing_state::StateStore;

    /// Dry runs must never touch the network: point at a live listener and assert nothing connects.
    #[test]
    fn dry_run_submit_never_calls_rpc() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let stx = build_deploy_tx(&key(9), 0, Some("Dry".into()), Some("DRY".into()));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(submit(&url, &stx, true))
            .expect("dry run is offline");
        assert!(
            listener.accept().is_err(),
            "dry run opened a connection to the RPC"
        );
        // Control: a real submit does connect (and fails, since nobody answers JSON-RPC).
        let _ = rt.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_millis(300),
                submit(&url, &stx, false),
            )
            .await
        });
        assert!(
            listener.accept().is_ok(),
            "non-dry submit should reach the RPC"
        );
    }

    #[test]
    fn duplicate_mempool_error_is_treated_as_accepted() {
        let e = r#"boing_submitTransaction failed: {"code":-32000,"data":{"reason":"already_in_mempool"},"message":"Duplicate transaction"}"#;
        assert!(is_already_in_mempool(e));
        assert!(!is_already_in_mempool(
            r#"boing_submitTransaction failed: {"code":-32000,"message":"insufficient balance"}"#
        ));
    }

    fn key(b: u8) -> SigningKey {
        SigningKey::from_bytes(&[b; 32])
    }

    fn try_run(state: &mut StateStore, stx: &SignedTransaction) -> Result<(), String> {
        let TransactionPayload::ContractCall { contract, calldata } = &stx.tx.payload else {
            panic!("expected call");
        };
        let code = state.get_contract_code(contract).expect("code").clone();
        let mut it = Interpreter::new(code, 5_000_000);
        it.run(stx.tx.sender, *contract, calldata, state)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    }

    fn run(state: &mut StateStore, stx: &SignedTransaction) {
        try_run(state, stx).unwrap();
    }

    fn bal(state: &StateStore, token: &AccountId, who: &AccountId) -> u128 {
        let w = state.get_contract_storage(token, &balance_storage_key(who));
        decode_balance_word(&hex::encode(w)).unwrap()
    }

    #[test]
    fn deploy_tx_is_signed_token_purpose_with_metadata() {
        let k = key(7);
        let stx = build_deploy_tx(&k, 3, Some("Boing Test".into()), Some("BTST".into()));
        stx.verify().expect("valid signature");
        assert_eq!(stx.tx.nonce, 3);
        match &stx.tx.payload {
            TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode,
                purpose_category,
                asset_symbol,
                create2_salt,
                ..
            } => {
                // v4 runtime behind the admin-setting deploy init (no supply).
                assert_eq!(
                    bytecode,
                    &TokenVersion(4).deploy_bytecode(&AccountId([0; 32]), 0)
                );
                assert_eq!(
                    bytecode[0],
                    boing_primitives::CONTRACT_DEPLOY_INIT_CODE_MARKER
                );
                assert_eq!(purpose_category, "token");
                assert_eq!(asset_symbol.as_deref(), Some("BTST"));
                assert!(create2_salt.is_none());
            }
            p => panic!("unexpected payload {p:?}"),
        }
        assert!(TokenVersion(1).assert_deployable().is_err());
        assert!(TokenVersion(2).assert_deployable().is_ok());
        assert!(TokenVersion(4).assert_deployable().is_ok());
        assert!(TokenVersion(3).assert_deployable().is_err());
        assert!(TokenVersion(5).assert_deployable().is_ok());
        assert!(stx.tx.access_list_covers_parallel_suggestion());
        let hex_tx = encode_signed(&stx).unwrap();
        let back = SignedTransaction::from_bincode(&hex::decode(&hex_tx[2..]).unwrap()).unwrap();
        assert_eq!(back, stx);
    }

    #[test]
    fn token_versions_and_v2_approve_allowance() {
        assert_eq!("v2".parse::<TokenVersion>().unwrap(), TokenVersion(2));
        assert_eq!("1".parse::<TokenVersion>().unwrap(), TokenVersion(1));
        assert_eq!("v3".parse::<TokenVersion>().unwrap(), TokenVersion(3));
        assert_eq!(
            TokenVersion(1).bytecode(),
            reference_fungible_template_bytecode()
        );
        assert_eq!(
            TokenVersion(2).bytecode(),
            reference_fungible_template_v2_bytecode()
        );
        let (k, sp) = (key(1), AccountId([0x0c; 32]));
        let me = account_of(&k);
        let mut st = StateStore::new();
        let stx = build_deploy_tx_versioned(&k, 0, None, Some("V2".into()), TokenVersion(2));
        let token = install_deploy(&mut st, &stx).unwrap();
        assert_eq!(token, nonce_derived_contract_address(&me, 0));
        run(&mut st, &build_mint_tx(&k, 1, token, me, 500));
        run(&mut st, &build_approve_tx(&k, 2, token, sp, 70));
        let allw = |s: &StateStore| {
            let w = s.get_contract_storage(&token, &ref_fungible_allowance_key(&me, &sp));
            decode_balance_word(&hex::encode(w)).unwrap()
        };
        assert_eq!(allw(&st), 70);
        run(&mut st, &build_approve_tx(&k, 3, token, sp, 5));
        assert_eq!(allw(&st), 5, "approve overwrites");
        // v2 fixes v1's self-transfer double credit.
        run(&mut st, &build_transfer_tx(&k, 4, token, me, 100));
        assert_eq!(bal(&st, &token, &me), 500);
    }

    /// v4 is the default: same selectors and storage as v2, but a rejected call fails the
    /// transaction instead of reporting success with nothing moved (security review M3).
    #[test]
    fn v4_is_default_and_rejections_fail() {
        assert_eq!("v4".parse::<TokenVersion>().unwrap(), TokenVersion(4));
        assert_eq!(TokenVersion::DEFAULT, TokenVersion(4));
        assert_eq!(
            TokenVersion(4).bytecode(),
            reference_fungible_template_v4_bytecode()
        );
        assert_eq!(
            TokenVersion(4).allowance_key(&AccountId([1; 32]), &AccountId([2; 32])),
            ref_fungible_allowance_key(&AccountId([1; 32]), &AccountId([2; 32]))
        );
        let (k, bob) = (key(3), AccountId([0x0b; 32]));
        let me = account_of(&k);
        let mut st = StateStore::new();
        let stx = build_deploy_tx(&k, 0, None, Some("V4".into()));
        let token = install_deploy(&mut st, &stx).unwrap();
        assert_eq!(token, nonce_derived_contract_address(&me, 0));
        run(&mut st, &build_mint_tx(&k, 1, token, me, 100));
        run(&mut st, &build_transfer_tx(&k, 2, token, bob, 40));
        assert_eq!(bal(&st, &token, &me), 60);
        assert_eq!(bal(&st, &token, &bob), 40);
        // Overdraw and a second mint fault instead of silently succeeding.
        assert!(try_run(&mut st, &build_transfer_tx(&k, 3, token, bob, 1_000)).is_err());
        assert!(try_run(&mut st, &build_mint_tx(&k, 4, token, me, 1)).is_err());
        assert_eq!(bal(&st, &token, &me), 60);
    }

    #[test]
    fn allowance_key_follows_template_version() {
        let (o, s) = (AccountId([0x11; 32]), AccountId([0x22; 32]));
        assert_eq!(
            TokenVersion(2).allowance_key(&o, &s),
            ref_fungible_allowance_key(&o, &s)
        );
        assert_eq!(
            TokenVersion(3).allowance_key(&o, &s),
            ref_fungible_allowance_key_v3(&o, &s)
        );
        assert_ne!(
            TokenVersion(3).allowance_key(&o, &s),
            ref_fungible_allowance_key(&o, &s)
        );
        // Cross-check vector shared with boing-sdk tests/boingToken.test.ts.
        assert_eq!(
            hex::encode(TokenVersion(3).allowance_key(&o, &s)),
            "7ec66f40318cfc99cf099251fe58c28f5545143870ba5ecdb2d02fa86951530c"
        );
    }

    #[test]
    fn self_transfer_is_refused() {
        let me = account_of(&key(7));
        assert!(check_not_self_transfer(&me, &me).is_err());
        assert!(check_not_self_transfer(&me, &AccountId([1; 32])).is_ok());
    }

    #[test]
    fn parse_helpers() {
        assert!(parse_account("0x12").is_err());
        let a = parse_account(&"ab".repeat(32)).unwrap();
        assert_eq!(a.0, [0xab; 32]);
        let k = parse_signing_key(&format!("0x{}", "07".repeat(32))).unwrap();
        assert_eq!(account_of(&k), account_of(&key(7)));
        assert!(parse_signing_key("zz").is_err());
        assert_eq!(
            decode_balance_word(&format!("0x{}{:032x}", "00".repeat(16), 42u128)).unwrap(),
            42
        );
        assert!(decode_balance_word(&"ff".repeat(32)).is_err());
        assert!(validate_metadata(&None, &Some("X".repeat(64))).is_err());
    }

    #[test]
    fn end_to_end_deploy_mint_transfer_balance_on_boing_vm() {
        let deployer = key(1);
        let me = account_of(&deployer);
        let bob = account_of(&key(2));
        let token = nonce_derived_contract_address(&me, 0);

        let mut state = StateStore::new();
        // v2 semantics on purpose: rejected calls are silent no-ops (v4 faults; see v4 test).
        let deploy =
            build_deploy_tx_versioned(&deployer, 0, None, Some("TKN".into()), TokenVersion(2));
        assert_eq!(install_deploy(&mut state, &deploy).unwrap(), token);

        run(
            &mut state,
            &build_mint_tx(&deployer, 1, token, me, 1_000_000),
        );
        assert_eq!(bal(&state, &token, &me), 1_000_000);

        run(
            &mut state,
            &build_transfer_tx(&deployer, 2, token, bob, 250_000),
        );
        assert_eq!(bal(&state, &token, &me), 750_000);
        assert_eq!(bal(&state, &token, &bob), 250_000);

        // Fixed supply: a second mint is a no-op.
        run(&mut state, &build_mint_tx(&deployer, 3, token, me, 5));
        assert_eq!(bal(&state, &token, &me), 750_000);

        // Overdraft transfer is rejected (balances unchanged).
        run(
            &mut state,
            &build_transfer_tx(&key(2), 0, token, me, 250_001),
        );
        assert_eq!(bal(&state, &token, &bob), 250_000);
    }

    #[test]
    fn template_passes_protocol_qa_as_token() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let r = check_contract_deploy_full(
            &reference_fungible_template_bytecode(),
            Some(TOKEN_PURPOSE),
            None,
            &RuleRegistry::new(),
        );
        assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
    }

    /// Audit 2026-12-13: `boing token balance` follows the installed code, and v5 allowances use the
    /// hashed key.
    #[test]
    fn audit_balance_and_allowance_keys_follow_template() {
        use boing_execution::reference_fungible_secured::{
            ref_sec_v3_balance_key, reference_fungible_secured_runtime_bytecode_v2,
            reference_fungible_secured_runtime_bytecode_v3, REF_SECURED_BALANCE_XOR,
        };
        let h = AccountId([0x42; 32]);
        let s = AccountId([0x43; 32]);
        assert_eq!(
            balance_storage_key_for_code(&reference_fungible_template_v5_bytecode(), &h),
            boing_execution::ref_fungible_v5_balance_key(&h)
        );
        assert_eq!(
            balance_storage_key_for_code(&boing_execution::wrapped_boing_v2_bytecode(), &h),
            boing_execution::ref_fungible_v5_balance_key(&h)
        );
        assert_eq!(
            balance_storage_key_for_code(&reference_fungible_secured_runtime_bytecode_v3(), &h),
            ref_sec_v3_balance_key(&h)
        );
        let mut sec = [0u8; 32];
        for i in 0..32 {
            sec[i] = h.0[i] ^ REF_SECURED_BALANCE_XOR[i];
        }
        assert_eq!(
            balance_storage_key_for_code(&reference_fungible_secured_runtime_bytecode_v2(), &h),
            sec
        );
        assert_eq!(
            balance_storage_key_for_code(&reference_fungible_template_v4_bytecode(), &h),
            balance_storage_key(&h)
        );
        assert_eq!(
            TokenVersion(5).allowance_key(&h, &s),
            boing_execution::ref_fungible_v5_allowance_key(&h, &s)
        );
        assert_eq!(
            "v5".parse::<TokenVersion>().unwrap().bytecode(),
            reference_fungible_template_v5_bytecode()
        );
    }

    /// Audit 2026-12-13 (M1): `token deploy --initial-supply` used to send the deploy and a separate
    /// `mint_first`, and v2/v4/v5 made the first caller admin, so anyone who called the predictable
    /// token address between the two took the supply. The deploy now sets the admin and mints in one
    /// transaction, for every deployable version.
    #[test]
    fn audit_deploy_with_supply_mints_inside_the_deploy() {
        let k = key(5);
        let me = account_of(&k);
        let (bob, carol) = (key(6), AccountId([0xca; 32]));
        for v in [2u8, 4, 5] {
            let mut st = StateStore::new();
            let stx = build_deploy_tx_with_supply(
                &k,
                0,
                None,
                Some("SUP".into()),
                TokenVersion(v),
                Some((carol, 9_000)),
            );
            let TransactionPayload::ContractDeployWithPurposeAndMetadata { bytecode, .. } =
                &stx.tx.payload
            else {
                panic!("deploy");
            };
            assert_eq!(
                bytecode,
                &boing_execution::reference_fungible_deploy_bytecode(v, &carol, 9_000).unwrap()
            );
            let token = install_deploy(&mut st, &stx).unwrap();
            let code = st.get_contract_code(&token).unwrap().clone();
            assert_eq!(code, TokenVersion(v).bytecode(), "v{v}: runtime installed");
            let key_of = |h: &AccountId| balance_storage_key_for_code(&code, h);
            let bal_of = |st: &StateStore, h: &AccountId| {
                decode_balance_word(&hex::encode(st.get_contract_storage(&token, &key_of(h))))
                    .unwrap()
            };
            assert_eq!(bal_of(&st, &carol), 9_000, "v{v}");
            assert_eq!(
                st.get_contract_storage(&token, &boing_execution::ref_fungible_admin_key()),
                me.0,
                "v{v}: admin = deployer"
            );
            // A would-be front-runner can neither take the admin nor mint.
            let _ = try_run_b3(&mut st, &build_approve_tx(&bob, 0, token, carol, 0));
            let _ = try_run_b3(&mut st, &build_mint_tx(&bob, 1, token, account_of(&bob), 1));
            assert_eq!(bal_of(&st, &account_of(&bob)), 0, "v{v}");
            assert_eq!(
                st.get_contract_storage(&token, &boing_execution::ref_fungible_admin_key()),
                me.0,
                "v{v}"
            );
        }
    }

    /// Without a supply the deploy still fixes the admin: a front-running call after it does not
    /// take the mint, and the deployer mints later.
    #[test]
    fn audit_deploy_without_supply_fixes_the_admin() {
        let k = key(8);
        let me = account_of(&k);
        let bob = key(9);
        for v in [2u8, 4, 5] {
            let mut st = StateStore::new();
            let token = install_deploy(
                &mut st,
                &build_deploy_tx_versioned(&k, 0, None, None, TokenVersion(v)),
            )
            .unwrap();
            let _ = try_run_b3(&mut st, &build_approve_tx(&bob, 0, token, me, 0));
            let _ = try_run_b3(
                &mut st,
                &build_mint_tx(&bob, 1, token, account_of(&bob), 50),
            );
            assert_eq!(
                st.get_contract_storage(&token, &boing_execution::ref_fungible_admin_key()),
                me.0,
                "v{v}"
            );
            try_run_b3(&mut st, &build_mint_tx(&k, 1, token, me, 50)).unwrap();
            let code = st.get_contract_code(&token).unwrap().clone();
            let w = st.get_contract_storage(&token, &balance_storage_key_for_code(&code, &me));
            assert_eq!(decode_balance_word(&hex::encode(w)).unwrap(), 50, "v{v}");
        }
    }

    /// Strict call with the Blake3 opcode active (v5 needs it).
    fn try_run_b3(state: &mut StateStore, stx: &SignedTransaction) -> Result<(), String> {
        use boing_execution::VmExecutionContext;
        let TransactionPayload::ContractCall { contract, calldata } = &stx.tx.payload else {
            panic!("expected call");
        };
        let cp = state.checkpoint();
        let code = state.get_contract_code(contract).expect("code").clone();
        let mut it = Interpreter::new(code, 5_000_000);
        let ctx = VmExecutionContext {
            block_height: 260_000,
            block_timestamp: 1,
            native_value: true,
            vm_hardening: true,
            blake3_opcode: true,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        it.run_with_qa(
            stx.tx.sender,
            *contract,
            calldata,
            state,
            &boing_qa::RuleRegistry::new(),
            ctx,
        )
        .map(|_| ())
        .map_err(|e| {
            state.revert(cp);
            format!("{e:?}")
        })
    }
}
