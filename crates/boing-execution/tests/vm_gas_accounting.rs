//! Internal review 2026-11, VM-2: VM work is always paid for.
//!
//! Before the up-front VM gas rule, a contract call that burned its whole 40M-gas budget and then
//! failed (out of gas, division by zero, a failing nested `CALL`, ...) was charged only the 21k-gas
//! failed-tx fee, and a call whose sender could not pay the fee after running was also charged only
//! that (capped at the balance). One such tx cost ~0.0002 BOING at the micro fee and could keep a
//! validator busy for up to a second (19 s before the `DIV` fix, VM-1).

use boing_execution::{
    max_vm_gas, BlockExecutor, ExecutionHistory, FAILED_TX_GAS, GAS_PER_CONTRACT_CALL,
};
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, BatchCall, Denomination, Transaction,
    TransactionPayload, BASE_UNITS_PER_BOING as B,
};
use boing_state::StateStore;
use boing_tokenomics::{execution_gas_fee_in, NetworkFeePolicy};

const PROPOSER: AccountId = AccountId([0x99; 32]);
const ALICE: AccountId = AccountId([0x01; 32]);
const BURNER: AccountId = AccountId([0xB0; 32]);
const PROXY: AccountId = AccountId([0xB1; 32]);

/// `JUMP 0` forever: runs until out of gas.
fn burner_code() -> Vec<u8> {
    vec![0x60, 0x00, 0x56]
}

/// `CALL BURNER` with zero buffers, then `STOP`.
fn proxy_code() -> Vec<u8> {
    let mut c = vec![0x7f];
    c.extend_from_slice(&BURNER.0);
    c.extend_from_slice(&[0x60, 0, 0x60, 0, 0x60, 0, 0x60, 0, 0xf1, 0x00]);
    c
}

fn state_with(balance: u128) -> StateStore {
    let mut s = StateStore::new();
    s.insert(Account {
        id: ALICE,
        state: AccountState {
            balance,
            ..Default::default()
        },
    });
    for (id, code) in [(BURNER, burner_code()), (PROXY, proxy_code())] {
        s.insert(Account {
            id,
            state: AccountState::default(),
        });
        s.set_contract_code(id, code);
    }
    s
}

fn call(contract: AccountId) -> Transaction {
    Transaction {
        nonce: 0,
        sender: ALICE,
        payload: TransactionPayload::ContractCall {
            contract,
            calldata: vec![],
        },
        access_list: AccessList::new(vec![ALICE, contract], vec![ALICE, contract]),
    }
}

/// Mainnet-like executor: micro fee, base units, with or without the VM-2 rule.
fn executor(upfront: bool) -> BlockExecutor {
    let mut e = BlockExecutor::new();
    e.set_fee_policy(NetworkFeePolicy::micro_fee_default());
    e.set_execution_history(Some(ExecutionHistory {
        vm_gas_upfront_from: upfront.then_some(0),
        ..Default::default()
    }));
    e
}

fn fee_for(gas: u64) -> u128 {
    let p = NetworkFeePolicy::micro_fee_default();
    execution_gas_fee_in(gas, &p, Denomination::BaseUnits).saturating_add(p.extra_fixed_fee)
}

fn run(
    e: &BlockExecutor,
    s: &mut StateStore,
    tx: Transaction,
) -> boing_primitives::ExecutionReceipt {
    let (_, mut r) = e.execute_block(1, 1, &[tx], s, PROPOSER).unwrap();
    r.remove(0)
}

#[test]
fn out_of_gas_call_is_charged_for_the_gas_it_burned() {
    let start = 10 * B;
    let mut s = state_with(start);
    let r = run(&executor(true), &mut s, call(BURNER));
    assert!(!r.success);
    assert_eq!(r.gas_used, GAS_PER_CONTRACT_CALL);
    assert_eq!(
        s.get(&ALICE).unwrap().balance,
        start - fee_for(GAS_PER_CONTRACT_CALL)
    );
    assert_eq!(s.get(&ALICE).unwrap().nonce, 1);
}

#[test]
fn legacy_rule_charges_only_transfer_gas() {
    // Documents the pre-VM-2 behaviour kept for testnet replay (`vm_gas_upfront_from: None`).
    let start = 10 * B;
    let mut s = state_with(start);
    let r = run(&executor(false), &mut s, call(BURNER));
    assert!(!r.success);
    assert_eq!(r.gas_used, FAILED_TX_GAS);
    assert_eq!(
        s.get(&ALICE).unwrap().balance,
        start - fee_for(FAILED_TX_GAS)
    );
}

#[test]
fn failing_nested_call_counts_the_child_gas() {
    let start = 10 * B;
    let mut s = state_with(start);
    let r = run(&executor(true), &mut s, call(PROXY));
    assert!(!r.success);
    assert_eq!(
        r.gas_used, GAS_PER_CONTRACT_CALL,
        "child burned the parent's whole budget"
    );
    assert_eq!(
        s.get(&ALICE).unwrap().balance,
        start - fee_for(GAS_PER_CONTRACT_CALL)
    );
}

#[test]
fn failing_batch_step_counts_the_step_gas() {
    let start = 10 * B;
    let mut s = state_with(start);
    let tx = Transaction {
        nonce: 0,
        sender: ALICE,
        payload: TransactionPayload::Batch {
            calls: vec![BatchCall::ContractCall {
                contract: BURNER,
                calldata: vec![],
            }],
        },
        access_list: AccessList::new(vec![ALICE, BURNER], vec![ALICE, BURNER]),
    };
    let r = run(&executor(true), &mut s, tx);
    assert!(!r.success);
    assert!(
        r.gas_used > GAS_PER_CONTRACT_CALL,
        "batch base + step + full VM budget"
    );
    assert_eq!(s.get(&ALICE).unwrap().balance, start - fee_for(r.gas_used));
}

#[test]
fn call_without_max_fee_fails_before_the_vm_runs() {
    // Enough for the failed-tx fee but not for 40M gas: the VM must not run at all.
    let start = fee_for(GAS_PER_CONTRACT_CALL) - 1;
    let mut s = state_with(start);
    let r = run(&executor(true), &mut s, call(BURNER));
    assert!(!r.success);
    assert!(
        r.error.as_deref().unwrap().contains("maximum VM fee"),
        "{:?}",
        r.error
    );
    assert_eq!(r.gas_used, FAILED_TX_GAS);
    assert_eq!(
        s.get(&ALICE).unwrap().balance,
        start - fee_for(FAILED_TX_GAS)
    );
    assert_eq!(s.get(&ALICE).unwrap().nonce, 1);
}

#[test]
fn successful_call_still_pays_only_the_gas_it_used() {
    // `STOP` contract: the up-front rule is a balance check, not a charge.
    let start = 10 * B;
    let mut s = state_with(start);
    s.set_contract_code(BURNER, vec![0x00]);
    let r = run(&executor(true), &mut s, call(BURNER));
    assert!(r.success, "{:?}", r.error);
    assert!(r.gas_used < 1_000);
    assert_eq!(s.get(&ALICE).unwrap().balance, start - fee_for(r.gas_used));
}

#[test]
fn max_vm_gas_covers_every_vm_payload() {
    assert_eq!(
        max_vm_gas(&call(BURNER).payload),
        Some(GAS_PER_CONTRACT_CALL)
    );
    assert_eq!(
        max_vm_gas(&TransactionPayload::Transfer {
            to: BURNER,
            amount: 1
        }),
        None
    );
    assert!(max_vm_gas(&TransactionPayload::ContractDeploy {
        bytecode: vec![0x00],
        create2_salt: None
    })
    .is_some());
}

/// Mainnet-style executor with its own per-call budget (`contract_call_gas_limit`).
fn executor_with_call_limit(limit: u64) -> BlockExecutor {
    let mut e = BlockExecutor::new();
    e.set_fee_policy(NetworkFeePolicy::micro_fee_default());
    e.set_execution_history(Some(ExecutionHistory {
        vm_gas_upfront_from: Some(0),
        contract_call_gas_limit: Some(limit),
        ..Default::default()
    }));
    e
}

#[test]
fn network_call_limit_bounds_the_budget_and_the_upfront_check() {
    const LIMIT: u64 = 10_000_000;
    let e = executor_with_call_limit(LIMIT);
    assert_eq!(e.vm().call_gas_limit(), LIMIT);
    assert_eq!(e.vm().max_vm_gas(&call(BURNER).payload), Some(LIMIT));
    // 0.1 BOING at the micro fee.
    assert_eq!(fee_for(LIMIT), B / 10);

    // A sender holding just the 10M-gas fee can call; the loop stops at 10M and pays for it.
    let start = fee_for(LIMIT);
    let mut s = state_with(start);
    let r = run(&e, &mut s, call(BURNER));
    assert!(!r.success);
    assert_eq!(r.gas_used, LIMIT);
    assert_eq!(s.get(&ALICE).unwrap().balance, 0);

    // One base unit less: refused before the VM runs.
    let mut s = state_with(start - 1);
    let r = run(&e, &mut s, call(BURNER));
    assert!(r.error.as_deref().unwrap().contains("maximum VM fee"));
    assert_eq!(r.gas_used, FAILED_TX_GAS);
}

#[test]
fn no_network_call_limit_keeps_40m() {
    let e = executor(true);
    assert_eq!(e.vm().call_gas_limit(), GAS_PER_CONTRACT_CALL);
}

// ---- Declared per-tx gas limit (signed into the tx; `0` = network default) ----

fn run_declared(
    e: &BlockExecutor,
    s: &mut StateStore,
    tx: Transaction,
    gas_limit: u64,
) -> boing_primitives::ExecutionReceipt {
    let (_, mut r) = e
        .execute_block_full(1, 1, &[tx], s, PROPOSER, &[], &[gas_limit])
        .unwrap();
    r.remove(0)
}

#[test]
fn declared_limit_lowers_the_upfront_reserve() {
    // 300k gas declared: the sender only needs the fee for 300k gas, not 40M.
    const DECLARED: u64 = 300_000;
    let mut s = state_with(fee_for(DECLARED));
    s.set_contract_code(BURNER, vec![0x00]); // STOP
    let r = run_declared(&executor(true), &mut s, call(BURNER), DECLARED);
    assert!(r.success, "{:?}", r.error);
    assert_eq!(
        s.get(&ALICE).unwrap().balance,
        fee_for(DECLARED) - fee_for(r.gas_used)
    );

    // Same balance without a declared limit: refused before the VM runs.
    let mut s = state_with(fee_for(DECLARED));
    s.set_contract_code(BURNER, vec![0x00]);
    let r = run(&executor(true), &mut s, call(BURNER));
    assert!(r.error.as_deref().unwrap().contains("maximum VM fee"));
}

#[test]
fn declared_limit_caps_the_interpreter() {
    const DECLARED: u64 = 250_000;
    let start = 10 * B;
    let mut s = state_with(start);
    let r = run_declared(&executor(true), &mut s, call(BURNER), DECLARED);
    assert!(!r.success);
    assert_eq!(r.gas_used, DECLARED);
    assert_eq!(s.get(&ALICE).unwrap().balance, start - fee_for(DECLARED));
    assert_eq!(s.get(&ALICE).unwrap().nonce, 1);
}

#[test]
fn declared_limit_above_network_budget_is_capped() {
    let e = executor_with_call_limit(10_000_000);
    let mut s = state_with(10 * B);
    let r = run_declared(&e, &mut s, call(BURNER), 50_000_000);
    assert_eq!(r.gas_used, 10_000_000);
}

#[test]
fn declared_limit_below_fixed_deploy_gas_fails_out_of_gas() {
    let mut s = state_with(10 * B);
    let tx = Transaction {
        nonce: 0,
        sender: ALICE,
        payload: TransactionPayload::ContractDeploy {
            bytecode: vec![0x00],
            create2_salt: None,
        },
        access_list: AccessList::new(vec![ALICE], vec![ALICE]),
    };
    let r = run_declared(&executor(true), &mut s, tx, 1_000);
    assert!(!r.success);
    assert!(r.error.as_deref().unwrap().contains("gas"), "{:?}", r.error);
    assert_eq!(s.get(&ALICE).unwrap().nonce, 1);
}

#[test]
fn declared_limits_are_refused_before_activation() {
    let mut s = state_with(10 * B);
    let err = executor(false)
        .execute_block_full(1, 1, &[call(BURNER)], &mut s, PROPOSER, &[], &[100_000])
        .unwrap_err();
    assert!(err.to_string().contains("not active"), "{err}");
    // All-zero limits are fine (same as none).
    executor(false)
        .execute_block_full(1, 1, &[call(BURNER)], &mut s, PROPOSER, &[], &[0])
        .unwrap();
}
