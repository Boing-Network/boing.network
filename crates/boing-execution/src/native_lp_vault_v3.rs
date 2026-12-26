//! **LP vault v3**: the [LP vault v2](crate::native_lp_vault_v2) runtime with the pairing
//! (`pool`, `token_a`, `token_b`) **written at deploy time** by init code, and **no configure
//! entry point**.
//!
//! v2 has a first-writer-wins `configure` (security review M14): anyone who calls it before the
//! deployer can pair a fresh vault with their own pool, so operators had to deploy and configure in
//! one Batch. v3 closes the gap for good: the deploy payload is `0xFD || init`, the init code stores
//! the pairing and `RETURN`s the runtime, all inside the deploy transaction. There is no window in
//! which the vault exists but is unpaired, and no call can change the pairing afterwards.
//!
//! Because the pairing is part of the deploy bytecode, a CREATE2 deploy
//! ([`NATIVE_LP_VAULT_V3_CREATE2_SALT`]) gives every `(deployer, pool, token_a, token_b)` its own
//! predictable address ([`native_lp_vault_v3_create2_address`]).
//!
//! | Selector | Words after selector |
//! |---|---|
//! | `0xC1` deposit | `amount_a`, `amount_b`, `min_shares`, `deadline` -> returns shares minted |
//! | `0xC2` withdraw | `shares`, `min_a`, `min_b`, `deadline` |
//! | `0xC3` transfer_shares | `to`, `amount` |
//!
//! `0xC0` (v2 configure) and every other selector fault. Calldata, storage layout (`k[31]` =
//! `0xe1` configured, `0xe2` pool, `0xe3` token A, `0xe4` token B, `0xe5` total shares, `0xe6`
//! lock; shares at `holder ^ "BOING_LP_VAULT_V2_SHARES"`) and log topics are **the same as v2**,
//! so v2 readers and encoders work on a v3 vault unchanged. The init code also emits one
//! [`LP_VAULT_V3_TOPIC_CREATED`] log (`topic1` = deployer, data = `pool ‖ token_a ‖ token_b`).
//!
//! Init faults (so the deploy fails) unless all three addresses are non-zero and the tokens differ.
//!
//! ## Deploy payload layout
//!
//! `0xFD ‖ 0x7F pool ‖ 0x7F token_a ‖ 0x7F token_b ‖ tail`, where `tail`
//! ([`native_lp_vault_v3_init_tail`]) does not depend on the pairing. SDKs build the payload by
//! concatenation (`NATIVE_LP_VAULT_V3_INIT_TAIL_HEX` in `boing-sdk`).

use boing_primitives::{create2_contract_address, AccountId, CONTRACT_DEPLOY_INIT_CODE_MARKER};

use crate::asm::Asm;
use crate::bytecode::Opcode;
use crate::native_lp_vault_v2::{
    lp_vault_runtime, lp_vault_v2_configured_key, lp_vault_v2_pool_key, lp_vault_v2_token_a_key,
    lp_vault_v2_token_b_key,
};

/// CREATE2 salt for [`native_lp_vault_v3_deploy_bytecode`].
pub const NATIVE_LP_VAULT_V3_CREATE2_SALT: [u8; 32] =
    *b"BOING_LP_VAULT_V3\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

/// Init log topic0; topic1 = deployer, data = `pool ‖ token_a ‖ token_b`.
pub const LP_VAULT_V3_TOPIC_CREATED: [u8; 32] =
    *b"BOING_LP_VAULT_V3_CREATED\x00\x00\x00\x00\x00\x00\x00";

/// Bytes before the pairing-independent tail: three `PUSH32 <address>` (marker excluded).
pub const LP_VAULT_V3_INIT_PREFIX_LEN: usize = 3 * 33;

/// v3 runtime: v2 without the `0xC0` configure entry point.
#[must_use]
pub fn native_lp_vault_v3_runtime_bytecode() -> Vec<u8> {
    lp_vault_runtime(false, false)
}

/// LP vault **v4** runtime: v3 (deploy-time pairing, no configure) with **hashed share keys**
/// ([`crate::native_lp_vault_v2::lp_vault_v4_share_key`]). In v2/v3 a share slot is
/// `holder ^ LP_VAULT_V2_SHARE_XOR`, so `transfer_shares` to a crafted recipient rewrites the pool
/// pointer (GHSA-93wf-cgv7-7rw6). Selectors, calldata, configuration slots and logs are v3's. Needs
/// the Blake3 opcode (testnet height 260,000).
#[must_use]
pub fn native_lp_vault_v4_runtime_bytecode() -> Vec<u8> {
    lp_vault_runtime(false, true)
}

/// CREATE2 salt for [`native_lp_vault_v4_deploy_bytecode`].
pub const NATIVE_LP_VAULT_V4_CREATE2_SALT: [u8; 32] =
    *b"BOING_LP_VAULT_V4\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

// Init scratch memory: config words below the runtime image, which is written last from offset 0.
const M_POOL: u64 = 0;
const M_TA: u64 = 32;
const M_TB: u64 = 64;

fn init_body(pool: &AccountId, token_a: &AccountId, token_b: &AccountId, v4: bool) -> Vec<u8> {
    let mut a = Asm::new();
    let fail = a.label();
    a.push(&pool.0).push(&token_a.0).push(&token_b.0);
    debug_assert_eq!(LP_VAULT_V3_INIT_PREFIX_LEN, 99);
    // Stack (top last): pool, token_a, token_b.
    a.mstore(M_TB).mstore(M_TA).mstore(M_POOL);
    for m in [M_POOL, M_TA, M_TB] {
        a.mload(m).op(Opcode::IsZero).jumpi(fail);
    }
    a.mload(M_TA).mload(M_TB).op(Opcode::Eq).jumpi(fail);
    a.mload(M_POOL).sstore_key(&lp_vault_v2_pool_key());
    a.mload(M_TA).sstore_key(&lp_vault_v2_token_a_key());
    a.mload(M_TB).sstore_key(&lp_vault_v2_token_b_key());
    a.push_u(1).sstore_key(&lp_vault_v2_configured_key());
    a.push(&LP_VAULT_V3_TOPIC_CREATED)
        .op(Opcode::Caller)
        .push_u(96)
        .push_u(M_POOL)
        .op(Opcode::Log2);
    // Copy the runtime image to memory[0..] and return it.
    let mut rt = if v4 {
        native_lp_vault_v4_runtime_bytecode()
    } else {
        native_lp_vault_v3_runtime_bytecode()
    };
    let len = rt.len() as u64;
    rt.resize(rt.len().div_ceil(32) * 32, 0);
    for (i, ch) in rt.chunks_exact(32).enumerate() {
        let mut w = [0u8; 32];
        w.copy_from_slice(ch);
        a.push(&w).mstore(32 * i as u64);
    }
    a.push_u(len).push_u(0).op(Opcode::Return);
    a.mark(fail);
    a.fault();
    a.finish()
}

/// Pairing-independent init tail (everything after the three `PUSH32 <address>`).
#[must_use]
pub fn native_lp_vault_v3_init_tail() -> Vec<u8> {
    let one = AccountId([1; 32]);
    let two = AccountId([2; 32]);
    init_body(&one, &one, &two, false)[LP_VAULT_V3_INIT_PREFIX_LEN..].to_vec()
}

/// v4 twin of [`native_lp_vault_v3_init_tail`] (same prefix layout).
#[must_use]
pub fn native_lp_vault_v4_init_tail() -> Vec<u8> {
    let one = AccountId([1; 32]);
    let two = AccountId([2; 32]);
    init_body(&one, &one, &two, true)[LP_VAULT_V3_INIT_PREFIX_LEN..].to_vec()
}

/// v4 deploy payload (`0xFD ‖ init`), same layout as v3. Deploy with purpose `dapp`.
#[must_use]
pub fn native_lp_vault_v4_deploy_bytecode(
    pool: &AccountId,
    token_a: &AccountId,
    token_b: &AccountId,
) -> Vec<u8> {
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(init_body(pool, token_a, token_b, true));
    out
}

/// Address of a v4 vault deployed by `deployer` with [`NATIVE_LP_VAULT_V4_CREATE2_SALT`].
#[must_use]
pub fn native_lp_vault_v4_create2_address(
    deployer: &AccountId,
    pool: &AccountId,
    token_a: &AccountId,
    token_b: &AccountId,
) -> AccountId {
    create2_contract_address(
        deployer,
        &NATIVE_LP_VAULT_V4_CREATE2_SALT,
        &native_lp_vault_v4_deploy_bytecode(pool, token_a, token_b),
    )
}

/// Full deploy payload (`0xFD ‖ init`) for a vault paired with `pool` / `token_a` / `token_b`.
/// Deploy with purpose `dapp` (and optionally [`NATIVE_LP_VAULT_V3_CREATE2_SALT`]).
#[must_use]
pub fn native_lp_vault_v3_deploy_bytecode(
    pool: &AccountId,
    token_a: &AccountId,
    token_b: &AccountId,
) -> Vec<u8> {
    let mut out = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
    out.extend(init_body(pool, token_a, token_b, false));
    out
}

/// Address of a v3 vault deployed by `deployer` with [`NATIVE_LP_VAULT_V3_CREATE2_SALT`].
#[must_use]
pub fn native_lp_vault_v3_create2_address(
    deployer: &AccountId,
    pool: &AccountId,
    token_a: &AccountId,
    token_b: &AccountId,
) -> AccountId {
    create2_contract_address(
        deployer,
        &NATIVE_LP_VAULT_V3_CREATE2_SALT,
        &native_lp_vault_v3_deploy_bytecode(pool, token_a, token_b),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::{Interpreter, VmExecutionContext};
    use crate::native_amm::encode_set_tokens_calldata;
    use crate::native_amm_v8::{
        constant_product_pool_bytecode_v10, constant_product_pool_bytecode_v11,
        constant_product_pool_bytecode_v12, constant_product_pool_bytecode_v8,
        constant_product_pool_bytecode_v9, encode_v8_add_liquidity_calldata,
    };
    use crate::native_lp_vault_v2::{
        encode_lp_vault_v2_configure_calldata, encode_lp_vault_v2_deposit_calldata,
        encode_lp_vault_v2_transfer_shares_calldata, encode_lp_vault_v2_withdraw_calldata,
        lp_vault_v2_lock_key, lp_vault_v2_share_key, lp_vault_v2_total_shares_key,
        native_lp_vault_v2_bytecode,
    };
    use crate::reference_token::{
        amount_word, encode_mint_first_calldata, REF_FUNGIBLE_BALANCE_XOR,
    };
    use crate::reference_token_v2::{
        encode_approve_calldata, reference_fungible_template_v2_bytecode,
    };
    use crate::vm::Vm;
    use boing_primitives::{AccessList, Account, AccountState, Transaction, TransactionPayload};
    use boing_qa::RuleRegistry;
    use boing_state::StateStore;

    const ALICE: AccountId = AccountId([0xa1; 32]);
    const BOB: AccountId = AccountId([0xb2; 32]);
    const MALLORY: AccountId = AccountId([0xee; 32]);
    const TA: AccountId = AccountId([0x0a; 32]);
    const TB: AccountId = AccountId([0x0b; 32]);
    const POOL: AccountId = AccountId([0x91; 32]);
    const EVIL_POOL: AccountId = AccountId([0x66; 32]);

    fn tail(w: &[u8; 32]) -> u128 {
        u128::from_be_bytes(w[16..32].try_into().unwrap())
    }

    fn ctx() -> VmExecutionContext {
        VmExecutionContext {
            block_height: 100,
            block_timestamp: 0,
            native_value: false,
            vm_hardening: true,
            blake3_opcode: true,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        }
    }

    fn call(st: &mut StateStore, who: AccountId, to: AccountId, cd: &[u8]) -> Option<Vec<u8>> {
        let cp = st.checkpoint();
        let code = st.get_contract_code(&to).unwrap().clone();
        let mut it = Interpreter::new(code, 40_000_000);
        match it.run_with_qa(who, to, cd, st, &RuleRegistry::new(), ctx()) {
            Ok(_) => Some(it.return_data.clone().unwrap_or_default()),
            Err(_) => {
                st.revert(cp);
                None
            }
        }
    }
    fn ok(st: &mut StateStore, who: AccountId, to: AccountId, cd: &[u8]) -> Vec<u8> {
        call(st, who, to, cd).expect("call should succeed")
    }
    fn bal(st: &StateStore, t: AccountId, who: AccountId) -> u128 {
        let mut k = [0u8; 32];
        for i in 0..32 {
            k[i] = who.0[i] ^ REF_FUNGIBLE_BALANCE_XOR[i];
        }
        tail(&st.get_contract_storage(&t, &k))
    }

    fn put(st: &mut StateStore, id: AccountId, code: Option<Vec<u8>>) {
        st.insert(Account {
            id,
            state: AccountState {
                balance: 10_000_000,
                ..Default::default()
            },
        });
        if let Some(c) = code {
            st.set_contract_code(id, c);
        }
    }

    /// Run the init code exactly as the deploy path does: `Interpreter` on the init body with
    /// `CALLER = deployer`, `ADDRESS = vault`, then install the returned runtime.
    fn deploy_init(
        st: &mut StateStore,
        deployer: AccountId,
        vault: AccountId,
        payload: &[u8],
    ) -> bool {
        assert_eq!(payload[0], CONTRACT_DEPLOY_INIT_CODE_MARKER);
        put(st, vault, None);
        let cp = st.checkpoint();
        let mut it = Interpreter::new(payload[1..].to_vec(), 5_000_000);
        match it.run_with_qa(deployer, vault, &[], st, &RuleRegistry::new(), ctx()) {
            Ok(_) => {
                st.set_contract_code(vault, it.return_data.take().unwrap_or_default());
                true
            }
            Err(_) => {
                st.revert(cp);
                false
            }
        }
    }

    /// Tokens + a seeded TA/TB pool built from `pool_code`, BOB funded.
    fn env(pool_code: Vec<u8>) -> StateStore {
        let mut st = StateStore::new();
        for id in [ALICE, BOB, MALLORY] {
            put(&mut st, id, None);
        }
        for t in [TA, TB] {
            put(&mut st, t, Some(reference_fungible_template_v2_bytecode()));
        }
        put(&mut st, POOL, Some(pool_code));
        for t in [TA, TB] {
            ok(
                &mut st,
                ALICE,
                t,
                &encode_mint_first_calldata(&ALICE, 10_000_000),
            );
        }
        ok(&mut st, ALICE, POOL, &encode_set_tokens_calldata(&TA, &TB));
        ok(
            &mut st,
            ALICE,
            TA,
            &encode_approve_calldata(&POOL, 1_000_000),
        );
        ok(
            &mut st,
            ALICE,
            TB,
            &encode_approve_calldata(&POOL, 2_000_000),
        );
        ok(
            &mut st,
            ALICE,
            POOL,
            &encode_v8_add_liquidity_calldata(1_000_000, 2_000_000, 1, 0),
        );
        for t in [TA, TB] {
            ok(
                &mut st,
                ALICE,
                t,
                &crate::reference_token::encode_transfer_calldata(&BOB, 100_000),
            );
        }
        st
    }

    #[test]
    fn runtime_is_v2_without_configure_and_tail_is_pairing_independent() {
        let rt = native_lp_vault_v3_runtime_bytecode();
        assert!(rt.len() < native_lp_vault_v2_bytecode().len());
        let p = native_lp_vault_v3_deploy_bytecode(&POOL, &TA, &TB);
        let q = native_lp_vault_v3_deploy_bytecode(&EVIL_POOL, &TB, &TA);
        let tail = native_lp_vault_v3_init_tail();
        for (x, (pool, a, b)) in [(&p, (POOL, TA, TB)), (&q, (EVIL_POOL, TB, TA))] {
            let mut expect = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
            for acc in [pool, a, b] {
                expect.push(Opcode::Push32 as u8);
                expect.extend_from_slice(&acc.0);
            }
            expect.extend_from_slice(&tail);
            assert_eq!(x, &expect);
        }
        // Different pairings give different CREATE2 addresses for the same deployer.
        assert_ne!(
            native_lp_vault_v3_create2_address(&ALICE, &POOL, &TA, &TB),
            native_lp_vault_v3_create2_address(&ALICE, &EVIL_POOL, &TA, &TB)
        );
    }

    #[test]
    fn deploy_stores_the_pairing_and_nothing_can_change_it() {
        let mut st = env(constant_product_pool_bytecode_v9());
        let vault = AccountId([0xd3; 32]);
        assert!(deploy_init(
            &mut st,
            ALICE,
            vault,
            &native_lp_vault_v3_deploy_bytecode(&POOL, &TA, &TB)
        ));
        assert_eq!(
            st.get_contract_code(&vault).unwrap(),
            &native_lp_vault_v3_runtime_bytecode()
        );
        let w = |st: &StateStore, k| st.get_contract_storage(&vault, &k);
        assert_eq!(w(&st, lp_vault_v2_pool_key()), POOL.0);
        assert_eq!(w(&st, lp_vault_v2_token_a_key()), TA.0);
        assert_eq!(w(&st, lp_vault_v2_token_b_key()), TB.0);
        assert_eq!(tail(&w(&st, lp_vault_v2_configured_key())), 1);
        // The v2 front-run: MALLORY (or ALICE) calls configure. There is no such entry point.
        for who in [MALLORY, ALICE] {
            assert!(call(
                &mut st,
                who,
                vault,
                &encode_lp_vault_v2_configure_calldata(&EVIL_POOL, &TA, &TB)
            )
            .is_none());
        }
        assert_eq!(w(&st, lp_vault_v2_pool_key()), POOL.0);
        assert_eq!(w(&st, lp_vault_v2_lock_key()), [0u8; 32]);
    }

    #[test]
    fn init_rejects_bad_pairings() {
        let z = AccountId([0; 32]);
        for (i, (p, a, b)) in [(z, TA, TB), (POOL, z, TB), (POOL, TA, z), (POOL, TA, TA)]
            .into_iter()
            .enumerate()
        {
            let mut st = env(constant_product_pool_bytecode_v9());
            let vault = AccountId([0xe0 + i as u8; 32]);
            assert!(!deploy_init(
                &mut st,
                ALICE,
                vault,
                &native_lp_vault_v3_deploy_bytecode(&p, &a, &b)
            ));
            assert_eq!(
                st.get_contract_storage(&vault, &lp_vault_v2_configured_key()),
                [0u8; 32]
            );
        }
    }

    #[test]
    fn deposit_withdraw_and_transfer_work_on_custody_pools_v8_to_v12() {
        for pool_code in [
            constant_product_pool_bytecode_v8(),
            constant_product_pool_bytecode_v9(),
            constant_product_pool_bytecode_v10(),
            constant_product_pool_bytecode_v11(),
            constant_product_pool_bytecode_v12(),
        ] {
            let mut st = env(pool_code);
            let vault = AccountId([0xd3; 32]);
            assert!(deploy_init(
                &mut st,
                ALICE,
                vault,
                &native_lp_vault_v3_deploy_bytecode(&POOL, &TA, &TB)
            ));
            ok(&mut st, BOB, TA, &encode_approve_calldata(&vault, 10_000));
            ok(&mut st, BOB, TB, &encode_approve_calldata(&vault, 20_000));
            let r = ok(
                &mut st,
                BOB,
                vault,
                &encode_lp_vault_v2_deposit_calldata(10_000, 20_000, 1, 0),
            );
            let shares = tail(&r.clone().try_into().unwrap());
            assert!(shares > 0);
            assert_eq!(r, amount_word(shares).to_vec());
            let sh = |st: &StateStore, who: AccountId| {
                tail(&st.get_contract_storage(&vault, &lp_vault_v2_share_key(&who)))
            };
            assert_eq!(sh(&st, BOB), shares);
            ok(
                &mut st,
                BOB,
                vault,
                &encode_lp_vault_v2_transfer_shares_calldata(&ALICE, 1),
            );
            ok(
                &mut st,
                BOB,
                vault,
                &encode_lp_vault_v2_withdraw_calldata(shares - 1, 1, 1, 0),
            );
            assert_eq!(sh(&st, BOB), 0);
            assert_eq!(
                tail(&st.get_contract_storage(&vault, &lp_vault_v2_total_shares_key())),
                1
            );
            assert!(bal(&st, TA, BOB) > 90_000 && bal(&st, TB, BOB) > 80_000);
            assert_eq!((bal(&st, TA, vault), bal(&st, TB, vault)), (0, 0));
        }
    }

    #[test]
    fn real_deploy_path_with_create2_purpose_and_qa() {
        use boing_qa::{check_contract_deploy_full, QaResult};
        let payload = native_lp_vault_v3_deploy_bytecode(&POOL, &TA, &TB);
        let r = check_contract_deploy_full(&payload, Some("dapp"), None, &RuleRegistry::new());
        assert!(matches!(r, QaResult::Allow), "{r:?}");
        let r = check_contract_deploy_full(
            &native_lp_vault_v3_runtime_bytecode(),
            Some("dapp"),
            None,
            &RuleRegistry::new(),
        );
        assert!(matches!(r, QaResult::Allow), "{r:?}");

        let mut st = env(constant_product_pool_bytecode_v9());
        let vm = Vm::new();
        let tx = Transaction {
            nonce: 0,
            sender: ALICE,
            payload: TransactionPayload::ContractDeployWithPurpose {
                bytecode: payload,
                purpose_category: "dapp".into(),
                description_hash: None,
                create2_salt: Some(NATIVE_LP_VAULT_V3_CREATE2_SALT),
            },
            access_list: AccessList::default(),
        };
        let out = vm.execute(&tx, &mut st).expect("deploy");
        let vault = native_lp_vault_v3_create2_address(&ALICE, &POOL, &TA, &TB);
        assert_eq!(
            st.get_contract_code(&vault).unwrap(),
            &native_lp_vault_v3_runtime_bytecode()
        );
        assert_eq!(
            st.get_contract_storage(&vault, &lp_vault_v2_pool_key()),
            POOL.0
        );
        assert_eq!(out.logs.len(), 1);
        assert_eq!(out.logs[0].topics[0], LP_VAULT_V3_TOPIC_CREATED);
        assert_eq!(out.logs[0].topics[1], ALICE.0);
        assert_eq!(out.logs[0].data, [POOL.0, TA.0, TB.0].concat());
    }

    // ---- v4 (hashed share keys) ----
    use crate::native_lp_vault_v2::lp_vault_v4_share_key;

    fn v4_vault_with_bob_shares(pool_code: Vec<u8>) -> (StateStore, AccountId, u128) {
        let mut st = env(pool_code);
        let vault = AccountId([0xd4; 32]);
        assert!(deploy_init(
            &mut st,
            ALICE,
            vault,
            &native_lp_vault_v4_deploy_bytecode(&POOL, &TA, &TB)
        ));
        assert_eq!(
            st.get_contract_code(&vault).unwrap(),
            &native_lp_vault_v4_runtime_bytecode()
        );
        ok(&mut st, BOB, TA, &encode_approve_calldata(&vault, 10_000));
        ok(&mut st, BOB, TB, &encode_approve_calldata(&vault, 20_000));
        let r = ok(
            &mut st,
            BOB,
            vault,
            &encode_lp_vault_v2_deposit_calldata(10_000, 20_000, 1, 0),
        );
        (st, vault, tail(&r.try_into().unwrap()))
    }

    #[test]
    fn v4_deposit_withdraw_and_transfer_on_hashed_slots() {
        for pool_code in [
            constant_product_pool_bytecode_v8(),
            constant_product_pool_bytecode_v10(),
            constant_product_pool_bytecode_v12(),
        ] {
            let (mut st, vault, shares) = v4_vault_with_bob_shares(pool_code);
            assert!(shares > 0);
            let sh = |st: &StateStore, who: AccountId| {
                tail(&st.get_contract_storage(&vault, &lp_vault_v4_share_key(&who)))
            };
            assert_eq!(sh(&st, BOB), shares);
            assert_eq!(
                st.get_contract_storage(&vault, &lp_vault_v2_share_key(&BOB)),
                [0u8; 32]
            );
            ok(
                &mut st,
                BOB,
                vault,
                &encode_lp_vault_v2_transfer_shares_calldata(&ALICE, 1),
            );
            assert_eq!(sh(&st, ALICE), 1);
            ok(
                &mut st,
                BOB,
                vault,
                &encode_lp_vault_v2_withdraw_calldata(shares - 1, 1, 1, 0),
            );
            assert_eq!(sh(&st, BOB), 0);
            assert!(bal(&st, TA, BOB) > 90_000 && bal(&st, TB, BOB) > 80_000);
        }
    }

    /// GHSA-93wf-cgv7-7rw6: on v3 a one-share transfer to `pool_key ^ SHARE_XOR` rewrites the pool
    /// pointer; on v4 the configuration slots cannot be reached and withdrawals still pay out.
    #[test]
    fn v4_share_transfers_cannot_touch_configuration() {
        use crate::native_lp_vault_v2::LP_VAULT_V2_SHARE_XOR;
        let cfg = [
            lp_vault_v2_configured_key(),
            lp_vault_v2_pool_key(),
            lp_vault_v2_token_a_key(),
            lp_vault_v2_token_b_key(),
            lp_vault_v2_total_shares_key(),
            lp_vault_v2_lock_key(),
        ];
        let aliases = |k: &[u8; 32]| {
            let mut x = [0u8; 32];
            for i in 0..32 {
                x[i] = k[i] ^ LP_VAULT_V2_SHARE_XOR[i];
            }
            [AccountId(x), AccountId(*k)]
        };

        // v3 is vulnerable (pinned).
        let mut st = env(constant_product_pool_bytecode_v10());
        let v3 = AccountId([0xd3; 32]);
        assert!(deploy_init(
            &mut st,
            ALICE,
            v3,
            &native_lp_vault_v3_deploy_bytecode(&POOL, &TA, &TB)
        ));
        ok(&mut st, BOB, TA, &encode_approve_calldata(&v3, 10_000));
        ok(&mut st, BOB, TB, &encode_approve_calldata(&v3, 20_000));
        ok(
            &mut st,
            BOB,
            v3,
            &encode_lp_vault_v2_deposit_calldata(10_000, 20_000, 1, 0),
        );
        ok(
            &mut st,
            BOB,
            v3,
            &encode_lp_vault_v2_transfer_shares_calldata(&aliases(&lp_vault_v2_pool_key())[0], 1),
        );
        assert_ne!(
            st.get_contract_storage(&v3, &lp_vault_v2_pool_key()),
            POOL.0
        );

        let (mut st, vault, shares) =
            v4_vault_with_bob_shares(constant_product_pool_bytecode_v10());
        let before: Vec<_> = cfg
            .iter()
            .map(|k| st.get_contract_storage(&vault, k))
            .collect();
        for k in &cfg[..4] {
            for r in aliases(k) {
                let _ = call(
                    &mut st,
                    BOB,
                    vault,
                    &encode_lp_vault_v2_transfer_shares_calldata(&r, 1),
                );
            }
        }
        let moved = 8u128;
        let after: Vec<_> = cfg
            .iter()
            .map(|k| st.get_contract_storage(&vault, k))
            .collect();
        assert_eq!(before[..4], after[..4], "pairing untouched");
        assert_eq!(before[4], after[4], "total shares untouched");
        let a0 = bal(&st, TA, BOB);
        ok(
            &mut st,
            BOB,
            vault,
            &encode_lp_vault_v2_withdraw_calldata(shares - moved, 1, 1, 0),
        );
        assert!(bal(&st, TA, BOB) > a0, "withdraw still pays out");
    }

    #[test]
    fn v4_passes_qa_and_tail_is_pairing_independent() {
        use boing_qa::{check_contract_deploy_full, QaResult};
        let payload = native_lp_vault_v4_deploy_bytecode(&POOL, &TA, &TB);
        let r = check_contract_deploy_full(
            &payload,
            Some("dapp"),
            None,
            &RuleRegistry::new().with_blake3_opcodes(true),
        );
        assert!(matches!(r, QaResult::Allow), "{r:?}");
        assert!(payload.ends_with(&native_lp_vault_v4_init_tail()));
        assert_ne!(
            native_lp_vault_v4_create2_address(&ALICE, &POOL, &TA, &TB),
            native_lp_vault_v3_create2_address(&ALICE, &POOL, &TA, &TB)
        );
    }
}
