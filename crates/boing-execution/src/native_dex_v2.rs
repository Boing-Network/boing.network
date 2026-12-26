//! **Canonical native DEX v2**: a pool factory that can only deploy the canonical v12 pool, and a
//! pair directory that only that factory can write to (security review 2026-11, H4 and M2).
//!
//! v1 had two gaps. The pair directory was first-come with no bytecode check, and create-and-seed
//! took the pool bytecode from calldata, so anyone could squat a real pair with a malicious pool and
//! users would approve it. Here:
//!
//! - [`native_dex_pool_factory_v2_bytecode`] embeds the [v12 pool](crate::constant_product_pool_bytecode_v12)
//!   bytes in its own code (no bytecode in calldata). Every pool it creates has the same code, a
//!   fixed [`NATIVE_CP_SWAP_FEE_BPS`] fee and its fee admin handed to the keyless
//!   [`NATIVE_CP_NO_FEE_ADMIN`], so nobody can change the fee afterwards. The CREATE2 salt is
//!   derived from the unordered token pair, so each pair has exactly one canonical pool address.
//!   `create_pool` is restricted to one creator baked into the code: the salt and
//!   directory key are `token_a XOR token_b`, which other pairs can collide with, and the directory
//!   comes from calldata, so open creation let anyone block a real pair for good.
//! - [`native_dex_directory_v2_bytecode`] is the v1 directory ABI and storage layout with
//!   `register_pair` restricted to `CALLER == factory` (baked into the code), and every rejection is
//!   a fault instead of a soft `STOP`.
//!
//! The creator must be a key someone can sign with. On mainnet beta that is the genesis `treasury`
//! ceremony key, built with [`native_dex_pool_factory_v2_bytecode_for`]. The no-argument
//! [`native_dex_pool_factory_v2_bytecode`] bakes in the keyless
//! [`boing_tokenomics::PROTOCOL_TREASURY`] (the gas-fee sink), which no transaction can come from,
//! so a factory deployed from it can never create a pool.
//!
//! Deploy order: the factory first ([`NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT`]), then the
//! directory built for that factory's address ([`NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT`]).
//! `create_pool` takes the directory address in calldata; the creator must pass the canonical one.

use boing_primitives::{create2_contract_address, AccountId};

use crate::asm::{w_sel, Asm, Label};
use crate::bytecode::Opcode;
use crate::native_amm::{
    NATIVE_CP_SWAP_FEE_BPS, SELECTOR_SET_FEE_ADMIN, SELECTOR_SET_SWAP_FEE_BPS, SELECTOR_SET_TOKENS,
};
use crate::native_amm_v8::constant_product_pool_bytecode_v12;
use crate::native_dex_factory::{
    native_dex_factory_count_key, native_dex_factory_triplet_base_word,
    NATIVE_DEX_FACTORY_MAX_PAIRS, NATIVE_DEX_FACTORY_PAIR_KEY_DOMAIN,
    NATIVE_DEX_FACTORY_TOPIC_REGISTER, SELECTOR_GET_PAIR_AT, SELECTOR_PAIRS_COUNT,
    SELECTOR_REGISTER_PAIR,
};

/// `create_pool(token_a, token_b, directory)` — **128-byte** calldata; returns the pool id word.
pub const SELECTOR_CREATE_POOL_V2: u8 = 0xC1;

/// CREATE2 salt for [`native_dex_pool_factory_v2_bytecode`].
pub const NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT: [u8; 32] =
    *b"BOING_NATIVEDEX_POOLFACTORY_V2\x00\x00";

/// CREATE2 salt for [`native_dex_directory_v2_bytecode`].
pub const NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT: [u8; 32] =
    *b"BOING_NATIVEDEX_DIRECTORY_V2\x00\x00\x00\x00";

/// `Log3` topic0 after `create_pool` (topic1 = token_a, topic2 = token_b, data = pool).
pub const NATIVE_DEX_POOL_FACTORY_V2_TOPIC: [u8; 32] = *b"BOING_NATIVE_DEX_POOL_CREATED2\x00\x00";

/// Domain mixed into the per-pair pool CREATE2 salt (`token_a XOR token_b XOR domain`).
const POOL_SALT_DOMAIN: [u8; 32] =
    *b"BOINGDEXV2POOLSALT\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

/// Keyless fee-admin sink (ASCII `NOFEEADMIN`, zero padding, `0x01`). No private key exists for it,
/// so a pool whose fee admin is this id can never change its fee.
pub const NATIVE_CP_NO_FEE_ADMIN: AccountId = AccountId([
    0x4e, 0x4f, 0x46, 0x45, 0x45, 0x41, 0x44, 0x4d, 0x49, 0x4e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01,
]);

/// CREATE2 salt the v2 factory uses for the pool of an unordered token pair.
#[must_use]
pub fn native_dex_v2_pool_salt(token_a: &AccountId, token_b: &AccountId) -> [u8; 32] {
    let mut s = [0u8; 32];
    for (i, b) in s.iter_mut().enumerate() {
        *b = token_a.0[i] ^ token_b.0[i] ^ POOL_SALT_DOMAIN[i];
    }
    s
}

/// Address of the canonical pool for `(token_a, token_b)` created by `factory` (order-independent).
#[must_use]
pub fn native_dex_v2_pool_address(
    factory: &AccountId,
    token_a: &AccountId,
    token_b: &AccountId,
) -> AccountId {
    create2_contract_address(
        factory,
        &native_dex_v2_pool_salt(token_a, token_b),
        &constant_product_pool_bytecode_v12(),
    )
}

/// Encode [`SELECTOR_CREATE_POOL_V2`] calldata (**128** bytes).
#[must_use]
pub fn encode_create_pool_v2_calldata(
    token_a: &AccountId,
    token_b: &AccountId,
    directory: &AccountId,
) -> Vec<u8> {
    let mut v = w_sel(SELECTOR_CREATE_POOL_V2).to_vec();
    v.extend_from_slice(&token_a.0);
    v.extend_from_slice(&token_b.0);
    v.extend_from_slice(&directory.0);
    v
}

// Calldata words.
const TA: u64 = 32;
const TB: u64 = 64;
const DIR: u64 = 96;

/// Fault unless `mem[x] != 0`.
fn require_nonzero(a: &mut Asm, x: u64, fail: Label) {
    a.mload(x).op(Opcode::IsZero).jumpi(fail);
}

/// Fault unless `mem[ta]` and `mem[tb]` are non-zero and distinct.
fn require_token_pair(a: &mut Asm, ta: u64, tb: u64, fail: Label) {
    require_nonzero(a, ta, fail);
    require_nonzero(a, tb, fail);
    a.mload(ta).mload(tb).op(Opcode::Eq).jumpi(fail);
}

/// Pair directory v2 for `factory`. Same selectors, return data, logs and storage layout as v1
/// ([`crate::native_dex_factory_bytecode`]); `register_pair` only from `factory`; all rejections fault.
#[must_use]
pub fn native_dex_directory_v2_bytecode(factory: &AccountId) -> Vec<u8> {
    const POOL: u64 = 96;
    const IDX: u64 = 128;
    const PAIR_KEY: u64 = 160;
    const LOG: u64 = 224;
    const RET: u64 = 256;

    let mut a = Asm::new();
    let fail = a.label();
    let (register, count, get) = (a.label(), a.label(), a.label());
    for (s, l) in [
        (SELECTOR_REGISTER_PAIR, register),
        (SELECTOR_PAIRS_COUNT, count),
        (SELECTOR_GET_PAIR_AT, get),
    ] {
        a.mload(0).push(&w_sel(s)).op(Opcode::Eq).jumpi(l);
    }
    a.jump(fail);

    // Push `base + idx * 4 + field` (the v1 triplet key) onto the stack.
    let triplet_key = |a: &mut Asm, field: u64| {
        a.mload(IDX)
            .push_u(2)
            .op(Opcode::Shl)
            .push_u(field)
            .op(Opcode::Add)
            .push(&native_dex_factory_triplet_base_word())
            .op(Opcode::Add);
    };

    // --- register_pair(token_a, token_b, pool): factory only.
    a.mark(register);
    a.op(Opcode::Caller)
        .push(&factory.0)
        .op(Opcode::Eq)
        .op(Opcode::IsZero)
        .jumpi(fail);
    require_token_pair(&mut a, TA, TB, fail);
    require_nonzero(&mut a, POOL, fail);
    a.mload(TA)
        .mload(TB)
        .op(Opcode::Xor)
        .push(&NATIVE_DEX_FACTORY_PAIR_KEY_DOMAIN)
        .op(Opcode::Xor)
        .mstore(PAIR_KEY);
    a.mload(PAIR_KEY).op(Opcode::SLoad).jumpi(fail);
    a.sload_key(&native_dex_factory_count_key()).mstore(IDX);
    a.mload(IDX)
        .push_u(NATIVE_DEX_FACTORY_MAX_PAIRS)
        .op(Opcode::Lt)
        .op(Opcode::IsZero)
        .jumpi(fail);
    for (field, word) in [(0u64, TA), (1, TB), (2, POOL)] {
        a.mload(word);
        triplet_key(&mut a, field);
        a.op(Opcode::SStore);
    }
    a.mload(POOL).mload(PAIR_KEY).op(Opcode::SStore);
    a.mload(IDX)
        .push_u(1)
        .op(Opcode::Add)
        .sstore_key(&native_dex_factory_count_key());
    a.mcopy(POOL, LOG);
    a.push(&NATIVE_DEX_FACTORY_TOPIC_REGISTER)
        .mload(TA)
        .mload(TB)
        .push_u(32)
        .push_u(LOG)
        .op(Opcode::Log3);
    a.op(Opcode::Stop);

    // --- pairs_count()
    a.mark(count);
    a.sload_key(&native_dex_factory_count_key()).mstore(RET);
    a.return_word(RET);

    // --- get_pair_at(index): fault unless index < count.
    a.mark(get);
    a.mcopy(32, IDX);
    a.mload(IDX)
        .sload_key(&native_dex_factory_count_key())
        .op(Opcode::Lt)
        .op(Opcode::IsZero)
        .jumpi(fail);
    for (field, off) in [(0u64, 0u64), (1, 32), (2, 64)] {
        triplet_key(&mut a, field);
        a.op(Opcode::SLoad).mstore(RET + off);
    }
    a.push_u(96).push_u(RET).op(Opcode::Return);

    a.mark(fail);
    a.fault();
    a.finish()
}

/// Canonical pool factory v2: `create_pool(token_a, token_b, directory)` CREATE2s the embedded v12
/// pool at the pair's salt, sets its tokens, pins the fee at [`NATIVE_CP_SWAP_FEE_BPS`], hands the
/// fee admin to [`NATIVE_CP_NO_FEE_ADMIN`], registers the pair in `directory` and returns the pool.
/// Any failure (including an existing pool for the pair) faults the whole call.
///
/// Liquidity is added by the user afterwards, in the same batch: approve the predicted pool
/// ([`native_dex_v2_pool_address`]), `create_pool`, then the pool's `add_liquidity`.
///
/// Reference build whose creator is the keyless [`boing_tokenomics::PROTOCOL_TREASURY`]. Nobody
/// can sign as that account, so this build can never create a pool: it exists for QA checks and
/// the SDK vectors. Deploy [`native_dex_pool_factory_v2_bytecode_for`] with a real key instead.
#[must_use]
pub fn native_dex_pool_factory_v2_bytecode() -> Vec<u8> {
    native_dex_pool_factory_v2_bytecode_for(&boing_tokenomics::PROTOCOL_TREASURY)
}

/// [`native_dex_pool_factory_v2_bytecode`] whose `create_pool` faults unless `CALLER == creator`.
///
/// Pool creation is restricted because the factory has no sound way to name a pair without a hash
/// opcode (Blake3 is off under the mainnet-beta rails): the XOR-derived salt and directory key let
/// anyone create a colliding junk pair at a real pair's address (GHSA-73r8-xw46-r75r), and a
/// caller-chosen directory with no code let anyone create a real pair that never gets registered
/// (GHSA-mpxf-5383-2j7r). Both permanently blocked the canonical pair. A permissionless factory
/// needs a hash-derived salt and pair key (a later version, once a hash opcode is live).
#[must_use]
pub fn native_dex_pool_factory_v2_bytecode_for(creator: &AccountId) -> Vec<u8> {
    // The pool code is written to memory from offset 0, so calldata words move up first.
    const F_TA: u64 = 0x8000;
    const F_TB: u64 = F_TA + 32;
    const F_DIR: u64 = F_TA + 64;
    const SALT: u64 = F_TA + 96;
    const POOL: u64 = F_TA + 128;
    const CB: u64 = F_TA + 256;
    const RET: u64 = F_TA + 448;
    const LOG: u64 = F_TA + 480;

    let pool_code = constant_product_pool_bytecode_v12();
    assert!(
        pool_code.len() < F_TA as usize,
        "pool code overlaps factory scratch"
    );
    let mut a = Asm::new();
    let fail = a.label();

    a.mload(0)
        .push(&w_sel(SELECTOR_CREATE_POOL_V2))
        .op(Opcode::Eq)
        .op(Opcode::IsZero)
        .jumpi(fail);
    a.op(Opcode::Caller)
        .push(&creator.0)
        .op(Opcode::Eq)
        .op(Opcode::IsZero)
        .jumpi(fail);
    a.mcopy(TA, F_TA).mcopy(TB, F_TB).mcopy(DIR, F_DIR);
    require_token_pair(&mut a, F_TA, F_TB, fail);
    require_nonzero(&mut a, F_DIR, fail);

    // Write the pool code to memory [0, len). Every word is stored (this also overwrites the
    // calldata), and offsets use `Push1` so the factory stays under the 32 KiB deploy cap.
    for (i, chunk) in pool_code.chunks(32).enumerate() {
        let mut w = [0u8; 32];
        w[..chunk.len()].copy_from_slice(chunk);
        let off = 32 * i;
        a.push(&w);
        let (hi, lo) = ((off >> 8) as u8, (off & 0xff) as u8);
        assert!(off >> 16 == 0);
        if hi == 0 {
            a.push1(lo);
        } else {
            a.push1(hi)
                .push1(8)
                .op(Opcode::Shl)
                .push1(lo)
                .op(Opcode::Or);
        }
        a.op(Opcode::MStore);
    }
    a.mload(F_TA)
        .mload(F_TB)
        .op(Opcode::Xor)
        .push(&POOL_SALT_DOMAIN)
        .op(Opcode::Xor)
        .mstore(SALT);
    a.push_u(0)
        .push_u(pool_code.len() as u64)
        .mload(SALT)
        .op(Opcode::Create2)
        .mstore(POOL);
    require_nonzero(&mut a, POOL, fail);

    // Call `pool` with `len` bytes at CB; fault unless the call succeeds.
    let call_pool = |a: &mut Asm, len: u64| {
        a.mload(POOL)
            .push_u(CB)
            .push_u(len)
            .push_u(RET)
            .push_u(0)
            .op(Opcode::Call);
        a.op(Opcode::IsZero).jumpi(fail);
    };
    // set_tokens binds fee_admin = this factory.
    a.push(&w_sel(SELECTOR_SET_TOKENS)).mstore(CB);
    a.mcopy(F_TA, CB + 32).mcopy(F_TB, CB + 64);
    call_pool(&mut a, 96);
    a.push(&w_sel(SELECTOR_SET_SWAP_FEE_BPS)).mstore(CB);
    a.push_u(u64::from(NATIVE_CP_SWAP_FEE_BPS)).mstore(CB + 32);
    call_pool(&mut a, 64);
    a.push(&w_sel(SELECTOR_SET_FEE_ADMIN)).mstore(CB);
    a.push(&NATIVE_CP_NO_FEE_ADMIN.0).mstore(CB + 32);
    call_pool(&mut a, 64);

    // directory.register_pair(token_a, token_b, pool); the v2 directory faults on any rejection.
    a.push(&w_sel(SELECTOR_REGISTER_PAIR)).mstore(CB);
    a.mcopy(F_TA, CB + 32)
        .mcopy(F_TB, CB + 64)
        .mcopy(POOL, CB + 96);
    a.mload(F_DIR)
        .push_u(CB)
        .push_u(128)
        .push_u(RET)
        .push_u(0)
        .op(Opcode::Call);
    a.op(Opcode::IsZero).jumpi(fail);

    a.mcopy(POOL, LOG);
    a.push(&NATIVE_DEX_POOL_FACTORY_V2_TOPIC)
        .mload(F_TA)
        .mload(F_TB)
        .push_u(32)
        .push_u(LOG)
        .op(Opcode::Log3);
    a.return_word(POOL);

    a.mark(fail);
    a.fault();
    a.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::{Interpreter, VmExecutionContext};
    use crate::native_amm::{
        encode_set_fee_admin_calldata, encode_set_swap_fee_bps_calldata, fee_admin_key,
        lp_balance_storage_key, reserve_a_key, reserve_b_key, swap_fee_bps_key, token_a_key,
    };
    use crate::native_amm_v8::{
        constant_product_pool_bytecode_v11, encode_v8_add_liquidity_calldata,
        encode_v8_swap_calldata,
    };
    use crate::native_dex_factory::{
        encode_get_pair_at_calldata, encode_pairs_count_calldata, encode_register_pair_calldata,
        native_dex_factory_pair_occupied_key, native_dex_factory_triplet_storage_key,
    };
    use crate::reference_token::encode_mint_first_calldata;
    use crate::reference_token_v2::{
        encode_approve_calldata, reference_fungible_template_v2_bytecode,
        reference_fungible_template_v4_bytecode,
    };
    use boing_primitives::Account;
    use boing_qa::{check_contract_deploy_full, QaResult, RuleRegistry};
    use boing_state::StateStore;

    const DEPLOYER: AccountId = AccountId([0xde; 32]);
    const USER: AccountId = AccountId([0x11; 32]);
    const ATTACKER: AccountId = AccountId([0x66; 32]);
    const TA_ID: AccountId = AccountId([0xa1; 32]);
    const TB_ID: AccountId = AccountId([0xb1; 32]);

    fn ctx() -> VmExecutionContext {
        VmExecutionContext {
            block_height: 1,
            block_timestamp: 1,
            native_value: false,
            vm_hardening: true,
            blake3_opcode: false,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        }
    }

    struct Env {
        st: StateStore,
        factory: AccountId,
        directory: AccountId,
    }

    impl Env {
        /// Run a call with mainnet beta's 10M per-call budget; `Ok(return data)` or the VM error.
        fn call(&mut self, who: AccountId, to: AccountId, cd: Vec<u8>) -> Result<Vec<u8>, String> {
            let code = self.st.get_contract_code(&to).expect("code").clone();
            let mut it = Interpreter::new(code, 10_000_000);
            let cp = self.st.checkpoint();
            match it.run_with_qa(who, to, &cd, &mut self.st, &RuleRegistry::new(), ctx()) {
                Ok(_) => Ok(it.return_data.clone().unwrap_or_default()),
                Err(e) => {
                    self.st.revert(cp);
                    Err(format!("{e:?}"))
                }
            }
        }
        fn put(&mut self, id: AccountId, code: Vec<u8>) {
            self.st.insert(Account {
                id,
                state: Default::default(),
            });
            self.st.set_contract_code(id, code);
        }
        fn word(&self, c: AccountId, k: [u8; 32]) -> [u8; 32] {
            self.st.get_contract_storage(&c, &k)
        }
        fn count(&self) -> u128 {
            u(self.word(self.directory, native_dex_factory_count_key()))
        }
    }

    fn u(w: [u8; 32]) -> u128 {
        assert!(w[..16].iter().all(|b| *b == 0));
        u128::from_be_bytes(w[16..].try_into().unwrap())
    }

    fn setup() -> Env {
        let factory_code = native_dex_pool_factory_v2_bytecode_for(&USER);
        let factory = create2_contract_address(
            &DEPLOYER,
            &NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT,
            &factory_code,
        );
        let dir_code = native_dex_directory_v2_bytecode(&factory);
        let directory =
            create2_contract_address(&DEPLOYER, &NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT, &dir_code);
        let mut e = Env {
            st: StateStore::new(),
            factory,
            directory,
        };
        e.put(factory, factory_code);
        e.put(directory, dir_code);
        // TA is a strict v4 token, TB the v2 template: pools must work with both.
        for (t, code) in [
            (TA_ID, reference_fungible_template_v4_bytecode()),
            (TB_ID, reference_fungible_template_v2_bytecode()),
        ] {
            e.put(t, code);
            e.call(USER, t, encode_mint_first_calldata(&USER, 1_000_000))
                .unwrap();
        }
        e.put(USER, Vec::new());
        e
    }

    #[test]
    fn bytecode_passes_protocol_qa_and_fits_cap() {
        let f = native_dex_pool_factory_v2_bytecode();
        let d = native_dex_directory_v2_bytecode(&AccountId([9; 32]));
        for code in [&f, &d] {
            assert!(
                code.len() < boing_qa::DEFAULT_MAX_BYTECODE_SIZE,
                "{} bytes",
                code.len()
            );
            let r = check_contract_deploy_full(code, Some("dapp"), None, &RuleRegistry::new());
            assert!(matches!(r, QaResult::Allow | QaResult::Unsure), "{r:?}");
        }
    }

    #[test]
    fn create_pool_deploys_canonical_v12_with_fixed_fee_and_registers() {
        let mut e = setup();
        let predicted = native_dex_v2_pool_address(&e.factory, &TA_ID, &TB_ID);
        assert_eq!(
            predicted,
            native_dex_v2_pool_address(&e.factory, &TB_ID, &TA_ID),
            "pool address is order-independent"
        );
        // One batch: approve predicted pool, create, seed.
        e.call(USER, TA_ID, encode_approve_calldata(&predicted, 1_000))
            .unwrap();
        e.call(USER, TB_ID, encode_approve_calldata(&predicted, 4_000))
            .unwrap();
        let ret = e
            .call(
                USER,
                e.factory,
                encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory),
            )
            .unwrap();
        assert_eq!(ret, predicted.0.to_vec());
        assert_eq!(
            e.st.get_contract_code(&predicted).unwrap().as_slice(),
            constant_product_pool_bytecode_v12().as_slice()
        );
        assert_eq!(u(e.word(predicted, swap_fee_bps_key())), 30);
        assert_eq!(e.word(predicted, fee_admin_key()), NATIVE_CP_NO_FEE_ADMIN.0);
        assert_eq!(e.word(predicted, token_a_key()), TA_ID.0);
        // Directory: v1 layout, readable by existing indexers.
        assert_eq!(e.count(), 1);
        assert_eq!(
            e.word(e.directory, native_dex_factory_triplet_storage_key(0, 2)),
            predicted.0
        );
        assert_eq!(
            e.word(
                e.directory,
                native_dex_factory_pair_occupied_key(&TA_ID, &TB_ID)
            ),
            predicted.0
        );
        let got = e
            .call(USER, e.directory, encode_get_pair_at_calldata(0))
            .unwrap();
        assert_eq!(&got[64..96], &predicted.0);
        let cnt = e
            .call(USER, e.directory, encode_pairs_count_calldata())
            .unwrap();
        assert_eq!(u(cnt.try_into().unwrap()), 1);
        assert!(e
            .call(USER, e.directory, encode_get_pair_at_calldata(1))
            .is_err());

        e.call(
            USER,
            predicted,
            encode_v8_add_liquidity_calldata(1_000, 4_000, 1, 0),
        )
        .unwrap();
        assert_eq!(u(e.word(predicted, reserve_a_key())), 1_000);
        assert_eq!(u(e.word(predicted, reserve_b_key())), 4_000);
        assert_eq!(u(e.word(predicted, lp_balance_storage_key(&USER.0))), 2_000);
        e.call(USER, TA_ID, encode_approve_calldata(&predicted, 100))
            .unwrap();
        e.call(USER, predicted, encode_v8_swap_calldata(0, 100, 1, 0))
            .unwrap();

        // Nobody (not even the creator) can touch the fee or its admin.
        for who in [USER, e.factory, ATTACKER] {
            assert!(e
                .call(who, predicted, encode_set_swap_fee_bps_calldata(1))
                .is_err());
            assert!(e
                .call(who, predicted, encode_set_fee_admin_calldata(&who))
                .is_err());
        }
        assert_eq!(u(e.word(predicted, swap_fee_bps_key())), 30);
    }

    /// Review H4: nobody but the factory can write the directory, so a pair cannot be squatted with
    /// a malicious or fee-controlled pool.
    #[test]
    fn directory_rejects_registrations_not_from_factory() {
        let mut e = setup();
        let evil = AccountId([0xee; 32]);
        e.put(evil, constant_product_pool_bytecode_v11());
        for who in [ATTACKER, USER, DEPLOYER] {
            assert!(e
                .call(
                    who,
                    e.directory,
                    encode_register_pair_calldata(&TA_ID, &TB_ID, &evil)
                )
                .is_err());
        }
        assert_eq!(e.count(), 0);
        // The real pool still gets the pair (created by the factory's creator).
        e.call(
            USER,
            e.factory,
            encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory),
        )
        .unwrap();
        assert_eq!(e.count(), 1);
        assert_eq!(
            e.word(e.directory, native_dex_factory_triplet_storage_key(0, 2)),
            native_dex_v2_pool_address(&e.factory, &TA_ID, &TB_ID).0
        );
    }

    #[test]
    fn create_pool_rejects_bad_input_and_duplicates() {
        let mut e = setup();
        let zero = AccountId([0; 32]);
        for (a, b, d) in [
            (zero, TB_ID, e.directory),
            (TA_ID, zero, e.directory),
            (TA_ID, TA_ID, e.directory),
            (TA_ID, TB_ID, zero),
        ] {
            assert!(e
                .call(USER, e.factory, encode_create_pool_v2_calldata(&a, &b, &d))
                .is_err());
        }
        let mut cd = encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory);
        cd[31] = 0xC0;
        assert!(e.call(USER, e.factory, cd).is_err(), "wrong selector");
        e.call(
            USER,
            e.factory,
            encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory),
        )
        .unwrap();
        // Same pair either way round: the CREATE2 address is taken, and the directory refuses it.
        for (a, b) in [(TA_ID, TB_ID), (TB_ID, TA_ID)] {
            assert!(e
                .call(
                    USER,
                    e.factory,
                    encode_create_pool_v2_calldata(&a, &b, &e.directory)
                )
                .is_err());
        }
        assert_eq!(e.count(), 1);
        // A failed create leaves no state behind (a third token pair still works).
        let tc = AccountId([0xc1; 32]);
        e.put(tc, reference_fungible_template_v2_bytecode());
        e.call(
            USER,
            e.factory,
            encode_create_pool_v2_calldata(&TA_ID, &tc, &e.directory),
        )
        .unwrap();
        assert_eq!(e.count(), 2);
    }

    #[test]
    fn create_pool_fails_with_a_directory_for_another_factory() {
        let mut e = setup();
        let other = native_dex_directory_v2_bytecode(&AccountId([0x77; 32]));
        let other_id = AccountId([0x78; 32]);
        e.put(other_id, other);
        assert!(e
            .call(
                USER,
                e.factory,
                encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &other_id)
            )
            .is_err());
        assert!(e
            .st
            .get_contract_code(&native_dex_v2_pool_address(&e.factory, &TA_ID, &TB_ID))
            .is_none());
    }

    /// `create_pool` plus seeding must fit mainnet beta's 10M per-call budget with room to spare.
    #[test]
    fn create_pool_gas_fits_mainnet_budget() {
        let mut e = setup();
        let code = e.st.get_contract_code(&e.factory).unwrap().clone();
        let mut it = Interpreter::new(code, 10_000_000);
        let cd = encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory);
        let f = e.factory;
        it.run_with_qa(USER, f, &cd, &mut e.st, &RuleRegistry::new(), ctx())
            .unwrap();
        assert!(
            it.gas_used < 8_000_000,
            "create_pool used {} gas",
            it.gas_used
        );
    }

    #[test]
    fn default_factory_is_treasury_only() {
        let code = native_dex_pool_factory_v2_bytecode();
        assert_eq!(
            code,
            native_dex_pool_factory_v2_bytecode_for(&boing_tokenomics::PROTOCOL_TREASURY)
        );
        assert_ne!(code, native_dex_pool_factory_v2_bytecode_for(&USER));
    }

    #[test]
    fn create_pool_rejects_any_caller_but_the_creator() {
        let mut e = setup();
        for who in [ATTACKER, DEPLOYER] {
            assert!(e
                .call(
                    who,
                    e.factory,
                    encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory)
                )
                .is_err());
        }
        assert_eq!(e.count(), 0);
        assert!(e
            .st
            .get_contract_code(&native_dex_v2_pool_address(&e.factory, &TA_ID, &TB_ID))
            .is_none());
    }

    /// GHSA-73r8-xw46-r75r: a pair whose XOR equals a real pair's used to take its address and
    /// directory slot. Only the creator can call `create_pool` now.
    #[test]
    fn xor_colliding_pair_cannot_block_a_real_pair() {
        let mut e = setup();
        let x = AccountId([0x01; 32]);
        let y = AccountId(core::array::from_fn(|i| x.0[i] ^ TA_ID.0[i] ^ TB_ID.0[i]));
        assert_eq!(
            native_dex_v2_pool_salt(&x, &y),
            native_dex_v2_pool_salt(&TA_ID, &TB_ID)
        );
        assert!(e
            .call(
                ATTACKER,
                e.factory,
                encode_create_pool_v2_calldata(&x, &y, &e.directory)
            )
            .is_err());
        e.call(
            USER,
            e.factory,
            encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory),
        )
        .unwrap();
        assert_eq!(e.count(), 1);
    }

    /// GHSA-mpxf-5383-2j7r: a no-code directory used to let the pool be created but never listed.
    #[test]
    fn no_code_directory_cannot_hide_a_real_pair() {
        let mut e = setup();
        let no_code = AccountId([0x88; 32]);
        assert!(e
            .call(
                ATTACKER,
                e.factory,
                encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &no_code)
            )
            .is_err());
        e.call(
            USER,
            e.factory,
            encode_create_pool_v2_calldata(&TA_ID, &TB_ID, &e.directory),
        )
        .unwrap();
        assert_eq!(e.count(), 1);
    }
}
