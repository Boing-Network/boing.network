#![no_main]
//! Coverage-guided VM execution fuzzing under mainnet rules (hardening, strict jumps, native value,
//! Blake3, canonical QA). Input: `[calldata_len: u8][calldata][bytecode]`.
//!
//! Properties: no panic / abort (a panic in block execution halts the chain), `gas_used <= limit`
//! on success, and determinism (two runs from identical state produce the same result and root).

use boing_execution::{Interpreter, VmExecutionContext};
use boing_primitives::{Account, AccountId, AccountState};
use boing_qa::RuleRegistry;
use boing_state::StateStore;
use libfuzzer_sys::fuzz_target;

const CONTRACT: AccountId = AccountId([0x11; 32]);
const CALLER: AccountId = AccountId([0x22; 32]);
const GAS: u64 = 1_000_000;

fn run(code: &[u8], calldata: &[u8]) -> (String, u64, Option<Vec<u8>>, [u8; 32]) {
    let mut st = StateStore::new();
    for id in [CONTRACT, CALLER] {
        st.insert(Account {
            id,
            state: AccountState {
                balance: 1_000_000,
                ..Default::default()
            },
        });
    }
    st.set_contract_code(CONTRACT, code.to_vec());
    let cp = st.checkpoint();
    let ctx = VmExecutionContext {
        block_height: 1_000,
        block_timestamp: 1_700_000_000,
        native_value: true,
        vm_hardening: true,
        blake3_opcode: true,
        jump_strict: true,
        qa_canonical: true,
        execution_safety: true,
    };
    let mut it = Interpreter::new(code.to_vec(), GAS);
    let r = it.run_with_qa(CALLER, CONTRACT, calldata, &mut st, &RuleRegistry::new(), ctx);
    if r.is_ok() {
        assert!(it.gas_used <= GAS);
    } else {
        st.revert(cp);
    }
    (format!("{r:?}"), it.gas_used, it.return_data, st.state_root().0)
}

fuzz_target!(|data: &[u8]| {
    let Some((&n, rest)) = data.split_first() else {
        return;
    };
    let n = (n as usize).min(rest.len());
    let (calldata, code) = rest.split_at(n);
    if code.len() > 4096 {
        return;
    }
    let a = run(code, calldata);
    let b = run(code, calldata);
    assert_eq!(a, b, "non-deterministic execution");
});
