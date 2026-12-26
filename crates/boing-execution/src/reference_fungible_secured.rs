//! **Secured** reference fungible: `0xFD` **init** + runtime enforcing deny-list, pause, caps,
//! anti-bot window, per-sender cooldown, and optional transfer-unlock height.
//!
//! Calldata matches [`reference_token`](crate::reference_token) for **`transfer`** / **`mint_first`** (96 bytes).
//! Admin selectors (same layout): **`0x03`** set deny, **`0x04`** set pause, **`0x05`** renounce admin,
//! **`0x07`** set transfer-unlock height (u64 in amount word low 8 bytes).
//!
//! See `docs/BOING-REFERENCE-TOKEN.md`.

use boing_primitives::CONTRACT_DEPLOY_INIT_CODE_MARKER;

use crate::bytecode::Opcode;
use crate::reference_token::{amount_word, selector_word, SELECTOR_MINT_FIRST, SELECTOR_TRANSFER};

/// Admin: deny / freeze `to` (amount word low byte zero = clear, non-zero = set).
pub const SELECTOR_SET_DENY: u8 = 0x03;
/// Admin: pause (amount all-zero = unpause, else pause).
pub const SELECTOR_SET_PAUSE: u8 = 0x04;
/// Admin: clear admin (irreversible).
pub const SELECTOR_RENOUNCE_ADMIN: u8 = 0x05;
/// Admin: minimum block height before transfers (u64 BE in amount low 8 bytes). Requires [`FLAG_TRANSFER_UNLOCK`].
pub const SELECTOR_SET_TRANSFER_UNLOCK: u8 = 0x07;

pub const REF_SECURED_BALANCE_XOR: [u8; 32] =
    *b"BOING_REFSECURED_BAL___\x00\x00\x00\x00\x00\x00\x00\x00\x00";
pub const REF_SECURED_DENY_XOR: [u8; 32] =
    *b"BOING_REFSECURED_DENY__\x00\x00\x00\x00\x00\x00\x00\x00\x00";
pub const REF_SECURED_COOLDOWN_XOR: [u8; 32] =
    *b"BOING_REFSECURED_COOL__\x00\x00\x00\x00\x00\x00\x00\x00\x00";

#[must_use]
pub fn ref_sec_admin_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc1;
    k
}
#[must_use]
pub fn ref_sec_mint_once_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc2;
    k
}
#[must_use]
pub fn ref_sec_flags_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc3;
    k
}
#[must_use]
pub fn ref_sec_max_tx_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc4;
    k
}
#[must_use]
pub fn ref_sec_max_wallet_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc5;
    k
}
#[must_use]
pub fn ref_sec_paused_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc6;
    k
}
#[must_use]
pub fn ref_sec_anti_bot_end_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc7;
    k
}
#[must_use]
pub fn ref_sec_anti_bot_max_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc8;
    k
}
#[must_use]
pub fn ref_sec_cooldown_secs_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xc9;
    k
}
#[must_use]
pub fn ref_sec_xfer_unlock_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    k[31] = 0xca;
    k
}

pub const FLAG_DENYLIST: u32 = 0x01;
pub const FLAG_MAX_TX: u32 = 0x02;
pub const FLAG_MAX_WALLET: u32 = 0x04;
pub const FLAG_ANTI_BOT: u32 = 0x08;
pub const FLAG_COOLDOWN: u32 = 0x10;
pub const FLAG_NO_MINT: u32 = 0x20;
pub const FLAG_TRANSFER_UNLOCK: u32 = 0x40;

/// Baked into init bytecode; see flag constants.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ReferenceFungibleSecuredConfig {
    pub flags: u32,
    pub max_tx: u128,
    pub max_wallet: u128,
    pub anti_bot_extra_blocks: u64,
    pub anti_bot_max_amount: u128,
    pub cooldown_secs: u64,
    pub transfer_unlock_height: u64,
    pub initial_paused: bool,
}

impl ReferenceFungibleSecuredConfig {
    /// Pinned SDK / docs default: enforcement flags off (admin set in init; same rough UX as minimal fungible).
    #[must_use]
    pub fn pinned_public_default() -> Self {
        Self::default()
    }
}

const MEM_SCRATCH_SEL: u64 = 384;
const MEM_SCRATCH_TO: u64 = 352;
const MEM_SCRATCH_AMT: u64 = 416;
const MEM_OLD_BAL: u64 = 448;
const MEM_BAL_TO: u64 = 480;
const MEM_NEW_TO: u64 = 512;
const MEM_NEW_C: u64 = 544;
const MEM_KEY_CALLER: u64 = 576;
const MEM_KEY_TO: u64 = 608;
const MEM_TMP_A: u64 = 640;
const MEM_TMP_B: u64 = 672;

use crate::hashed_keys::{emit_hashed_account_key_raw, hashed_account_key, tag_word};

fn push32(code: &mut Vec<u8>, w: &[u8; 32]) {
    code.push(Opcode::Push32 as u8);
    code.extend_from_slice(w);
}

fn word_u64(n: u64) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[24..32].copy_from_slice(&n.to_be_bytes());
    w
}

fn word_u32(n: u32) -> [u8; 32] {
    let mut w = [0u8; 32];
    w[28..32].copy_from_slice(&n.to_be_bytes());
    w
}

fn patch_push32_dest(code: &mut [u8], push32_opcode_at: usize, dest: usize) {
    code[push32_opcode_at + 1..push32_opcode_at + 33].copy_from_slice(&word_u64(dest as u64));
}

fn mask_low_byte() -> [u8; 32] {
    let mut m = [0u8; 32];
    m[31] = 0xff;
    m
}

fn word_one() -> [u8; 32] {
    let mut w = [0u8; 32];
    w[31] = 1;
    w
}

fn word_zero() -> [u8; 32] {
    [0u8; 32]
}

/// `JumpI` to patched dest if `(flags & mask) == 0` (skip guarded block when flag off).
fn emit_skip_unless_flag(code: &mut Vec<u8>, mask: u32) -> usize {
    push32(code, &ref_sec_flags_key());
    code.push(Opcode::SLoad as u8);
    push32(code, &word_u32(mask));
    code.push(Opcode::And as u8);
    code.push(Opcode::IsZero as u8);
    let at = code.len();
    push32(code, &[0u8; 32]);
    code.push(Opcode::JumpI as u8);
    at
}

/// Runtime only (stored after init `RETURN`).
///
/// **Known bug (pinned, unchanged):** `transfer` to the caller credits without debiting, so the
/// balance doubles. Use the `_v2` builders for new deployments.
#[must_use]
pub fn reference_fungible_secured_runtime_bytecode() -> Vec<u8> {
    secured_runtime(false, false, false)
}

/// v2 runtime: identical to v1 except `transfer(to == caller)` is a no-op.
#[must_use]
pub fn reference_fungible_secured_runtime_bytecode_v2() -> Vec<u8> {
    secured_runtime(true, false, false)
}

/// v3 runtime: v2 with **hashed, domain-separated per-account keys** (GHSA-2774-c9f3-w5xh). In v1/v2
/// a balance slot is `holder ^ REF_SECURED_BALANCE_XOR`, so two transfers to crafted recipients
/// overwrite the admin and set the pause flag. v3 keys balances, denylist entries and cooldowns as
/// `BLAKE3(pad32(tag) ‖ account)` ([`ref_sec_v3_balance_key`] and friends); configuration slots are
/// v2's. Needs the Blake3 opcode (testnet height 260,000).
///
/// v3 also enforces the transfer-unlock height as documented: with [`FLAG_TRANSFER_UNLOCK`] set,
/// `transfer` is refused while `block_height < unlock_height` and allowed from that height on.
/// (v1/v2 are pinned unchanged and apply the comparison the other way round: transfers pass only
/// *before* the configured height; do not use their transfer-unlock flag.)
#[must_use]
pub fn reference_fungible_secured_runtime_bytecode_v3() -> Vec<u8> {
    secured_runtime(true, true, true)
}

/// v3 deploy payload (`0xFD` || init returning the v3 runtime). Same init as v1/v2.
#[must_use]
pub fn reference_fungible_secured_deploy_bytecode_v3(
    config: &ReferenceFungibleSecuredConfig,
) -> Vec<u8> {
    let rt = reference_fungible_secured_runtime_bytecode_v3();
    let init = reference_fungible_secured_init_bytecode(config, &rt);
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(init);
    out
}

/// [`reference_fungible_secured_deploy_bytecode_v3`] with the pinned public default config.
#[must_use]
pub fn reference_fungible_secured_pinned_default_deploy_bytecode_v3() -> Vec<u8> {
    reference_fungible_secured_deploy_bytecode_v3(
        &ReferenceFungibleSecuredConfig::pinned_public_default(),
    )
}

/// Secured v3 mapping tags.
pub const REF_SECURED_V3_BALANCE_TAG: [u8; 32] = tag_word(b"BOING_REF_SECURED_BAL_V3");
pub const REF_SECURED_V3_DENY_TAG: [u8; 32] = tag_word(b"BOING_REF_SECURED_DENY_V3");
pub const REF_SECURED_V3_COOLDOWN_TAG: [u8; 32] = tag_word(b"BOING_REF_SECURED_COOLDOWN_V3");

/// Secured v3 balance slot.
#[must_use]
pub fn ref_sec_v3_balance_key(holder: &boing_primitives::AccountId) -> [u8; 32] {
    hashed_account_key(&REF_SECURED_V3_BALANCE_TAG, holder)
}
/// Secured v3 denylist slot.
#[must_use]
pub fn ref_sec_v3_deny_key(holder: &boing_primitives::AccountId) -> [u8; 32] {
    hashed_account_key(&REF_SECURED_V3_DENY_TAG, holder)
}
/// Secured v3 cooldown slot.
#[must_use]
pub fn ref_sec_v3_cooldown_key(holder: &boing_primitives::AccountId) -> [u8; 32] {
    hashed_account_key(&REF_SECURED_V3_COOLDOWN_TAG, holder)
}

/// Hash preimage scratch for v3 keys (above every runtime scratch word).
const MEM_HASH: u64 = 1024;

/// Replace the account on top of the stack with its slot: `account ^ xor` (v1/v2) or the hashed key.
fn emit_sec_key(c: &mut Vec<u8>, hashed: bool, xor: &[u8; 32], tag: &[u8; 32]) {
    if hashed {
        emit_hashed_account_key_raw(c, tag, MEM_HASH);
    } else {
        push32(c, xor);
        c.push(Opcode::Xor as u8);
    }
}

/// v2 deploy payload (`0xFD` || init returning the v2 runtime).
#[must_use]
pub fn reference_fungible_secured_deploy_bytecode_v2(
    config: &ReferenceFungibleSecuredConfig,
) -> Vec<u8> {
    let rt = reference_fungible_secured_runtime_bytecode_v2();
    let init = reference_fungible_secured_init_bytecode(config, &rt);
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(init);
    out
}

/// [`reference_fungible_secured_deploy_bytecode_v2`] with the pinned public default config.
#[must_use]
pub fn reference_fungible_secured_pinned_default_deploy_bytecode_v2() -> Vec<u8> {
    reference_fungible_secured_deploy_bytecode_v2(
        &ReferenceFungibleSecuredConfig::pinned_public_default(),
    )
}

/// `unlock_from_height`: transfer-unlock means "transfers allowed from the configured height"
/// (v3). `false` keeps the pinned v1/v2 bytecode byte-for-byte.
fn secured_runtime(self_transfer_guard: bool, hashed: bool, unlock_from_height: bool) -> Vec<u8> {
    let mut c = Vec::new();

    push32(&mut c, &word_u64(0));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &mask_low_byte());
    c.push(Opcode::And as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MStore as u8);

    // ----- mint_first -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_MINT_FIRST));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let fix_skip_mint = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    let p_nm = emit_skip_unless_flag(&mut c, FLAG_NO_MINT);
    c.push(Opcode::Stop as u8);
    let after_nm = c.len();
    patch_push32_dest(&mut c, p_nm, after_nm);

    push32(&mut c, &ref_sec_mint_once_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::IsZero as u8);
    c.push(Opcode::IsZero as u8);
    let fix_mint_used = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let fix_na = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(32));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MStore as u8);
    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::IsZero as u8);
    let fix_mz = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MLoad as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_BALANCE_XOR,
        &REF_SECURED_V3_BALANCE_TAG,
    );
    c.push(Opcode::SLoad as u8);
    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Add as u8);
    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Lt as u8);
    let fix_mov = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MLoad as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_BALANCE_XOR,
        &REF_SECURED_V3_BALANCE_TAG,
    );
    c.push(Opcode::SStore as u8);

    push32(&mut c, &word_one());
    push32(&mut c, &ref_sec_mint_once_key());
    c.push(Opcode::SStore as u8);
    c.push(Opcode::Stop as u8);

    let mint_abort = c.len();
    patch_push32_dest(&mut c, fix_mint_used, mint_abort);
    patch_push32_dest(&mut c, fix_na, mint_abort);
    patch_push32_dest(&mut c, fix_mz, mint_abort);
    patch_push32_dest(&mut c, fix_mov, mint_abort);
    c.push(Opcode::Stop as u8);

    let after_mint = c.len();
    patch_push32_dest(&mut c, fix_skip_mint, after_mint);

    // ----- transfer -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_TRANSFER));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let fix_skip_xfer = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    if self_transfer_guard {
        // v2: `to == caller` is a no-op (v1 credits without debiting -> balance doubles).
        push32(&mut c, &word_u64(32));
        c.push(Opcode::MLoad as u8);
        c.push(Opcode::Caller as u8);
        c.push(Opcode::Eq as u8);
        c.push(Opcode::IsZero as u8);
        let fix_not_self = c.len();
        push32(&mut c, &[0u8; 32]);
        c.push(Opcode::JumpI as u8);
        c.push(Opcode::Stop as u8);
        let off_not_self = c.len();
        patch_push32_dest(&mut c, fix_not_self, off_not_self);
    }

    push32(&mut c, &ref_sec_paused_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::IsZero as u8);
    let fj_pause = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let xfer_go = c.len();
    patch_push32_dest(&mut c, fj_pause, xfer_go);

    let pd = emit_skip_unless_flag(&mut c, FLAG_DENYLIST);
    c.push(Opcode::Caller as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_DENY_XOR,
        &REF_SECURED_V3_DENY_TAG,
    );
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::IsZero as u8);
    let okc = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let ad = c.len();
    patch_push32_dest(&mut c, okc, ad);
    patch_push32_dest(&mut c, pd, ad);

    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::IsZero as u8);
    let fxz = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(32));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MStore as u8);
    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MStore as u8);

    let pd2 = emit_skip_unless_flag(&mut c, FLAG_DENYLIST);
    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MLoad as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_DENY_XOR,
        &REF_SECURED_V3_DENY_TAG,
    );
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::IsZero as u8);
    let okt = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let ad2 = c.len();
    patch_push32_dest(&mut c, okt, ad2);
    patch_push32_dest(&mut c, pd2, ad2);

    let pu = emit_skip_unless_flag(&mut c, FLAG_TRANSFER_UNLOCK);
    c.push(Opcode::BlockHeight as u8);
    push32(&mut c, &ref_sec_xfer_unlock_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Lt as u8);
    if unlock_from_height {
        // Continue only when !(block_height < unlock_height), i.e. the unlock height is reached.
        c.push(Opcode::IsZero as u8);
    }
    let uok = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let au = c.len();
    patch_push32_dest(&mut c, uok, au);
    patch_push32_dest(&mut c, pu, au);

    // anti-bot: if height < end_block then amount <= anti_bot_max
    let pab = emit_skip_unless_flag(&mut c, FLAG_ANTI_BOT);
    c.push(Opcode::BlockHeight as u8);
    push32(&mut c, &ref_sec_anti_bot_end_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Lt as u8);
    let ab_need = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    let ab_skip = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::Jump as u8);
    let ab_cap = c.len();
    patch_push32_dest(&mut c, ab_need, ab_cap);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &ref_sec_anti_bot_max_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Gt as u8);
    c.push(Opcode::IsZero as u8);
    let ab_ok = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let ab_after = c.len();
    patch_push32_dest(&mut c, ab_ok, ab_after);
    patch_push32_dest(&mut c, ab_skip, ab_after);
    patch_push32_dest(&mut c, pab, ab_after);

    let pmt = emit_skip_unless_flag(&mut c, FLAG_MAX_TX);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &ref_sec_max_tx_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Gt as u8);
    c.push(Opcode::IsZero as u8);
    let mt_ok = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let amtx = c.len();
    patch_push32_dest(&mut c, mt_ok, amtx);
    patch_push32_dest(&mut c, pmt, amtx);

    let pcd = emit_skip_unless_flag(&mut c, FLAG_COOLDOWN);
    c.push(Opcode::Caller as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_COOLDOWN_XOR,
        &REF_SECURED_V3_COOLDOWN_TAG,
    );
    c.push(Opcode::SLoad as u8);
    push32(&mut c, &word_u64(MEM_TMP_A));
    c.push(Opcode::MStore as u8);
    push32(&mut c, &word_u64(MEM_TMP_A));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::IsZero as u8);
    let cd_first = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_u64(MEM_TMP_A));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &ref_sec_cooldown_secs_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Add as u8);
    push32(&mut c, &word_u64(MEM_TMP_B));
    c.push(Opcode::MStore as u8);
    c.push(Opcode::Timestamp as u8);
    push32(&mut c, &word_u64(MEM_TMP_B));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Lt as u8);
    c.push(Opcode::IsZero as u8);
    let cd_ok = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let acd = c.len();
    patch_push32_dest(&mut c, cd_ok, acd);
    let acd2 = c.len();
    patch_push32_dest(&mut c, cd_first, acd2);
    patch_push32_dest(&mut c, pcd, acd2);

    c.push(Opcode::Caller as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_BALANCE_XOR,
        &REF_SECURED_V3_BALANCE_TAG,
    );
    push32(&mut c, &word_u64(MEM_KEY_CALLER));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_SCRATCH_TO));
    c.push(Opcode::MLoad as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_BALANCE_XOR,
        &REF_SECURED_V3_BALANCE_TAG,
    );
    push32(&mut c, &word_u64(MEM_KEY_TO));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_KEY_CALLER));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::SLoad as u8);
    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Lt as u8);
    let fu = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(MEM_KEY_TO));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::SLoad as u8);
    push32(&mut c, &word_u64(MEM_BAL_TO));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_BAL_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Add as u8);
    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MStore as u8);

    let pmw = emit_skip_unless_flag(&mut c, FLAG_MAX_WALLET);
    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &ref_sec_max_wallet_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Gt as u8);
    c.push(Opcode::IsZero as u8);
    let mw_ok = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Stop as u8);
    let amw = c.len();
    patch_push32_dest(&mut c, mw_ok, amw);
    patch_push32_dest(&mut c, pmw, amw);

    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_BAL_TO));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Lt as u8);
    let fo = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);

    push32(&mut c, &word_u64(MEM_OLD_BAL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_SCRATCH_AMT));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::Sub as u8);
    push32(&mut c, &word_u64(MEM_NEW_C));
    c.push(Opcode::MStore as u8);

    push32(&mut c, &word_u64(MEM_NEW_C));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_KEY_CALLER));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::SStore as u8);

    push32(&mut c, &word_u64(MEM_NEW_TO));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &word_u64(MEM_KEY_TO));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::SStore as u8);

    let p8 = emit_skip_unless_flag(&mut c, FLAG_COOLDOWN);
    c.push(Opcode::Timestamp as u8);
    c.push(Opcode::Caller as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_COOLDOWN_XOR,
        &REF_SECURED_V3_COOLDOWN_TAG,
    );
    c.push(Opcode::SStore as u8);
    let a8 = c.len();
    patch_push32_dest(&mut c, p8, a8);

    c.push(Opcode::Stop as u8);

    let xab = c.len();
    patch_push32_dest(&mut c, fu, xab);
    patch_push32_dest(&mut c, fo, xab);
    c.push(Opcode::Stop as u8);

    let xzd = c.len();
    patch_push32_dest(&mut c, fxz, xzd);
    c.push(Opcode::Stop as u8);

    // Not `transfer`: fall through to admin handlers (do not STOP here — that would skip admin ops).
    let after_xfer_dispatch = c.len();
    patch_push32_dest(&mut c, fix_skip_xfer, after_xfer_dispatch);

    // ----- admin: set_deny -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_SET_DENY));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let sd0 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let sd1 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::IsZero as u8);
    let sd_clr = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_one());
    let sd_j = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::Jump as u8);
    let sd_clear_val = c.len();
    patch_push32_dest(&mut c, sd_clr, sd_clear_val);
    push32(&mut c, &word_zero());
    let sd_join = c.len();
    patch_push32_dest(&mut c, sd_j, sd_join);
    push32(&mut c, &word_u64(32));
    c.push(Opcode::MLoad as u8);
    emit_sec_key(
        &mut c,
        hashed,
        &REF_SECURED_DENY_XOR,
        &REF_SECURED_V3_DENY_TAG,
    );
    c.push(Opcode::SStore as u8);
    c.push(Opcode::Stop as u8);
    let sd_ab = c.len();
    patch_push32_dest(&mut c, sd1, sd_ab);
    c.push(Opcode::Stop as u8);
    let sd_a2 = c.len();
    patch_push32_dest(&mut c, sd0, sd_a2);

    // ----- set_pause -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_SET_PAUSE));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let sp0 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let sp1 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    c.push(Opcode::IsZero as u8);
    let sp_u = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_one());
    let sp_j = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::Jump as u8);
    let sp_unpause_val = c.len();
    patch_push32_dest(&mut c, sp_u, sp_unpause_val);
    push32(&mut c, &word_zero());
    let sp_join = c.len();
    patch_push32_dest(&mut c, sp_j, sp_join);
    push32(&mut c, &ref_sec_paused_key());
    c.push(Opcode::SStore as u8);
    c.push(Opcode::Stop as u8);
    let sp_ab = c.len();
    patch_push32_dest(&mut c, sp1, sp_ab);
    c.push(Opcode::Stop as u8);
    let sp_a2 = c.len();
    patch_push32_dest(&mut c, sp0, sp_a2);

    // ----- renounce admin -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_RENOUNCE_ADMIN));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let r0 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let r1 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_zero());
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SStore as u8);
    c.push(Opcode::Stop as u8);
    let r_ab = c.len();
    patch_push32_dest(&mut c, r1, r_ab);
    c.push(Opcode::Stop as u8);
    let r_a2 = c.len();
    patch_push32_dest(&mut c, r0, r_a2);

    // ----- set_transfer_unlock -----
    push32(&mut c, &word_u64(MEM_SCRATCH_SEL));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &selector_word(SELECTOR_SET_TRANSFER_UNLOCK));
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let su0 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SLoad as u8);
    c.push(Opcode::Eq as u8);
    c.push(Opcode::IsZero as u8);
    let su1 = c.len();
    push32(&mut c, &[0u8; 32]);
    c.push(Opcode::JumpI as u8);
    push32(&mut c, &word_u64(64));
    c.push(Opcode::MLoad as u8);
    push32(&mut c, &ref_sec_xfer_unlock_key());
    c.push(Opcode::SStore as u8);
    c.push(Opcode::Stop as u8);
    let su_ab = c.len();
    patch_push32_dest(&mut c, su1, su_ab);
    c.push(Opcode::Stop as u8);
    let su_a2 = c.len();
    patch_push32_dest(&mut c, su0, su_a2);

    c.push(Opcode::Stop as u8);
    c
}

fn emit_runtime_to_memory(code: &mut Vec<u8>, runtime: &[u8]) {
    let mut rt = runtime.to_vec();
    while !rt.len().is_multiple_of(32) {
        rt.push(0);
    }
    let mut off = 0usize;
    for ch in rt.as_chunks::<32>().0 {
        let mut w = [0u8; 32];
        w.copy_from_slice(ch);
        push32(code, &w);
        push32(code, &word_u64(off as u64));
        code.push(Opcode::MStore as u8);
        off += 32;
    }
}

/// Init body only (**without** `0xFD` marker).
#[must_use]
pub fn reference_fungible_secured_init_bytecode(
    config: &ReferenceFungibleSecuredConfig,
    runtime: &[u8],
) -> Vec<u8> {
    let mut c = Vec::new();
    c.push(Opcode::Caller as u8);
    push32(&mut c, &ref_sec_admin_key());
    c.push(Opcode::SStore as u8);

    c.push(Opcode::BlockHeight as u8);
    push32(&mut c, &word_u64(config.anti_bot_extra_blocks));
    c.push(Opcode::Add as u8);
    push32(&mut c, &ref_sec_anti_bot_end_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &word_u32(config.flags));
    push32(&mut c, &ref_sec_flags_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &amount_word(config.max_tx));
    push32(&mut c, &ref_sec_max_tx_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &amount_word(config.max_wallet));
    push32(&mut c, &ref_sec_max_wallet_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &amount_word(config.anti_bot_max_amount));
    push32(&mut c, &ref_sec_anti_bot_max_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &word_u64(config.cooldown_secs));
    push32(&mut c, &ref_sec_cooldown_secs_key());
    c.push(Opcode::SStore as u8);

    push32(&mut c, &word_u64(config.transfer_unlock_height));
    push32(&mut c, &ref_sec_xfer_unlock_key());
    c.push(Opcode::SStore as u8);

    if config.initial_paused {
        push32(&mut c, &word_one());
    } else {
        push32(&mut c, &word_zero());
    }
    push32(&mut c, &ref_sec_paused_key());
    c.push(Opcode::SStore as u8);

    emit_runtime_to_memory(&mut c, runtime);
    push32(&mut c, &word_u64(runtime.len() as u64));
    push32(&mut c, &word_u64(0));
    c.push(Opcode::Return as u8);
    c.push(Opcode::Stop as u8);
    c
}

/// Full deploy payload: **`0xFD` || init** (init `RETURN`s runtime).
#[must_use]
pub fn reference_fungible_secured_deploy_bytecode(
    config: &ReferenceFungibleSecuredConfig,
) -> Vec<u8> {
    let rt = reference_fungible_secured_runtime_bytecode();
    let init = reference_fungible_secured_init_bytecode(config, &rt);
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(init);
    out
}

/// [`reference_fungible_secured_deploy_bytecode`] with [`ReferenceFungibleSecuredConfig::pinned_public_default`].
#[must_use]
pub fn reference_fungible_secured_pinned_default_deploy_bytecode() -> Vec<u8> {
    reference_fungible_secured_deploy_bytecode(
        &ReferenceFungibleSecuredConfig::pinned_public_default(),
    )
}

/// Encode admin **set_deny** calldata (`to`, `set_nonzero`).
#[must_use]
pub fn encode_secured_set_deny_calldata(to: &boing_primitives::AccountId, set: bool) -> Vec<u8> {
    let mut v = selector_word(SELECTOR_SET_DENY).to_vec();
    v.extend_from_slice(&to.0);
    v.extend_from_slice(&amount_word(if set { 1 } else { 0 }));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::Account;
    use boing_state::StateStore;

    use crate::interpreter::VmExecutionContext;
    use crate::reference_token::encode_mint_first_calldata;
    use crate::reference_token::encode_transfer_calldata;
    use crate::vm::Vm;

    fn xor_bal_key(holder: &boing_primitives::AccountId) -> [u8; 32] {
        let mut k = [0u8; 32];
        for i in 0..32 {
            k[i] = holder.0[i] ^ REF_SECURED_BALANCE_XOR[i];
        }
        k
    }

    #[test]
    fn secured_deploy_bytecode_passes_protocol_qa() {
        let code = reference_fungible_secured_pinned_default_deploy_bytecode();
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let registry = RuleRegistry::new();
        let r = check_contract_deploy_full(&code, Some("token"), None, &registry);
        assert!(matches!(r, QaResult::Allow), "got {:?}", r);
    }

    #[test]
    fn secured_default_mint_and_transfer_under_vm() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let deployer = boing_primitives::AccountId(key.verifying_key().to_bytes());
        let bob = boing_primitives::AccountId([0xbbu8; 32]);

        let mut state = StateStore::new();
        state.insert(Account {
            id: deployer,
            state: boing_primitives::AccountState {
                balance: 10_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let deploy_bc = reference_fungible_secured_pinned_default_deploy_bytecode();
        let vm = Vm::new();
        let deploy_tx = boing_primitives::Transaction {
            nonce: 0,
            sender: deployer,
            payload: boing_primitives::TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: deploy_bc,
                purpose_category: "token".to_string(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: boing_primitives::AccessList::default(),
        };
        let ctx = VmExecutionContext {
            block_height: 10,
            block_timestamp: 1_700_000_000,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        vm.execute_with_context(&deploy_tx, &mut state, ctx)
            .unwrap();
        let token = boing_primitives::nonce_derived_contract_address(&deployer, 0);

        let call_mint = boing_primitives::Transaction {
            nonce: 1,
            sender: deployer,
            payload: boing_primitives::TransactionPayload::ContractCall {
                contract: token,
                calldata: encode_mint_first_calldata(&deployer, 1_000),
            },
            access_list: boing_primitives::AccessList::default(),
        };
        vm.execute_with_context(&call_mint, &mut state, ctx)
            .unwrap();

        let call_xfer = boing_primitives::Transaction {
            nonce: 2,
            sender: deployer,
            payload: boing_primitives::TransactionPayload::ContractCall {
                contract: token,
                calldata: encode_transfer_calldata(&bob, 100),
            },
            access_list: boing_primitives::AccessList::default(),
        };
        vm.execute_with_context(&call_xfer, &mut state, ctx)
            .unwrap();

        let b_bob = state.get_contract_storage(&token, &xor_bal_key(&bob));
        assert_eq!(&b_bob[16..32], &100u128.to_be_bytes());
    }

    #[test]
    fn secured_deny_blocks_inbound_transfer() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let deployer = boing_primitives::AccountId(key.verifying_key().to_bytes());
        let bob = boing_primitives::AccountId([0xbbu8; 32]);

        let cfg = ReferenceFungibleSecuredConfig {
            flags: FLAG_DENYLIST,
            ..Default::default()
        };
        let deploy_bc = reference_fungible_secured_deploy_bytecode(&cfg);

        let mut state = StateStore::new();
        state.insert(Account {
            id: deployer,
            state: boing_primitives::AccountState {
                balance: 10_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let vm = Vm::new();
        let ctx = VmExecutionContext {
            block_height: 1,
            block_timestamp: 1_000,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        let deploy_tx = boing_primitives::Transaction {
            nonce: 0,
            sender: deployer,
            payload: boing_primitives::TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: deploy_bc,
                purpose_category: "token".to_string(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: boing_primitives::AccessList::default(),
        };
        vm.execute_with_context(&deploy_tx, &mut state, ctx)
            .unwrap();
        let token = boing_primitives::nonce_derived_contract_address(&deployer, 0);

        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 1,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_mint_first_calldata(&deployer, 1_000),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            ctx,
        )
        .unwrap();

        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 2,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_secured_set_deny_calldata(&bob, true),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            ctx,
        )
        .unwrap();

        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 3,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_transfer_calldata(&bob, 10),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            ctx,
        )
        .unwrap();
        assert_eq!(
            state.get_contract_storage(&token, &xor_bal_key(&bob)),
            word_zero(),
            "denied inbound transfer must not credit recipient"
        );
    }

    #[test]
    fn secured_anti_bot_caps_amount_in_window() {
        use ed25519_dalek::SigningKey;
        use rand::rngs::OsRng;

        let key = SigningKey::generate(&mut OsRng);
        let deployer = boing_primitives::AccountId(key.verifying_key().to_bytes());
        let bob = boing_primitives::AccountId([0xccu8; 32]);

        let cfg = ReferenceFungibleSecuredConfig {
            flags: FLAG_ANTI_BOT,
            anti_bot_extra_blocks: 100,
            anti_bot_max_amount: 50,
            ..Default::default()
        };
        let deploy_bc = reference_fungible_secured_deploy_bytecode(&cfg);

        let mut state = StateStore::new();
        state.insert(Account {
            id: deployer,
            state: boing_primitives::AccountState {
                balance: 10_000_000,
                nonce: 0,
                stake: 0,
                ..Default::default()
            },
        });

        let vm = Vm::new();
        let deploy_h = 1_000u64;
        let ctx = VmExecutionContext {
            block_height: deploy_h,
            block_timestamp: 2_000,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        let deploy_tx = boing_primitives::Transaction {
            nonce: 0,
            sender: deployer,
            payload: boing_primitives::TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: deploy_bc,
                purpose_category: "token".to_string(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: boing_primitives::AccessList::default(),
        };
        vm.execute_with_context(&deploy_tx, &mut state, ctx)
            .unwrap();
        let token = boing_primitives::nonce_derived_contract_address(&deployer, 0);

        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 1,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_mint_first_calldata(&deployer, 1_000),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            ctx,
        )
        .unwrap();

        let mid = VmExecutionContext {
            block_height: deploy_h + 50,
            block_timestamp: 3_000,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 2,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_transfer_calldata(&bob, 99),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            mid,
        )
        .unwrap();
        assert_eq!(
            state.get_contract_storage(&token, &xor_bal_key(&bob)),
            word_zero(),
            "anti-bot cap must block oversized transfer (contract STOP is still Ok)"
        );

        vm.execute_with_context(
            &boing_primitives::Transaction {
                nonce: 3,
                sender: deployer,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: token,
                    calldata: encode_transfer_calldata(&bob, 40),
                },
                access_list: boing_primitives::AccessList::default(),
            },
            &mut state,
            mid,
        )
        .unwrap();
        let b_bob = state.get_contract_storage(&token, &xor_bal_key(&bob));
        assert_eq!(&b_bob[16..32], &40u128.to_be_bytes());
    }

    // ---- v3 (hashed keys) ----

    struct S3 {
        vm: Vm,
        st: StateStore,
        token: boing_primitives::AccountId,
        nonces: std::collections::HashMap<boing_primitives::AccountId, u64>,
    }

    const ADMIN3: boing_primitives::AccountId = boing_primitives::AccountId([0xa0; 32]);
    const HOLDER3: boing_primitives::AccountId = boing_primitives::AccountId([0xb1; 32]);
    const OTHER3: boing_primitives::AccountId = boing_primitives::AccountId([0xc2; 32]);

    fn ctx3(h: u64) -> VmExecutionContext {
        VmExecutionContext {
            block_height: h,
            block_timestamp: 1_700_000_000 + h,
            native_value: false,
            vm_hardening: false,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        }
    }

    impl S3 {
        fn new(cfg: &ReferenceFungibleSecuredConfig) -> Self {
            let mut st = StateStore::new();
            for id in [ADMIN3, HOLDER3, OTHER3] {
                st.insert(Account {
                    id,
                    state: boing_primitives::AccountState {
                        balance: 10_000_000,
                        ..Default::default()
                    },
                });
            }
            let mut vm = Vm::new();
            vm.set_blake3_from(Some(1));
            let deploy = boing_primitives::Transaction {
                nonce: 0,
                sender: ADMIN3,
                payload:
                    boing_primitives::TransactionPayload::ContractDeployWithPurposeAndMetadata {
                        bytecode: reference_fungible_secured_deploy_bytecode_v3(cfg),
                        purpose_category: "token".to_string(),
                        description_hash: None,
                        asset_name: None,
                        asset_symbol: None,
                        create2_salt: None,
                    },
                access_list: boing_primitives::AccessList::default(),
            };
            vm.execute_with_context(&deploy, &mut st, ctx3(10)).unwrap();
            let mut nonces = std::collections::HashMap::new();
            nonces.insert(ADMIN3, 1);
            Self {
                vm,
                st,
                token: boing_primitives::nonce_derived_contract_address(&ADMIN3, 0),
                nonces,
            }
        }
        fn call(&mut self, who: boing_primitives::AccountId, cd: Vec<u8>, h: u64) -> bool {
            let n = self.nonces.entry(who).or_insert(0);
            let tx = boing_primitives::Transaction {
                nonce: *n,
                sender: who,
                payload: boing_primitives::TransactionPayload::ContractCall {
                    contract: self.token,
                    calldata: cd,
                },
                access_list: boing_primitives::AccessList::default(),
            };
            *n += 1;
            let cp = self.st.checkpoint();
            match self.vm.execute_with_context(&tx, &mut self.st, ctx3(h)) {
                Ok(_) => true,
                Err(_) => {
                    self.st.revert(cp);
                    self.st.get_mut(&who).unwrap().nonce += 1;
                    false
                }
            }
        }
        fn word(&self, k: &[u8; 32]) -> [u8; 32] {
            self.st.get_contract_storage(&self.token, k)
        }
        fn bal(&self, h: &boing_primitives::AccountId) -> u128 {
            u128::from_be_bytes(
                self.word(&ref_sec_v3_balance_key(h))[16..]
                    .try_into()
                    .unwrap(),
            )
        }
    }

    #[test]
    fn secured_v3_default_mint_and_transfer_on_hashed_slots() {
        let mut t = S3::new(&ReferenceFungibleSecuredConfig::pinned_public_default());
        assert!(t.call(ADMIN3, encode_mint_first_calldata(&ADMIN3, 1_000), 20));
        assert!(t.call(ADMIN3, encode_transfer_calldata(&HOLDER3, 100), 21));
        assert_eq!((t.bal(&ADMIN3), t.bal(&HOLDER3)), (900, 100));
        assert_eq!(
            t.word(&xor_bal_key(&HOLDER3)),
            [0u8; 32],
            "no XOR-layout write"
        );
    }

    #[test]
    fn secured_v3_deny_and_cooldown_use_hashed_slots() {
        let cfg = ReferenceFungibleSecuredConfig {
            flags: FLAG_DENYLIST | FLAG_COOLDOWN,
            cooldown_secs: 60,
            ..Default::default()
        };
        let mut t = S3::new(&cfg);
        assert!(t.call(ADMIN3, encode_mint_first_calldata(&ADMIN3, 1_000), 20));
        assert!(t.call(ADMIN3, encode_secured_set_deny_calldata(&OTHER3, true), 21));
        assert_ne!(t.word(&ref_sec_v3_deny_key(&OTHER3)), [0u8; 32]);
        t.call(ADMIN3, encode_transfer_calldata(&OTHER3, 5), 22);
        assert_eq!(t.bal(&OTHER3), 0, "denied recipient");
        assert!(t.call(ADMIN3, encode_transfer_calldata(&HOLDER3, 10), 23));
        assert_eq!(t.bal(&HOLDER3), 10);
        assert_ne!(t.word(&ref_sec_v3_cooldown_key(&ADMIN3)), [0u8; 32]);
    }

    /// GHSA-2774-c9f3-w5xh: the two crafted transfers that froze a v2 token leave a v3 token's
    /// admin and pause flag untouched.
    #[test]
    fn secured_v3_crafted_transfers_cannot_touch_admin_or_pause() {
        let mut t = S3::new(&ReferenceFungibleSecuredConfig::pinned_public_default());
        assert!(t.call(ADMIN3, encode_mint_first_calldata(&ADMIN3, 1_000), 20));
        assert!(t.call(ADMIN3, encode_transfer_calldata(&HOLDER3, 10), 21));
        let admin_before = t.word(&ref_sec_admin_key());
        let mut h = 30;
        for k in [ref_sec_admin_key(), ref_sec_paused_key()] {
            let mut aliased = [0u8; 32];
            for i in 0..32 {
                aliased[i] = k[i] ^ REF_SECURED_BALANCE_XOR[i];
            }
            for r in [aliased, k] {
                t.call(
                    HOLDER3,
                    encode_transfer_calldata(&boing_primitives::AccountId(r), 1),
                    h,
                );
                h += 1;
            }
        }
        assert_eq!(t.word(&ref_sec_admin_key()), admin_before);
        assert_eq!(t.word(&ref_sec_paused_key()), [0u8; 32]);
        assert!(t.call(HOLDER3, encode_transfer_calldata(&OTHER3, 1), h));
        assert_eq!(t.bal(&OTHER3), 1, "transfers still work");
    }

    /// v3 transfer-unlock: transfers are refused below the configured height and allowed from it
    /// on, also after the admin role is renounced.
    #[test]
    fn secured_v3_transfer_unlock_allows_transfers_from_the_height() {
        let cfg = ReferenceFungibleSecuredConfig {
            flags: FLAG_TRANSFER_UNLOCK,
            transfer_unlock_height: 100,
            ..Default::default()
        };
        let mut t = S3::new(&cfg);
        assert!(t.call(ADMIN3, encode_mint_first_calldata(&ADMIN3, 1_000), 20));
        t.call(ADMIN3, encode_transfer_calldata(&HOLDER3, 10), 99);
        assert_eq!(t.bal(&HOLDER3), 0, "locked below the unlock height");
        let mut renounce = selector_word(SELECTOR_RENOUNCE_ADMIN).to_vec();
        renounce.extend_from_slice(&[0u8; 64]);
        assert!(t.call(ADMIN3, renounce, 99));
        assert_eq!(t.word(&ref_sec_admin_key()), [0u8; 32], "admin renounced");
        assert!(t.call(ADMIN3, encode_transfer_calldata(&HOLDER3, 10), 100));
        assert_eq!(t.bal(&HOLDER3), 10, "unlocked at the height");
        assert!(t.call(HOLDER3, encode_transfer_calldata(&OTHER3, 4), 150));
        assert_eq!((t.bal(&HOLDER3), t.bal(&OTHER3)), (6, 4));
    }

    /// v1/v2 bytecode stays pinned: only v3 changed its transfer-unlock comparison.
    #[test]
    fn secured_v1_v2_unlock_bytecode_unchanged() {
        assert_eq!(
            reference_fungible_secured_runtime_bytecode_v2(),
            secured_runtime(true, false, false)
        );
        assert_eq!(
            reference_fungible_secured_runtime_bytecode_v3().len(),
            secured_runtime(true, true, false).len() + 1
        );
    }

    #[test]
    fn secured_v3_passes_qa_and_differs_from_v2() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let code = reference_fungible_secured_pinned_default_deploy_bytecode_v3();
        let r = check_contract_deploy_full(
            &code,
            Some("token"),
            None,
            &RuleRegistry::new().with_blake3_opcodes(true),
        );
        assert!(matches!(r, QaResult::Allow), "got {r:?}");
        assert_ne!(
            reference_fungible_secured_runtime_bytecode_v3(),
            reference_fungible_secured_runtime_bytecode_v2()
        );
    }
}
