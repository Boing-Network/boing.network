//! Structured fuzzing of the Boing VM interpreter (property tests, run in normal CI).
//!
//! Random byte strings die on the first invalid opcode, so these tests generate *programs*: a
//! weighted mix of every opcode plus `PUSH1..PUSH32` with values biased toward the interesting
//! edges (0, 1, small offsets, `2^64-1`, `2^255`, all-ones). Programs can `CALL` themselves
//! (`ADDRESS` + `CALL`) to exercise nested frames and the call-depth cap, and `CREATE2` their own
//! code.
//!
//! Properties, all under the mainnet rule set (hardening, strict jumps, native value, Blake3):
//! - the interpreter never panics (a panic during block execution is a chain halt);
//! - a successful run never reports `gas_used > gas_limit`;
//! - execution is deterministic: two runs from identical state give the same result, gas, return
//!   data, logs and state root (any divergence is a consensus split);
//! - memory and stack stay within their caps.

use boing_execution::{Interpreter, VmExecutionContext};
use boing_primitives::{Account, AccountId, AccountState};
use boing_qa::RuleRegistry;
use boing_state::StateStore;
use proptest::prelude::*;

const CONTRACT: AccountId = AccountId([0x11; 32]);
const CALLER: AccountId = AccountId([0x22; 32]);
const GAS_LIMIT: u64 = 2_000_000;

/// Every non-PUSH opcode the interpreter knows (see `bytecode.rs`).
const OPS: &[u8] = &[
    0x00, 0x01, 0x02, 0x03, 0x04, 0x06, 0x08, 0x09, 0x10, 0x11, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19,
    0x1b, 0x1c, 0x1d, 0x20, 0x30, 0x31, 0x33, 0x34, 0x40, 0x41, 0x47, 0x51, 0x52, 0x54, 0x55, 0x56,
    0x57, 0x80, 0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xf1, 0xf2, 0xf3, 0xf5,
];

#[derive(Clone, Debug)]
enum Ins {
    Op(u8),
    Push(Vec<u8>),
    /// Any byte, including invalid opcodes.
    Raw(u8),
}

fn edge_word() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        Just(vec![0u8]),
        Just(vec![1u8]),
        (0u8..=64).prop_map(|b| vec![b]),
        (0u16..4096).prop_map(|v| v.to_be_bytes().to_vec()),
        Just(u64::MAX.to_be_bytes().to_vec()),
        Just({
            let mut w = vec![0u8; 32];
            w[0] = 0x80;
            w
        }),
        Just(vec![0xffu8; 32]),
        Just(CONTRACT.0.to_vec()),
        proptest::collection::vec(any::<u8>(), 1..=32),
    ]
}

fn ins() -> impl Strategy<Value = Ins> {
    prop_oneof![
        6 => proptest::sample::select(OPS).prop_map(Ins::Op),
        6 => edge_word().prop_map(Ins::Push),
        1 => any::<u8>().prop_map(Ins::Raw),
    ]
}

fn assemble(prog: &[Ins]) -> Vec<u8> {
    let mut code = Vec::new();
    for i in prog {
        match i {
            Ins::Op(b) | Ins::Raw(b) => code.push(*b),
            Ins::Push(v) => {
                code.push(0x60 + (v.len() as u8 - 1));
                code.extend_from_slice(v);
            }
        }
    }
    code
}

fn mainnet_ctx() -> VmExecutionContext {
    VmExecutionContext {
        block_height: 1_000,
        block_timestamp: 1_700_000_000,
        native_value: true,
        vm_hardening: true,
        blake3_opcode: true,
        jump_strict: true,
        qa_canonical: true,
        execution_safety: false,
    }
}

fn fresh_state(code: &[u8]) -> StateStore {
    let mut st = StateStore::new();
    for (id, balance) in [(CONTRACT, 1_000_000u128), (CALLER, 1_000_000u128)] {
        st.insert(Account {
            id,
            state: AccountState {
                balance,
                ..Default::default()
            },
        });
    }
    st.set_contract_code(CONTRACT, code.to_vec());
    st
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    result: String,
    gas_used: u64,
    return_data: Option<Vec<u8>>,
    logs: usize,
    root: [u8; 32],
}

/// Run on a thread with a generous stack: unoptimized (debug) builds use far more stack per nested
/// `CALL` frame than release builds. Release needs roughly 128 KiB for the full 64-deep call chain
/// (see `vm_max_call_depth_fits_small_stack_in_release`).
fn run_once(code: &[u8], calldata: &[u8]) -> Outcome {
    let (code, calldata) = (code.to_vec(), calldata.to_vec());
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run_once_inner(&code, &calldata))
        .unwrap()
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e))
}

fn run_once_inner(code: &[u8], calldata: &[u8]) -> Outcome {
    let mut st = fresh_state(code);
    let cp = st.checkpoint();
    let mut it = Interpreter::new(code.to_vec(), GAS_LIMIT);
    let r = it.run_with_qa(
        CALLER,
        CONTRACT,
        calldata,
        &mut st,
        &RuleRegistry::new(),
        mainnet_ctx(),
    );
    assert!(
        it.memory.len() <= 8 * 1024 * 1024,
        "memory {} above cap",
        it.memory.len()
    );
    assert!(
        it.stack.len() <= 1024 + 1,
        "stack {} above cap",
        it.stack.len()
    );
    if let Ok(g) = &r {
        assert!(it.gas_used <= GAS_LIMIT, "gas_used {} > limit", it.gas_used);
        assert_eq!(*g, it.gas_used);
    } else {
        // Like the block executor: a fault reverts every write of the call.
        st.revert(cp);
    }
    Outcome {
        result: format!("{r:?}"),
        gas_used: it.gas_used,
        return_data: it.return_data.clone(),
        logs: it.logs.len(),
        root: st.state_root().0,
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 768,
        max_shrink_iters: 2_000,
        .. ProptestConfig::default()
    })]

    /// Random structured programs: no panic, gas bounded, deterministic.
    #[test]
    fn vm_random_programs_are_safe_and_deterministic(
        prog in proptest::collection::vec(ins(), 0..96),
        calldata in proptest::collection::vec(any::<u8>(), 0..160),
    ) {
        let code = assemble(&prog);
        let a = run_once(&code, &calldata);
        let b = run_once(&code, &calldata);
        prop_assert_eq!(a, b);
    }

    /// Fully random bytes (covers truncated PUSH data and invalid opcodes).
    #[test]
    fn vm_random_bytes_never_panic(
        code in proptest::collection::vec(any::<u8>(), 0..256),
        calldata in proptest::collection::vec(any::<u8>(), 0..64),
    ) {
        let a = run_once(&code, &calldata);
        let b = run_once(&code, &calldata);
        prop_assert_eq!(a, b);
    }

    /// Self-recursive `CALL` with random gas pressure: depth cap and gas accounting hold.
    #[test]
    fn vm_self_recursion_is_bounded(
        prefix in proptest::collection::vec(ins(), 0..12),
        args_size in 0u8..=64,
    ) {
        // prefix; CALL(ADDRESS, args 0..args_size, ret 0..32); STOP
        let mut prog = prefix;
        prog.push(Ins::Op(0x30)); // ADDRESS (target)
        prog.push(Ins::Push(vec![0])); // args_offset
        prog.push(Ins::Push(vec![args_size])); // args_size
        prog.push(Ins::Push(vec![0])); // ret_offset
        prog.push(Ins::Push(vec![32])); // ret_size
        prog.push(Ins::Op(0xf1));
        prog.push(Ins::Op(0x00));
        let code = assemble(&prog);
        let a = run_once(&code, &[]);
        let b = run_once(&code, &[]);
        prop_assert_eq!(a, b);
    }
}

/// Self-`CALL` to the depth cap must fault cleanly with `CallDepthExceeded`, and (release builds)
/// fit comfortably in a 2 MiB worker-thread stack (tokio / rayon default).
#[test]
fn vm_max_call_depth_faults_cleanly() {
    let code = assemble(&[
        Ins::Op(0x30),
        Ins::Push(vec![0]),
        Ins::Push(vec![0]),
        Ins::Push(vec![0]),
        Ins::Push(vec![32]),
        Ins::Op(0xf1),
        Ins::Op(0x00),
    ]);
    let stack = if cfg!(debug_assertions) {
        64 << 20
    } else {
        2 << 20
    };
    let o = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || run_once_inner(&code, &[]))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(o.result, "Err(CallDepthExceeded)");
}
