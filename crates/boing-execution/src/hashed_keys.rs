//! Domain-separated, hashed per-account storage keys (security review 2026-12, GHSA-rc7f-6m44-f4j9,
//! GHSA-2774-c9f3-w5xh, GHSA-93wf-cgv7-7rw6).
//!
//! Older templates key a per-account slot as `account ^ MASK`. That map is a bijection over the
//! whole 32-byte key space, so a caller who picks the recipient of a transfer can make the credited
//! slot land on any other slot of the contract (an allowance, the admin, a pause flag, a pool
//! pointer, a minter) and add to it.
//!
//! The hashed templates key every per-account slot as `BLAKE3(pad32(tag) ‖ account …)` with one
//! tag per mapping. Fixed configuration slots stay small words (`w_u64(n)`), which no BLAKE3 output
//! can hit in practice, and two mappings never share a preimage because their tags differ. Needs
//! [`crate::bytecode::Opcode::Blake3`] (activation-gated: `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT`,
//! public testnet 260,000).

use boing_primitives::AccountId;

use crate::asm::Asm;
use crate::bytecode::Opcode;

/// ASCII tag left-aligned in a zero-padded word (the first 32 preimage bytes of a hashed key).
#[must_use]
pub const fn tag_word(tag: &[u8]) -> [u8; 32] {
    assert!(tag.len() <= 32);
    let mut w = [0u8; 32];
    let mut i = 0;
    while i < tag.len() {
        w[i] = tag[i];
        i += 1;
    }
    w
}

/// Host twin of the on-chain key: `BLAKE3(tag_word ‖ parts[0] ‖ parts[1] …)`.
#[must_use]
pub fn hashed_key(tag: &[u8; 32], parts: &[&[u8; 32]]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(tag);
    for p in parts {
        h.update(*p);
    }
    *h.finalize().as_bytes()
}

/// Host twin for a one-account mapping.
#[must_use]
pub fn hashed_account_key(tag: &[u8; 32], account: &AccountId) -> [u8; 32] {
    hashed_key(tag, &[&account.0])
}

/// Emit: pop `n_parts` words (the first part deepest), write `tag ‖ parts` at `scratch`
/// (`32 * (1 + n_parts)` bytes) and push `BLAKE3` of it.
pub(crate) fn emit_hashed_key(a: &mut Asm, tag: &[u8; 32], n_parts: u64, scratch: u64) {
    for i in (1..=n_parts).rev() {
        a.mstore(scratch + 32 * i);
    }
    a.push(tag).mstore(scratch);
    a.push_u(32 * (1 + n_parts))
        .push_u(scratch)
        .op(Opcode::Blake3);
}

/// Raw-bytecode twin of [`emit_hashed_key`] for one part (the account on top of the stack).
pub(crate) fn emit_hashed_account_key_raw(c: &mut Vec<u8>, tag: &[u8; 32], scratch: u64) {
    fn push32(c: &mut Vec<u8>, w: &[u8; 32]) {
        c.push(Opcode::Push32 as u8);
        c.extend_from_slice(w);
    }
    fn word(n: u64) -> [u8; 32] {
        let mut w = [0u8; 32];
        w[24..].copy_from_slice(&n.to_be_bytes());
        w
    }
    push32(c, &word(scratch + 32));
    c.push(Opcode::MStore as u8);
    push32(c, tag);
    push32(c, &word(scratch));
    c.push(Opcode::MStore as u8);
    push32(c, &word(64));
    push32(c, &word(scratch));
    c.push(Opcode::Blake3 as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::{Interpreter, VmExecutionContext};
    use boing_primitives::Account;
    use boing_state::StateStore;

    fn run(code: Vec<u8>) -> [u8; 32] {
        let id = AccountId([9; 32]);
        let mut st = StateStore::new();
        st.insert(Account {
            id,
            state: Default::default(),
        });
        st.set_contract_code(id, code.clone());
        let mut it = Interpreter::new(code, 1_000_000);
        let ctx = VmExecutionContext {
            block_height: 1,
            block_timestamp: 1,
            native_value: true,
            vm_hardening: true,
            blake3_opcode: true,
            jump_strict: true,
            qa_canonical: false,
            execution_safety: false,
        };
        it.run_with_qa(id, id, &[], &mut st, &boing_qa::RuleRegistry::new(), ctx)
            .unwrap();
        let out = it.return_data.unwrap();
        out[..32].try_into().unwrap()
    }

    const TAG: [u8; 32] = tag_word(b"BOING_TEST_TAG");

    #[test]
    fn asm_and_raw_emitters_match_host() {
        let acct = AccountId([0xab; 32]);
        let spender = AccountId([0xcd; 32]);

        let mut a = Asm::new();
        a.push(&acct.0);
        emit_hashed_key(&mut a, &TAG, 1, 1024);
        a.mstore(0).return_word(0);
        assert_eq!(run(a.finish()), hashed_account_key(&TAG, &acct));

        let mut a = Asm::new();
        a.push(&acct.0).push(&spender.0);
        emit_hashed_key(&mut a, &TAG, 2, 1024);
        a.mstore(0).return_word(0);
        assert_eq!(run(a.finish()), hashed_key(&TAG, &[&acct.0, &spender.0]));

        let mut c = Vec::new();
        c.push(Opcode::Push32 as u8);
        c.extend_from_slice(&acct.0);
        emit_hashed_account_key_raw(&mut c, &TAG, 1024);
        let mut a = Asm::new();
        a.mstore(0).return_word(0);
        c.extend(a.finish());
        assert_eq!(run(c), hashed_account_key(&TAG, &acct));
    }
}
