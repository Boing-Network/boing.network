//! Wall-clock time of one full contract-call gas budget (`GAS_PER_CONTRACT_CALL` = 40M) spent on a
//! single opcode, to keep gas prices and the per-block VM cap honest (internal review 2026-11,
//! VM-1 / VM-3).
//!
//! `cargo run --release -p boing-execution --example vm_worst_case_gas`

use boing_execution::{Interpreter, VmExecutionContext, GAS_PER_CONTRACT_CALL};
use boing_primitives::AccountId;
use boing_qa::RuleRegistry;
use boing_state::StateStore;
use std::time::Instant;

const SELF_ID: AccountId = AccountId([1u8; 32]);
const CALLEE: AccountId = AccountId([2u8; 32]);

/// `prelude`, then `body` unrolled `reps` times followed by `PUSH2 start; JUMP` (stack-neutral bodies).
fn loop_code(prelude: &[u8], body: &[u8], reps: usize) -> Vec<u8> {
    let mut c = prelude.to_vec();
    let start = c.len();
    for _ in 0..reps {
        c.extend_from_slice(body);
    }
    c.extend_from_slice(&[0x61, (start >> 8) as u8, start as u8, 0x56]);
    c
}

fn run(name: &str, code: Vec<u8>, state: &mut StateStore) {
    let ctx = VmExecutionContext {
        vm_hardening: true,
        jump_strict: true,
        ..Default::default()
    };
    let t = Instant::now();
    let r = Interpreter::new(code, GAS_PER_CONTRACT_CALL).run_with_qa(
        SELF_ID,
        SELF_ID,
        &[],
        state,
        &RuleRegistry::new(),
        ctx,
    );
    println!("{name:10} {:>10.1?}  ({:?})", t.elapsed(), r.map(|_| ()));
}

fn main() {
    let mut state = StateStore::new();
    for id in [SELF_ID, CALLEE] {
        state.insert(boing_primitives::Account {
            id,
            state: Default::default(),
        });
    }
    state.set_contract_code(CALLEE, vec![0x00; 32 * 1024]);
    let mut max = vec![0x7f];
    max.extend_from_slice(&[0xff; 32]);
    let mut two_max = max.clone();
    two_max.extend_from_slice(&max);

    run("DIV", loop_code(&max, &[0x80, 0x04], 200), &mut state); // DUP1 DIV
    run("MUL", loop_code(&max, &[0x80, 0x03], 200), &mut state); // DUP1 MUL
    run("ADD", loop_code(&max, &[0x80, 0x01], 200), &mut state); // DUP1 ADD
    run(
        "MULMOD",
        loop_code(&two_max, &[0x80, 0x80, 0x09], 200),
        &mut state,
    );
    run(
        "SLOAD",
        loop_code(&max, &[0x80, 0x54, 0x01], 200),
        &mut state,
    );
    run("JUMP", vec![0x60, 0x00, 0x56], &mut state);
    // CALL a 32 KiB contract (code copied per call): [acc] PUSH32 callee, 4x PUSH1 0, CALL, ADD.
    let mut call = vec![0x60, 0x00];
    let start = call.len();
    call.push(0x7f);
    call.extend_from_slice(&CALLEE.0);
    call.extend_from_slice(&[
        0x60,
        0,
        0x60,
        0,
        0x60,
        0,
        0x60,
        0,
        0xf1,
        0x01,
        0x60,
        start as u8,
        0x56,
    ]);
    run("CALL 32K", call, &mut state);
}
