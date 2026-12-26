//! **Reference fungible template v2** -- v1 semantics plus allowances.
//!
//! New, versioned bytecode ([`reference_fungible_template_v2_bytecode`]); the v1 template is unchanged.
//!
//! | Selector | Calldata (32-byte words) | Effect |
//! |---|---|---|
//! | `0x01` `transfer` | `to`, `amount` | As v1, except a self-transfer (`to == CALLER`) is a no-op (v1 double-credits it). |
//! | `0x02` `mint_first` | `to`, `amount` | As v1 (one-time, admin only; v2/v4 admin = first caller, v5 admin = deployer via init). |
//! | `0x08` `approve` | `spender`, `amount` | Sets (overwrites) `allowance[CALLER][spender] = amount`; returns word `1`. |
//! | `0x09` `transfer_from` | `from`, `to`, `amount` | Requires `allowance[from][CALLER] >= amount` and `balance[from] >= amount`, `amount > 0`, `from != to`; moves the balance, decrements the allowance, returns word `1`. Any failure stops with **no return data** (callers see `0`). |
//! | `0x0a` `allowance` | `owner`, `spender` | Returns the allowance word. |
//!
//! Balances use the v1 slots (`holder ^ REF_FUNGIBLE_BALANCE_XOR`). Allowance slot:
//! `(owner[0..16] ‖ spender[0..16]) ^ REF_FUNGIBLE_ALLOWANCE_XOR` -- the owner half always comes
//! from `CALLER`, so colliding with another slot needs a 2^128 search on account ids.

use boing_primitives::{AccountId, CONTRACT_DEPLOY_INIT_CODE_MARKER};

use crate::asm::{w_sel, w_u64, Asm, Label};
use crate::bytecode::Opcode;
use crate::hashed_keys::{emit_hashed_key, hashed_account_key, hashed_key, tag_word};
use crate::reference_token::{
    amount_word, ref_fungible_admin_key, ref_fungible_mint_once_key, REF_FUNGIBLE_BALANCE_XOR,
    SELECTOR_MINT_FIRST, SELECTOR_TRANSFER,
};

pub const SELECTOR_APPROVE: u8 = 0x08;
pub const SELECTOR_TRANSFER_FROM: u8 = 0x09;
pub const SELECTOR_ALLOWANCE: u8 = 0x0a;

/// XOR mask for allowance slots (ASCII `BOING_REFFUNGIBLE_ALW2`, zero-padded).
pub const REF_FUNGIBLE_ALLOWANCE_XOR: [u8; 32] =
    *b"BOING_REFFUNGIBLE_ALW2\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

/// Storage key of `allowance[owner][spender]`.
#[must_use]
pub fn ref_fungible_allowance_key(owner: &AccountId, spender: &AccountId) -> [u8; 32] {
    let mut k = [0u8; 32];
    k[..16].copy_from_slice(&owner.0[..16]);
    k[16..].copy_from_slice(&spender.0[..16]);
    for (b, x) in k.iter_mut().zip(REF_FUNGIBLE_ALLOWANCE_XOR.iter()) {
        *b ^= x;
    }
    k
}

pub fn encode_approve_calldata(spender: &AccountId, amount: u128) -> Vec<u8> {
    let mut v = w_sel(SELECTOR_APPROVE).to_vec();
    v.extend_from_slice(&spender.0);
    v.extend_from_slice(&amount_word(amount));
    v
}

pub fn encode_transfer_from_calldata(from: &AccountId, to: &AccountId, amount: u128) -> Vec<u8> {
    let mut v = w_sel(SELECTOR_TRANSFER_FROM).to_vec();
    v.extend_from_slice(&from.0);
    v.extend_from_slice(&to.0);
    v.extend_from_slice(&amount_word(amount));
    v
}

pub fn encode_allowance_calldata(owner: &AccountId, spender: &AccountId) -> Vec<u8> {
    let mut v = w_sel(SELECTOR_ALLOWANCE).to_vec();
    v.extend_from_slice(&owner.0);
    v.extend_from_slice(&spender.0);
    v
}

const M_SEL: u64 = 512;
const M_TO: u64 = 544;
const M_AMT: u64 = 576;
const M_OLD: u64 = 608;
const M_BALTO: u64 = 640;
const M_NEW: u64 = 672;
const M_KC: u64 = 704;
const M_KT: u64 = 736;
const M_FROM: u64 = 768;
const M_AKEY: u64 = 800;
const M_ALW: u64 = 832;
const M_RET: u64 = 864;
/// Hash preimage scratch (v5): tag ‖ up to two words.
const M_HASH: u64 = 1024;

fn one() -> [u8; 32] {
    w_u64(1)
}

/// Pushes `((mem[owner] >> 128) << 128 | mem[spender] >> 128) ^ ALLOWANCE_XOR` then stores it at `dst`.
fn allowance_key_to(
    a: &mut Asm,
    hashed: bool,
    owner_mem: Option<u64>,
    spender_mem: Option<u64>,
    dst: u64,
) {
    if hashed {
        for m in [owner_mem, spender_mem] {
            match m {
                Some(m) => a.mload(m),
                None => a.op(Opcode::Caller),
            };
        }
        emit_hashed_key(a, &REF_FUNGIBLE_V5_ALLOWANCE_TAG, 2, M_HASH);
        a.mstore(dst);
        return;
    }
    match owner_mem {
        Some(m) => a.mload(m),
        None => a.op(Opcode::Caller),
    };
    a.push_u(128).op(Opcode::Shr).push_u(128).op(Opcode::Shl);
    match spender_mem {
        Some(m) => a.mload(m),
        None => a.op(Opcode::Caller),
    };
    a.push_u(128).op(Opcode::Shr).op(Opcode::Or);
    a.push(&REF_FUNGIBLE_ALLOWANCE_XOR)
        .op(Opcode::Xor)
        .mstore(dst);
}

/// Balance move `from -> to` of `mem[M_AMT]` (precondition `from != to`); jumps to `fail`
/// before any write if the balance is short or the credit overflows.
fn move_balance(a: &mut Asm, hashed: bool, from_mem: Option<u64>, to_mem: u64, fail: Label) {
    match from_mem {
        Some(m) => a.mload(m),
        None => a.op(Opcode::Caller),
    };
    balance_key_of_top(a, hashed);
    a.mstore(M_KC);
    a.mload(to_mem);
    balance_key_of_top(a, hashed);
    a.mstore(M_KT);
    a.mload(M_KC).op(Opcode::SLoad).mstore(M_OLD);
    a.mload(M_OLD).mload(M_AMT).op(Opcode::Lt).jumpi(fail);
    a.mload(M_KT).op(Opcode::SLoad).mstore(M_BALTO);
    a.mload(M_BALTO).mload(M_AMT).op(Opcode::Add).mstore(M_NEW);
    a.mload(M_NEW).mload(M_BALTO).op(Opcode::Lt).jumpi(fail);
    a.mload(M_OLD)
        .mload(M_AMT)
        .op(Opcode::Sub)
        .mload(M_KC)
        .op(Opcode::SStore);
    a.mload(M_NEW).mload(M_KT).op(Opcode::SStore);
}

/// Replace the holder on top of the stack with its balance key.
fn balance_key_of_top(a: &mut Asm, hashed: bool) {
    if hashed {
        emit_hashed_key(a, &REF_FUNGIBLE_V5_BALANCE_TAG, 1, M_HASH);
    } else {
        a.push(&REF_FUNGIBLE_BALANCE_XOR).op(Opcode::Xor);
    }
}

/// Reference fungible **v2** bytecode (purpose `token`). See the module docs.
#[must_use]
pub fn reference_fungible_template_v2_bytecode() -> Vec<u8> {
    fungible_v2_family(false, false)
}

/// Reference fungible **v4** bytecode (purpose `token`): v2 with **strict failures** (security
/// review 2026-11, M3). v2 reports success (`STOP`) when `transfer`, `transfer_from` or
/// `mint_first` is rejected, so a caller that trusts call success can be fooled (for example by
/// crediting a deposit that never moved). v4 **faults** on every rejection (short balance, missing
/// allowance, zero amount, self-transfer, repeat or non-admin mint, unknown selector), which fails the
/// whole transaction, and `transfer` and `mint_first` return word `1` on success. Selectors,
/// storage layout and allowance keys are v2's, so v2 tooling reads v4 state unchanged.
#[must_use]
pub fn reference_fungible_template_v4_bytecode() -> Vec<u8> {
    fungible_v2_family(true, false)
}

/// Reference fungible **v5** bytecode (purpose `token`): v4 (strict failures, same selectors and
/// calldata) with **hashed, domain-separated storage keys** (GHSA-rc7f-6m44-f4j9). In v2/v4 a balance
/// slot is `holder ^ REF_FUNGIBLE_BALANCE_XOR`, so `transfer` to a crafted recipient credits any
/// other slot, such as a victim's allowance. v5 keys balances as
/// [`ref_fungible_v5_balance_key`] and allowances as [`ref_fungible_v5_allowance_key`], which no
/// recipient can steer onto another slot. Needs the Blake3 opcode (testnet height 260,000). Admin and
/// mint-once slots are v1's.
///
/// **No lazy admin** (audit 2026-12-13, M1): v2/v4 make the first caller admin, so when the deploy
/// and `mint_first` are separate transactions anyone who calls the predictable token address first
/// takes the mint. v5 never writes the admin slot itself; the deploy's `0xFD` init does
/// ([`reference_fungible_deploy_bytecode`]: admin = deployer, optionally minting at deploy). A v5
/// runtime deployed without that init has no admin, so `mint_first` always faults.
#[must_use]
pub fn reference_fungible_template_v5_bytecode() -> Vec<u8> {
    fungible_v2_family(true, true)
}

/// Bytes of [`reference_fungible_deploy_bytecode`]'s init before its fixed tail:
/// `PUSH32 mint_to ‖ PUSH32 amount` (after the `0xFD` marker).
pub const REF_FUNGIBLE_DEPLOY_INIT_PREFIX_LEN: usize = 66;

/// Deploy payload for reference fungible **v2, v4 or v5** that fixes the admin inside the deploy
/// transaction (audit 2026-12-13, M1): `0xFD ‖ PUSH32 mint_to ‖ PUSH32 amount ‖ tail`.
///
/// The init (where `CALLER` is the deployer) stores admin = deployer. When `amount > 0` it also
/// credits `balance[mint_to] = amount` and marks `mint_first` as used, so the whole fixed supply
/// exists from the deploy on. With `amount == 0` only the admin is set and the deployer can call
/// `mint_first` later; nobody else can. Then it returns the unchanged runtime. Returns `None` for
/// other versions (v1 and v3 are retired). `amount > 0` with `mint_to == 0` faults.
#[must_use]
pub fn reference_fungible_deploy_bytecode(
    version: u8,
    mint_to: &AccountId,
    amount: u128,
) -> Option<Vec<u8>> {
    let (runtime, hashed) = match version {
        2 => (reference_fungible_template_v2_bytecode(), false),
        4 => (reference_fungible_template_v4_bytecode(), false),
        5 => (reference_fungible_template_v5_bytecode(), true),
        _ => return None,
    };
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(fungible_init(&runtime, hashed, mint_to, amount));
    Some(out)
}

/// Init frame of [`reference_fungible_deploy_bytecode`]. Every jump target is before the runtime
/// image, so the bytes up to it depend only on `hashed` (the SDK rebuilds them byte for byte).
fn fungible_init(runtime: &[u8], hashed: bool, mint_to: &AccountId, amount: u128) -> Vec<u8> {
    let mut a = Asm::new();
    let fail = a.label();
    let copy = a.label();
    a.push(&mint_to.0).push(&amount_word(amount));
    a.mstore(M_AMT).mstore(M_TO);
    a.op(Opcode::Caller).sstore_key(&ref_fungible_admin_key());
    a.mload(M_AMT).op(Opcode::IsZero).jumpi(copy);
    a.mload(M_TO).op(Opcode::IsZero).jumpi(fail);
    a.mload(M_AMT).mload(M_TO);
    balance_key_of_top(&mut a, hashed);
    a.op(Opcode::SStore);
    a.push(&one()).sstore_key(&ref_fungible_mint_once_key());
    a.jump(copy);
    a.mark(fail);
    a.fault();
    a.mark(copy);
    let len = runtime.len() as u64;
    let mut rt = runtime.to_vec();
    rt.resize(rt.len().div_ceil(32) * 32, 0);
    for (i, ch) in rt.chunks_exact(32).enumerate() {
        let mut w = [0u8; 32];
        w.copy_from_slice(ch);
        a.push(&w).mstore(32 * i as u64);
    }
    a.push_u(len).push_u(0).op(Opcode::Return);
    a.finish()
}

/// Balance-mapping tag of fungible v5.
pub const REF_FUNGIBLE_V5_BALANCE_TAG: [u8; 32] = tag_word(b"BOING_REF_FUNGIBLE_BAL_V5");
/// Allowance-mapping tag of fungible v5.
pub const REF_FUNGIBLE_V5_ALLOWANCE_TAG: [u8; 32] = tag_word(b"BOING_REF_FUNGIBLE_ALW_V5");

/// Fungible v5 balance slot: `BLAKE3(pad32("BOING_REF_FUNGIBLE_BAL_V5") ‖ holder)`.
#[must_use]
pub fn ref_fungible_v5_balance_key(holder: &AccountId) -> [u8; 32] {
    hashed_account_key(&REF_FUNGIBLE_V5_BALANCE_TAG, holder)
}

/// Fungible v5 allowance slot: `BLAKE3(pad32("BOING_REF_FUNGIBLE_ALW_V5") ‖ owner ‖ spender)`.
#[must_use]
pub fn ref_fungible_v5_allowance_key(owner: &AccountId, spender: &AccountId) -> [u8; 32] {
    hashed_key(&REF_FUNGIBLE_V5_ALLOWANCE_TAG, &[&owner.0, &spender.0])
}

/// v2 (`strict = false`, rejections `STOP`), v4 (`strict`, rejections fault) or v5 (`strict` and
/// `hashed` keys).
fn fungible_v2_family(strict: bool, hashed: bool) -> Vec<u8> {
    let mut a = Asm::new();
    let stop = a.label();
    let init = a.label();
    let dispatch = a.label();
    let mint = a.label();
    let xfer = a.label();
    let approve = a.label();
    let xfrom = a.label();
    let allowance = a.label();

    // Lazy admin (as v1) in v2/v4. v5 has none: its deploy init sets the admin (audit M1).
    if !hashed {
        a.op(Opcode::Caller)
            .sload_key(&ref_fungible_admin_key())
            .op(Opcode::IsZero)
            .jumpi(init);
        a.jump(dispatch);
        a.mark(init);
        a.op(Opcode::Caller).sstore_key(&ref_fungible_admin_key());
    }
    a.mark(dispatch);
    a.mload(0).push(&w_u64(0xff)).op(Opcode::And).mstore(M_SEL);
    for (s, l) in [
        (SELECTOR_MINT_FIRST, mint),
        (SELECTOR_TRANSFER, xfer),
        (SELECTOR_APPROVE, approve),
        (SELECTOR_TRANSFER_FROM, xfrom),
        (SELECTOR_ALLOWANCE, allowance),
    ] {
        a.mload(M_SEL).push(&w_sel(s)).op(Opcode::Eq).jumpi(l);
    }
    a.mark(stop);
    if strict {
        a.fault();
    } else {
        a.op(Opcode::Stop);
    }

    // mint_first (v1 semantics).
    a.mark(mint);
    a.sload_key(&ref_fungible_mint_once_key())
        .op(Opcode::IsZero)
        .op(Opcode::IsZero)
        .jumpi(stop);
    a.op(Opcode::Caller)
        .sload_key(&ref_fungible_admin_key())
        .op(Opcode::Eq)
        .op(Opcode::IsZero)
        .jumpi(stop);
    a.mcopy(32, M_TO).mcopy(64, M_AMT);
    a.mload(M_AMT).op(Opcode::IsZero).jumpi(stop);
    if hashed {
        a.mload(M_TO);
        balance_key_of_top(&mut a, true);
        a.mstore(M_KT);
        a.mload(M_KT).op(Opcode::SLoad).mstore(M_OLD);
        a.mload(M_AMT).mload(M_OLD).op(Opcode::Add).mstore(M_NEW);
        a.mload(M_NEW).mload(M_OLD).op(Opcode::Lt).jumpi(stop);
        a.mload(M_NEW).mload(M_KT).op(Opcode::SStore);
    } else {
        a.mload(M_TO)
            .push(&REF_FUNGIBLE_BALANCE_XOR)
            .op(Opcode::Xor)
            .op(Opcode::SLoad)
            .mstore(M_OLD);
        a.mload(M_AMT).mload(M_OLD).op(Opcode::Add).mstore(M_NEW);
        a.mload(M_NEW).mload(M_OLD).op(Opcode::Lt).jumpi(stop);
        a.mload(M_NEW)
            .mload(M_TO)
            .push(&REF_FUNGIBLE_BALANCE_XOR)
            .op(Opcode::Xor)
            .op(Opcode::SStore);
    }
    a.push(&one()).sstore_key(&ref_fungible_mint_once_key());
    if strict {
        a.push(&one()).mstore(M_RET).return_word(M_RET);
    } else {
        a.op(Opcode::Stop);
    }

    // transfer (v1 semantics; self-transfer is a no-op).
    a.mark(xfer);
    a.mload(64).op(Opcode::IsZero).jumpi(stop);
    a.mcopy(32, M_TO).mcopy(64, M_AMT);
    a.mload(M_TO).op(Opcode::Caller).op(Opcode::Eq).jumpi(stop);
    move_balance(&mut a, hashed, None, M_TO, stop);
    if strict {
        a.push(&one()).mstore(M_RET).return_word(M_RET);
    } else {
        a.op(Opcode::Stop);
    }

    // approve(spender, amount): overwrite.
    a.mark(approve);
    a.mcopy(32, M_TO).mcopy(64, M_AMT);
    allowance_key_to(&mut a, hashed, None, Some(M_TO), M_AKEY);
    a.mload(M_AMT).mload(M_AKEY).op(Opcode::SStore);
    a.push(&one()).mstore(M_RET).return_word(M_RET);

    // transfer_from(from, to, amount).
    a.mark(xfrom);
    a.mcopy(32, M_FROM).mcopy(64, M_TO).mcopy(96, M_AMT);
    a.mload(M_AMT).op(Opcode::IsZero).jumpi(stop);
    a.mload(M_FROM).mload(M_TO).op(Opcode::Eq).jumpi(stop);
    allowance_key_to(&mut a, hashed, Some(M_FROM), None, M_AKEY);
    a.mload(M_AKEY).op(Opcode::SLoad).mstore(M_ALW);
    a.mload(M_ALW).mload(M_AMT).op(Opcode::Lt).jumpi(stop);
    move_balance(&mut a, hashed, Some(M_FROM), M_TO, stop);
    a.mload(M_ALW)
        .mload(M_AMT)
        .op(Opcode::Sub)
        .mload(M_AKEY)
        .op(Opcode::SStore);
    a.push(&one()).mstore(M_RET).return_word(M_RET);

    // allowance(owner, spender).
    a.mark(allowance);
    a.mcopy(32, M_FROM).mcopy(64, M_TO);
    allowance_key_to(&mut a, hashed, Some(M_FROM), Some(M_TO), M_AKEY);
    a.mload(M_AKEY)
        .op(Opcode::SLoad)
        .mstore(M_RET)
        .return_word(M_RET);

    a.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::Interpreter;
    use crate::reference_token::{
        encode_mint_first_calldata, encode_transfer_calldata, reference_fungible_template_bytecode,
    };
    use boing_primitives::Account;
    use boing_state::StateStore;

    fn bal_key(h: &AccountId) -> [u8; 32] {
        let mut k = [0u8; 32];
        for i in 0..32 {
            k[i] = h.0[i] ^ REF_FUNGIBLE_BALANCE_XOR[i];
        }
        k
    }
    fn u(w: [u8; 32]) -> u128 {
        u128::from_be_bytes(w[16..].try_into().unwrap())
    }
    struct T {
        st: StateStore,
        tok: AccountId,
    }
    impl T {
        fn new(code: Vec<u8>) -> Self {
            let tok = AccountId([0x77; 32]);
            let mut st = StateStore::new();
            st.insert(Account {
                id: tok,
                state: Default::default(),
            });
            st.set_contract_code(tok, code);
            Self { st, tok }
        }
        fn call(&mut self, who: AccountId, cd: Vec<u8>) -> Option<Vec<u8>> {
            let code = self.st.get_contract_code(&self.tok).unwrap().clone();
            let mut it = Interpreter::new(code, 5_000_000);
            it.run(who, self.tok, &cd, &mut self.st).unwrap();
            it.return_data
        }
        fn bal(&self, h: &AccountId) -> u128 {
            u(self.st.get_contract_storage(&self.tok, &bal_key(h)))
        }
        fn alw(&self, o: &AccountId, s: &AccountId) -> u128 {
            u(self
                .st
                .get_contract_storage(&self.tok, &ref_fungible_allowance_key(o, s)))
        }
    }
    const ADMIN: AccountId = AccountId([1; 32]);
    const BOB: AccountId = AccountId([2; 32]);
    const SPENDER: AccountId = AccountId([3; 32]);

    fn funded() -> T {
        let mut t = T::new(reference_fungible_template_v2_bytecode());
        t.call(ADMIN, encode_mint_first_calldata(&ADMIN, 1_000));
        t
    }

    #[test]
    fn v1_semantics_mint_once_and_transfer() {
        let mut t = funded();
        assert_eq!(t.bal(&ADMIN), 1_000);
        t.call(ADMIN, encode_mint_first_calldata(&ADMIN, 5)); // second mint no-op
        assert_eq!(t.bal(&ADMIN), 1_000);
        t.call(BOB, encode_mint_first_calldata(&BOB, 5)); // not admin
        assert_eq!(t.bal(&BOB), 0);
        t.call(ADMIN, encode_transfer_calldata(&BOB, 400));
        assert_eq!((t.bal(&ADMIN), t.bal(&BOB)), (600, 400));
        t.call(BOB, encode_transfer_calldata(&ADMIN, 401)); // overdraft no-op
        assert_eq!(t.bal(&BOB), 400);
    }

    #[test]
    fn self_transfer_does_not_inflate_in_v2() {
        let mut t = funded();
        t.call(ADMIN, encode_transfer_calldata(&ADMIN, 1_000));
        assert_eq!(t.bal(&ADMIN), 1_000);
    }

    /// Known v1 bug (bytecode intentionally unchanged): a self-transfer double-credits.
    #[test]
    fn v1_template_self_transfer_double_credits_known_bug() {
        let mut t = T::new(reference_fungible_template_bytecode());
        t.call(ADMIN, encode_mint_first_calldata(&ADMIN, 100));
        t.call(ADMIN, encode_transfer_calldata(&ADMIN, 100));
        assert_eq!(t.bal(&ADMIN), 200);
    }

    #[test]
    fn approve_overwrites_and_allowance_reads() {
        let mut t = funded();
        let r = t.call(ADMIN, encode_approve_calldata(&SPENDER, 300));
        assert_eq!(r.as_deref(), Some(w_u64(1).as_slice()));
        assert_eq!(t.alw(&ADMIN, &SPENDER), 300);
        t.call(ADMIN, encode_approve_calldata(&SPENDER, 50));
        assert_eq!(t.alw(&ADMIN, &SPENDER), 50);
        let r = t
            .call(BOB, encode_allowance_calldata(&ADMIN, &SPENDER))
            .unwrap();
        assert_eq!(u(r.try_into().unwrap()), 50);
        assert_eq!(t.alw(&SPENDER, &ADMIN), 0, "allowance is directional");
        t.call(ADMIN, encode_approve_calldata(&SPENDER, 0));
        assert_eq!(t.alw(&ADMIN, &SPENDER), 0);
    }

    #[test]
    fn transfer_from_decrements_and_rejects_shortfalls() {
        let mut t = funded();
        t.call(ADMIN, encode_approve_calldata(&SPENDER, 300));
        let r = t.call(SPENDER, encode_transfer_from_calldata(&ADMIN, &BOB, 120));
        assert_eq!(r.as_deref(), Some(w_u64(1).as_slice()));
        assert_eq!(
            (t.bal(&ADMIN), t.bal(&BOB), t.alw(&ADMIN, &SPENDER)),
            (880, 120, 180)
        );
        // Insufficient allowance.
        let r = t.call(SPENDER, encode_transfer_from_calldata(&ADMIN, &BOB, 181));
        assert!(r.is_none());
        assert_eq!((t.bal(&ADMIN), t.alw(&ADMIN, &SPENDER)), (880, 180));
        // Someone else's allowance can't be used.
        assert!(t
            .call(BOB, encode_transfer_from_calldata(&ADMIN, &BOB, 1))
            .is_none());
        // Insufficient balance (allowance larger than balance).
        t.call(ADMIN, encode_approve_calldata(&SPENDER, 10_000));
        assert!(t
            .call(SPENDER, encode_transfer_from_calldata(&ADMIN, &BOB, 881))
            .is_none());
        assert_eq!((t.bal(&ADMIN), t.alw(&ADMIN, &SPENDER)), (880, 10_000));
        // Zero amount and from == to are rejected.
        assert!(t
            .call(SPENDER, encode_transfer_from_calldata(&ADMIN, &BOB, 0))
            .is_none());
        assert!(t
            .call(SPENDER, encode_transfer_from_calldata(&ADMIN, &ADMIN, 1))
            .is_none());
        assert_eq!(t.bal(&ADMIN), 880);
        // Exact balance drains to zero.
        assert!(t
            .call(SPENDER, encode_transfer_from_calldata(&ADMIN, &BOB, 880))
            .is_some());
        assert_eq!(
            (t.bal(&ADMIN), t.bal(&BOB), t.alw(&ADMIN, &SPENDER)),
            (0, 1_000, 9_120)
        );
    }

    #[test]
    fn allowance_key_matches_bytecode_derivation() {
        let mut t = funded();
        let o = AccountId([0xa5; 32]);
        let mut s = [0u8; 32];
        s[..16].copy_from_slice(&[0x5a; 16]);
        s[16..].copy_from_slice(&[0x11; 16]);
        let s = AccountId(s);
        t.call(o, encode_approve_calldata(&s, 9));
        assert_eq!(t.alw(&o, &s), 9);
    }

    #[test]
    fn v2_template_passes_protocol_qa_as_token() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let r = check_contract_deploy_full(
            &reference_fungible_template_v2_bytecode(),
            Some("token"),
            None,
            &RuleRegistry::new(),
        );
        assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
        assert_ne!(
            reference_fungible_template_v2_bytecode(),
            reference_fungible_template_bytecode()
        );
    }

    /// v2 bytes must not change: deployed tokens and the QA registry key off its hash.
    #[test]
    fn v2_bytecode_is_unchanged() {
        let mut h = boing_primitives::hasher();
        h.update(&reference_fungible_template_v2_bytecode());
        assert_eq!(
            hex::encode(h.finalize().as_bytes()),
            "0499ab04fdf2a40fe27cf638e4f9769426634938cf7158901b901594a073e204"
        );
    }

    /// Strict call: `Ok(return data)` on success; on a fault the state is rolled back.
    fn strict_call(t: &mut T, who: AccountId, cd: Vec<u8>) -> Result<Vec<u8>, ()> {
        let cp = t.st.checkpoint();
        let code = t.st.get_contract_code(&t.tok).unwrap().clone();
        let mut it = Interpreter::new(code, 5_000_000);
        match it.run(who, t.tok, &cd, &mut t.st) {
            Ok(_) => Ok(it.return_data.unwrap_or_default()),
            Err(_) => {
                t.st.revert(cp);
                Err(())
            }
        }
    }

    /// Review M3: every rejected v4 call faults (the transaction fails) instead of reporting
    /// success, and successful transfers return word 1.
    #[test]
    fn v4_faults_on_every_rejection_and_returns_one() {
        let one = w_u64(1).to_vec();
        let mut t = T::new(reference_fungible_template_v4_bytecode());
        assert!(strict_call(&mut t, BOB, encode_mint_first_calldata(&BOB, 0)).is_err());
        assert_eq!(
            strict_call(&mut t, ADMIN, encode_mint_first_calldata(&ADMIN, 1_000)),
            Ok(one.clone())
        );
        assert!(
            strict_call(&mut t, ADMIN, encode_mint_first_calldata(&ADMIN, 1)).is_err(),
            "second mint"
        );
        assert!(
            strict_call(&mut t, BOB, encode_mint_first_calldata(&BOB, 1)).is_err(),
            "non-admin mint"
        );
        assert_eq!(
            strict_call(&mut t, ADMIN, encode_transfer_calldata(&BOB, 400)),
            Ok(one.clone())
        );
        assert_eq!((t.bal(&ADMIN), t.bal(&BOB)), (600, 400));
        for (who, cd, why) in [
            (BOB, encode_transfer_calldata(&ADMIN, 401), "short balance"),
            (BOB, encode_transfer_calldata(&ADMIN, 0), "zero amount"),
            (BOB, encode_transfer_calldata(&BOB, 1), "self transfer"),
            (
                SPENDER,
                encode_transfer_from_calldata(&ADMIN, &BOB, 1),
                "no allowance",
            ),
            (BOB, vec![0u8; 32], "unknown selector"),
        ] {
            assert!(strict_call(&mut t, who, cd).is_err(), "{why} must fault");
        }
        assert_eq!((t.bal(&ADMIN), t.bal(&BOB)), (600, 400));
        assert_eq!(
            strict_call(&mut t, ADMIN, encode_approve_calldata(&SPENDER, 100)),
            Ok(one.clone())
        );
        assert!(strict_call(
            &mut t,
            SPENDER,
            encode_transfer_from_calldata(&ADMIN, &BOB, 101)
        )
        .is_err());
        assert_eq!(
            strict_call(
                &mut t,
                SPENDER,
                encode_transfer_from_calldata(&ADMIN, &BOB, 100)
            ),
            Ok(one)
        );
        assert_eq!(
            (t.bal(&ADMIN), t.bal(&BOB), t.alw(&ADMIN, &SPENDER)),
            (500, 500, 0)
        );
        // The same rejected transfer on v2 reports success with nothing moved.
        let mut old = funded();
        assert!(strict_call(&mut old, BOB, encode_transfer_calldata(&ADMIN, 1)).is_ok());
    }

    #[test]
    fn v4_template_passes_protocol_qa_as_token() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let r = check_contract_deploy_full(
            &reference_fungible_template_v4_bytecode(),
            Some("token"),
            None,
            &RuleRegistry::new(),
        );
        assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
    }

    /// Strict call with the Blake3 opcode active (v5).
    fn call_b3(
        st: &mut StateStore,
        tok: AccountId,
        who: AccountId,
        cd: Vec<u8>,
    ) -> Result<Vec<u8>, ()> {
        let code = st.get_contract_code(&tok).unwrap().clone();
        run_b3(st, code, tok, who, cd)
    }

    /// Runs `code` as `who` against `tok`'s storage with the Blake3 opcode active; a fault reverts.
    fn run_b3(
        st: &mut StateStore,
        code: Vec<u8>,
        tok: AccountId,
        who: AccountId,
        cd: Vec<u8>,
    ) -> Result<Vec<u8>, ()> {
        use crate::interpreter::VmExecutionContext;
        let cp = st.checkpoint();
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
        match it.run_with_qa(who, tok, &cd, st, &boing_qa::RuleRegistry::new(), ctx) {
            Ok(_) => Ok(it.return_data.unwrap_or_default()),
            Err(_) => {
                st.revert(cp);
                Err(())
            }
        }
    }

    fn v5() -> (StateStore, AccountId) {
        let tok = AccountId([0x7e; 32]);
        let mut st = StateStore::new();
        for id in [ADMIN, BOB, SPENDER, tok] {
            st.insert(Account {
                id,
                state: Default::default(),
            });
        }
        deploy_with_init(&mut st, tok, 5, &AccountId([0; 32]), 0).unwrap();
        (st, tok)
    }

    /// Deploys `tok` as `ADMIN` through [`reference_fungible_deploy_bytecode`]'s init.
    fn deploy_with_init(
        st: &mut StateStore,
        tok: AccountId,
        version: u8,
        to: &AccountId,
        amount: u128,
    ) -> Result<(), ()> {
        let payload = reference_fungible_deploy_bytecode(version, to, amount).unwrap();
        assert_eq!(payload[0], CONTRACT_DEPLOY_INIT_CODE_MARKER);
        let rt = run_b3(st, payload[1..].to_vec(), tok, ADMIN, vec![])?;
        let expected = match version {
            2 => reference_fungible_template_v2_bytecode(),
            4 => reference_fungible_template_v4_bytecode(),
            _ => reference_fungible_template_v5_bytecode(),
        };
        assert_eq!(rt, expected, "init returns the unchanged runtime");
        st.set_contract_code(tok, rt);
        Ok(())
    }

    fn admin_of(st: &StateStore, tok: &AccountId) -> [u8; 32] {
        st.get_contract_storage(tok, &ref_fungible_admin_key())
    }

    fn v5_bal(st: &StateStore, tok: &AccountId, h: &AccountId) -> u128 {
        u(st.get_contract_storage(tok, &ref_fungible_v5_balance_key(h)))
    }

    /// v5 keeps v4's semantics (strict failures, return word 1) on hashed slots.
    #[test]
    fn v5_semantics_match_v4_on_hashed_slots() {
        let one = w_u64(1).to_vec();
        let (mut st, tok) = v5();
        assert_eq!(
            call_b3(
                &mut st,
                tok,
                ADMIN,
                encode_mint_first_calldata(&ADMIN, 1_000)
            ),
            Ok(one.clone())
        );
        assert!(call_b3(&mut st, tok, ADMIN, encode_mint_first_calldata(&ADMIN, 1)).is_err());
        assert_eq!(
            call_b3(&mut st, tok, ADMIN, encode_transfer_calldata(&BOB, 400)),
            Ok(one.clone())
        );
        assert_eq!(
            (v5_bal(&st, &tok, &ADMIN), v5_bal(&st, &tok, &BOB)),
            (600, 400)
        );
        for cd in [
            encode_transfer_calldata(&ADMIN, 401),
            encode_transfer_calldata(&ADMIN, 0),
            encode_transfer_calldata(&BOB, 1),
            vec![0u8; 32],
        ] {
            assert!(call_b3(&mut st, tok, BOB, cd).is_err());
        }
        assert!(call_b3(
            &mut st,
            tok,
            SPENDER,
            encode_transfer_from_calldata(&ADMIN, &BOB, 1)
        )
        .is_err());
        assert_eq!(
            call_b3(&mut st, tok, ADMIN, encode_approve_calldata(&SPENDER, 100)),
            Ok(one.clone())
        );
        let alw = call_b3(
            &mut st,
            tok,
            BOB,
            encode_allowance_calldata(&ADMIN, &SPENDER),
        )
        .unwrap();
        assert_eq!(u(alw.try_into().unwrap()), 100);
        assert_eq!(
            u(st.get_contract_storage(&tok, &ref_fungible_v5_allowance_key(&ADMIN, &SPENDER))),
            100
        );
        assert!(call_b3(
            &mut st,
            tok,
            SPENDER,
            encode_transfer_from_calldata(&ADMIN, &BOB, 101)
        )
        .is_err());
        assert_eq!(
            call_b3(
                &mut st,
                tok,
                SPENDER,
                encode_transfer_from_calldata(&ADMIN, &BOB, 100)
            ),
            Ok(one)
        );
        assert_eq!(
            (v5_bal(&st, &tok, &ADMIN), v5_bal(&st, &tok, &BOB)),
            (500, 500)
        );
        // No XOR-layout slot was ever written.
        assert_eq!(t_xor_bal(&st, &tok, &ADMIN), 0);
    }

    fn t_xor_bal(st: &StateStore, tok: &AccountId, h: &AccountId) -> u128 {
        u(st.get_contract_storage(tok, &bal_key(h)))
    }

    /// GHSA-rc7f-6m44-f4j9: a transfer to the recipient that aliased a victim's allowance in v4 now
    /// credits an ordinary balance, and the follow-up `transfer_from` faults.
    #[test]
    fn v5_blocks_allowance_forgery() {
        let (mut st, tok) = v5();
        call_b3(&mut st, tok, ADMIN, encode_mint_first_calldata(&ADMIN, 100)).unwrap();
        call_b3(&mut st, tok, ADMIN, encode_transfer_calldata(&BOB, 10)).unwrap();
        // Every recipient an attacker could aim at a victim allowance, in either layout.
        let targets = [
            ref_fungible_allowance_key(&ADMIN, &BOB),
            ref_fungible_v5_allowance_key(&ADMIN, &BOB),
        ];
        for k in targets {
            let mut fake = [0u8; 32];
            for i in 0..32 {
                fake[i] = k[i] ^ REF_FUNGIBLE_BALANCE_XOR[i];
            }
            for r in [AccountId(fake), AccountId(k)] {
                let _ = call_b3(&mut st, tok, BOB, encode_transfer_calldata(&r, 1));
            }
        }
        assert_eq!(
            u(st.get_contract_storage(&tok, &ref_fungible_v5_allowance_key(&ADMIN, &BOB))),
            0
        );
        assert!(call_b3(
            &mut st,
            tok,
            BOB,
            encode_transfer_from_calldata(&ADMIN, &BOB, 1)
        )
        .is_err());
        assert_eq!(v5_bal(&st, &tok, &ADMIN), 90);
    }

    #[test]
    fn v5_needs_blake3_and_passes_qa() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let code = reference_fungible_template_v5_bytecode();
        let r = check_contract_deploy_full(
            &code,
            Some("token"),
            None,
            &RuleRegistry::new().with_blake3_opcodes(true),
        );
        assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
        let (mut st, tok) = v5();
        let mut it = Interpreter::new(code, 5_000_000);
        assert!(it
            .run(ADMIN, tok, &encode_mint_first_calldata(&ADMIN, 1), &mut st)
            .is_err());
    }
    /// Audit 2026-12-13 (M1): v5 used to keep v1's lazy admin, so when the deploy and `mint_first`
    /// were separate transactions the first caller (here `approve(x, 0)` from BOB) became admin and
    /// took the whole supply. The deploy init now fixes the admin, so BOB's call changes nothing.
    #[test]
    fn audit_v5_lazy_admin_front_run_is_closed() {
        let one = w_u64(1).to_vec();
        let (mut st, tok) = v5();
        assert_eq!(admin_of(&st, &tok), ADMIN.0);
        assert_eq!(
            call_b3(&mut st, tok, BOB, encode_approve_calldata(&SPENDER, 0)),
            Ok(one.clone())
        );
        assert_eq!(
            admin_of(&st, &tok),
            ADMIN.0,
            "first caller does not become admin"
        );
        assert!(call_b3(&mut st, tok, BOB, encode_mint_first_calldata(&BOB, 1_000)).is_err());
        assert_eq!(
            call_b3(
                &mut st,
                tok,
                ADMIN,
                encode_mint_first_calldata(&ADMIN, 1_000)
            ),
            Ok(one)
        );
        assert_eq!(
            (v5_bal(&st, &tok, &ADMIN), v5_bal(&st, &tok, &BOB)),
            (1_000, 0)
        );
    }

    /// A v5 runtime installed without the init has no admin and never gets one: nobody can mint.
    #[test]
    fn v5_runtime_without_init_has_no_admin() {
        let tok = AccountId([0x7d; 32]);
        let mut st = StateStore::new();
        for id in [ADMIN, BOB, SPENDER, tok] {
            st.insert(Account {
                id,
                state: Default::default(),
            });
        }
        st.set_contract_code(tok, reference_fungible_template_v5_bytecode());
        assert!(call_b3(&mut st, tok, BOB, encode_approve_calldata(&SPENDER, 0)).is_ok());
        assert_eq!(admin_of(&st, &tok), [0; 32]);
        for who in [BOB, ADMIN] {
            assert!(call_b3(&mut st, tok, who, encode_mint_first_calldata(&who, 1)).is_err());
        }
    }

    /// The deploy init sets admin = deployer and, with an amount, mints the fixed supply in the
    /// deploy itself (v2, v4 and v5 alike). A later `mint_first` by anyone fails.
    #[test]
    fn deploy_init_fixes_admin_and_mints_at_deploy() {
        let carol = AccountId([0xca; 32]);
        for version in [2u8, 4, 5] {
            let tok = AccountId([0x70 + version; 32]);
            let mut st = StateStore::new();
            for id in [ADMIN, BOB, carol, tok] {
                st.insert(Account {
                    id,
                    state: Default::default(),
                });
            }
            deploy_with_init(&mut st, tok, version, &carol, 777).unwrap();
            assert_eq!(admin_of(&st, &tok), ADMIN.0, "v{version}");
            assert_eq!(
                st.get_contract_storage(&tok, &ref_fungible_mint_once_key()),
                one(),
                "v{version}"
            );
            let bal = |st: &StateStore, h: &AccountId| {
                if version == 5 {
                    v5_bal(st, &tok, h)
                } else {
                    t_xor_bal(st, &tok, h)
                }
            };
            assert_eq!(bal(&st, &carol), 777, "v{version}");
            assert_eq!(bal(&st, &ADMIN), 0, "v{version}");
            // Nobody can mint again (v2 stops without effect, v4/v5 fault).
            for who in [ADMIN, BOB] {
                let _ = call_b3(&mut st, tok, who, encode_mint_first_calldata(&who, 5));
                assert_eq!(bal(&st, &who), 0, "v{version}");
            }
            // The supply moves normally.
            let _ = call_b3(&mut st, tok, carol, encode_transfer_calldata(&BOB, 7));
            assert_eq!((bal(&st, &carol), bal(&st, &BOB)), (770, 7), "v{version}");
        }
    }

    /// With no amount, only the admin is set: the deployer mints later, nobody else can, and a
    /// front-running call does not take the admin (v2/v4's lazy prologue sees a set slot).
    #[test]
    fn deploy_init_without_amount_sets_only_the_admin() {
        for version in [2u8, 4, 5] {
            let tok = AccountId([0x60 + version; 32]);
            let mut st = StateStore::new();
            for id in [ADMIN, BOB, SPENDER, tok] {
                st.insert(Account {
                    id,
                    state: Default::default(),
                });
            }
            deploy_with_init(&mut st, tok, version, &AccountId([0; 32]), 0).unwrap();
            assert_eq!(admin_of(&st, &tok), ADMIN.0);
            assert_eq!(
                st.get_contract_storage(&tok, &ref_fungible_mint_once_key()),
                [0; 32]
            );
            let _ = call_b3(&mut st, tok, BOB, encode_approve_calldata(&SPENDER, 0));
            let _ = call_b3(&mut st, tok, BOB, encode_mint_first_calldata(&BOB, 9));
            assert_eq!(admin_of(&st, &tok), ADMIN.0, "v{version}");
            assert_eq!(
                st.get_contract_storage(&tok, &ref_fungible_mint_once_key()),
                [0; 32],
                "v{version}: BOB's mint did nothing"
            );
            call_b3(&mut st, tok, ADMIN, encode_mint_first_calldata(&ADMIN, 9)).unwrap();
            assert_eq!(
                st.get_contract_storage(&tok, &ref_fungible_mint_once_key()),
                one()
            );
        }
    }

    #[test]
    fn deploy_init_refuses_mint_to_zero_and_unknown_versions() {
        let tok = AccountId([0x55; 32]);
        let mut st = StateStore::new();
        st.insert(Account {
            id: tok,
            state: Default::default(),
        });
        let payload = reference_fungible_deploy_bytecode(5, &AccountId([0; 32]), 1).unwrap();
        assert!(run_b3(&mut st, payload[1..].to_vec(), tok, ADMIN, vec![]).is_err());
        assert_eq!(admin_of(&st, &tok), [0; 32], "reverted");
        for v in [0u8, 1, 3, 6] {
            assert!(reference_fungible_deploy_bytecode(v, &ADMIN, 1).is_none());
        }
    }

    /// Layout the SDK relies on: `0xFD ‖ PUSH32 to ‖ PUSH32 amount ‖ tail`, the tail independent of
    /// both values.
    #[test]
    fn deploy_init_prefix_layout() {
        for v in [2u8, 4, 5] {
            let a = reference_fungible_deploy_bytecode(v, &ADMIN, 1).unwrap();
            let b = reference_fungible_deploy_bytecode(v, &BOB, u128::MAX).unwrap();
            assert_eq!(a[1], Opcode::Push32 as u8);
            assert_eq!(&a[2..34], &ADMIN.0);
            assert_eq!(a[34], Opcode::Push32 as u8);
            assert_eq!(&a[35..67], &amount_word(1));
            assert_eq!(
                a[1 + REF_FUNGIBLE_DEPLOY_INIT_PREFIX_LEN..],
                b[1 + REF_FUNGIBLE_DEPLOY_INIT_PREFIX_LEN..]
            );
        }
    }

    #[test]
    fn deploy_init_passes_protocol_qa_as_token() {
        use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
        let r = check_contract_deploy_full(
            &reference_fungible_deploy_bytecode(4, &ADMIN, 1_000).unwrap(),
            Some("token"),
            None,
            &RuleRegistry::new(),
        );
        assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
    }

    /// Audit 2026-12-13: `mint_first` accepts a full 256-bit amount, which every TypeScript and CLI
    /// reader rejects ("balance exceeds u128").
    #[test]
    fn audit_v5_mint_above_u128_is_accepted() {
        let (mut st, tok) = v5();
        let mut cd = encode_mint_first_calldata(&ADMIN, 1);
        cd[64] = 1; // amount = 2^248 + 1
        assert!(call_b3(&mut st, tok, ADMIN, cd).is_ok());
        let w = st.get_contract_storage(&tok, &ref_fungible_v5_balance_key(&ADMIN));
        assert_eq!(w[0], 1);
    }
}
