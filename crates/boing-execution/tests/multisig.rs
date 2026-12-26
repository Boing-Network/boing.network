//! Native multisig (`MultisigCreate` / `MultisigPropose` / `MultisigApprove`, payload indices
//! 46 / 47 / 48): M-of-N approval of transfers, owner changes voiding old proposals, expiry,
//! owner-only access, no-key-for-the-account, and the activation gate.

use boing_execution::{read_multisig, read_multisig_proposal, Vm, VmError, VmExecutionContext};
use boing_primitives::{
    multisig_account, multisig_action_hash, AccessList, Account, AccountId, AccountState,
    MultisigAction, Transaction, TransactionPayload, BASE_UNITS_PER_BOING as B,
    MULTISIG_MAX_PROPOSAL_LIFETIME_SECS,
};
use boing_state::StateStore;

const A: AccountId = AccountId([0xa1; 32]);
const BB: AccountId = AccountId([0xa2; 32]);
const C: AccountId = AccountId([0xa3; 32]);
const OUTSIDER: AccountId = AccountId([0xee; 32]);
const PAYEE: AccountId = AccountId([0xd0; 32]);
const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn ctx(h: u64, ts: u64) -> VmExecutionContext {
    VmExecutionContext {
        block_height: h,
        block_timestamp: ts,
        native_value: false,
        vm_hardening: false,
        blake3_opcode: false,
        jump_strict: true,
        qa_canonical: false,
        execution_safety: false,
    }
}

fn tx(sender: AccountId, nonce: u64, payload: TransactionPayload) -> Transaction {
    let mut t = Transaction {
        nonce,
        sender,
        payload,
        access_list: AccessList::default(),
    };
    t.access_list = t.suggested_parallel_access_list();
    t
}

fn funded(ids: &[(AccountId, u128)]) -> StateStore {
    let mut st = StateStore::new();
    for (id, bal) in ids {
        st.insert(Account {
            id: *id,
            state: AccountState {
                balance: *bal,
                ..Default::default()
            },
        });
    }
    st
}

fn bal(st: &StateStore, id: &AccountId) -> u128 {
    st.get(id).map(|a| a.balance).unwrap_or(0)
}

fn nonce(st: &StateStore, id: &AccountId) -> u64 {
    st.get(id).map(|a| a.nonce).unwrap_or(0)
}

fn vm_on() -> Vm {
    let mut vm = Vm::new();
    vm.set_multisig_from(Some(0));
    vm
}

/// Placeholder `action_hash` that [`run`] replaces with the hash of the stored proposal's action,
/// the way a wallet computes it from the proposal it shows.
const AUTO_HASH: [u8; 32] = [0xff; 32];

/// Approve `proposal_id`, committing to the stored action (see [`AUTO_HASH`]).
fn approve(ms: AccountId, proposal_id: u64) -> TransactionPayload {
    TransactionPayload::MultisigApprove {
        multisig: ms,
        proposal_id,
        action_hash: AUTO_HASH,
    }
}

fn run(vm: &Vm, st: &mut StateStore, t: &Transaction, ts: u64) -> Result<Vec<u8>, VmError> {
    let mut t = t.clone();
    if let TransactionPayload::MultisigApprove {
        multisig,
        proposal_id,
        action_hash,
    } = &mut t.payload
    {
        if *action_hash == AUTO_HASH {
            if let Some(p) = read_multisig_proposal(st, multisig, *proposal_id) {
                *action_hash = multisig_action_hash(&p.action);
            }
        }
    }
    vm.execute_with_context(&t, st, ctx(10, ts))
        .map(|r| r.return_data)
}

/// A 2-of-3 multisig owned by A, BB, C and funded with 1,000 BOING.
fn setup() -> (Vm, StateStore, AccountId) {
    let vm = vm_on();
    let mut st = funded(&[(A, 10 * B), (BB, 10 * B), (C, 10 * B), (OUTSIDER, 10 * B)]);
    let create = tx(
        A,
        0,
        TransactionPayload::MultisigCreate {
            owners: vec![A, BB, C],
            threshold: 2,
        },
    );
    let ms_bytes = run(&vm, &mut st, &create, NOW).expect("create");
    let ms = multisig_account(&A, 0);
    assert_eq!(ms_bytes, ms.0.to_vec());
    // Fund it with an ordinary transfer, like anyone would.
    boing_tokenomics::credit_account(&mut st, ms, 1_000 * B);
    (vm, st, ms)
}

fn propose_transfer(ms: AccountId, amount: u128, expires_at: u64) -> TransactionPayload {
    TransactionPayload::MultisigPropose {
        multisig: ms,
        action: MultisigAction::Transfer { to: PAYEE, amount },
        expires_at,
    }
}

#[test]
fn native_multisig_creation_respects_contract_identity() {
    let vm = vm_on();
    let mut st = funded(&[(A, 10 * B)]);
    let ms = multisig_account(&A, 0);
    st.set_contract_code(ms, vec![0]);
    let create = tx(
        A,
        0,
        TransactionPayload::MultisigCreate {
            owners: vec![A, BB, C],
            threshold: 2,
        },
    );
    assert!(matches!(
        run(&vm, &mut st, &create, NOW),
        Err(VmError::Multisig(_))
    ));
    assert_eq!(nonce(&st, &A), 0);
    assert!(read_multisig(&st, &ms).is_none());
}

#[test]
fn native_multisig_rejects_code_bearing_accounts() {
    let (vm, mut st, ms) = setup();
    assert!(read_multisig(&st, &ms).is_some());
    st.set_contract_code(ms, vec![0]);
    let before = bal(&st, &ms);
    assert!(read_multisig(&st, &ms).is_none());
    assert!(matches!(
        run(
            &vm,
            &mut st,
            &tx(A, 1, propose_transfer(ms, B, NOW + DAY)),
            NOW
        ),
        Err(VmError::Multisig(_))
    ));
    assert!(matches!(
        run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW),
        Err(VmError::Multisig(_))
    ));
    assert_eq!(bal(&st, &ms), before);
}

#[test]
fn create_records_owners_and_threshold() {
    let (_vm, st, ms) = setup();
    let m = read_multisig(&st, &ms).expect("multisig stored");
    assert_eq!(m.owners, vec![A, BB, C]);
    assert_eq!(m.config.threshold, 2);
    assert_eq!(m.config.epoch, 1);
    assert_eq!(nonce(&st, &A), 1);
    assert_eq!(bal(&st, &ms), 1_000 * B);
}

#[test]
fn transfer_needs_two_of_three() {
    let (vm, mut st, ms) = setup();
    let id = run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, 300 * B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    assert_eq!(id, 1u64.to_le_bytes().to_vec());
    // One approval (the proposer's) is not enough.
    assert_eq!(bal(&st, &PAYEE), 0);
    assert_eq!(bal(&st, &ms), 1_000 * B);

    let ran = run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW + 60).unwrap();
    assert_eq!(ran, vec![1]);
    assert_eq!(bal(&st, &PAYEE), 300 * B);
    assert_eq!(bal(&st, &ms), 700 * B);
    assert!(read_multisig_proposal(&st, &ms, 1).unwrap().meta.executed);

    // A third approval cannot run it twice.
    let err = run(&vm, &mut st, &tx(C, 0, approve(ms, 1)), NOW + 120).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("already executed")),
        "{err}"
    );
    assert_eq!(bal(&st, &PAYEE), 300 * B);
}

#[test]
fn outsiders_cannot_propose_or_approve_and_owners_cannot_double_approve() {
    let (vm, mut st, ms) = setup();
    let err = run(
        &vm,
        &mut st,
        &tx(OUTSIDER, 0, propose_transfer(ms, B, NOW + DAY)),
        NOW,
    )
    .unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("only an owner")),
        "{err}"
    );

    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    let err = run(&vm, &mut st, &tx(OUTSIDER, 0, approve(ms, 1)), NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("only an owner")),
        "{err}"
    );
    let err = run(&vm, &mut st, &tx(A, 2, approve(ms, 1)), NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("already approved")),
        "{err}"
    );
    assert_eq!(bal(&st, &PAYEE), 0);
}

#[test]
fn nobody_can_sign_for_the_multisig_account() {
    // The account id is a hash, so the only way to spend it directly would be a tx whose sender is
    // the multisig. Its nonce check passes, but the signature check (outside the VM) can never
    // succeed; here we check the VM rules alone do not offer another path: an owner's ordinary
    // transfer moves only the owner's own balance.
    let (vm, mut st, ms) = setup();
    run(
        &vm,
        &mut st,
        &tx(
            A,
            1,
            TransactionPayload::Transfer {
                to: PAYEE,
                amount: B,
            },
        ),
        NOW,
    )
    .unwrap();
    assert_eq!(bal(&st, &ms), 1_000 * B);
    assert_eq!(bal(&st, &PAYEE), B);
}

#[test]
fn expired_proposals_cannot_be_approved_and_lifetime_is_capped() {
    let (vm, mut st, ms) = setup();
    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    let err = run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW + DAY).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("expired")),
        "{err}"
    );

    for bad in [NOW, NOW + MULTISIG_MAX_PROPOSAL_LIFETIME_SECS + 1] {
        let err = run(&vm, &mut st, &tx(A, 2, propose_transfer(ms, B, bad)), NOW).unwrap_err();
        assert!(
            matches!(err, VmError::Multisig(ref m) if m.contains("expires_at")),
            "{err}"
        );
    }
}

#[test]
fn insufficient_multisig_balance_fails_without_recording_the_approval() {
    let (vm, mut st, ms) = setup();
    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, 5_000 * B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    let err = run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("below the transfer amount")),
        "{err}"
    );
    let p = read_multisig_proposal(&st, &ms, 1).unwrap();
    assert_eq!(p.meta.approval_count(), 1);
    assert!(!p.meta.executed);
    assert_eq!(nonce(&st, &BB), 0);

    // Top it up and the same approval now runs.
    boing_tokenomics::credit_account(&mut st, ms, 5_000 * B);
    run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW).unwrap();
    assert_eq!(bal(&st, &PAYEE), 5_000 * B);
}

#[test]
fn changing_owners_voids_open_proposals() {
    let (vm, mut st, ms) = setup();
    // Proposal 1: pay out. Proposal 2: replace the owners with BB + C, 2-of-2.
    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    run(
        &vm,
        &mut st,
        &tx(
            BB,
            0,
            TransactionPayload::MultisigPropose {
                multisig: ms,
                action: MultisigAction::SetOwners {
                    owners: vec![BB, C],
                    threshold: 2,
                },
                expires_at: NOW + DAY,
            },
        ),
        NOW,
    )
    .unwrap();
    run(&vm, &mut st, &tx(C, 0, approve(ms, 2)), NOW).unwrap();
    let m = read_multisig(&st, &ms).unwrap();
    assert_eq!(m.owners, vec![BB, C]);
    assert_eq!(m.config.threshold, 2);
    assert_eq!(m.config.epoch, 2);

    // Proposal 1 was made under the old owners: void.
    let err = run(&vm, &mut st, &tx(C, 1, approve(ms, 1)), NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("owners that have since changed")),
        "{err}"
    );
    // A is no longer an owner.
    let err = run(
        &vm,
        &mut st,
        &tx(A, 2, propose_transfer(ms, B, NOW + DAY)),
        NOW,
    )
    .unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("only an owner")),
        "{err}"
    );
}

#[test]
fn one_of_n_runs_on_proposal() {
    let vm = vm_on();
    let mut st = funded(&[(A, 10 * B)]);
    run(
        &vm,
        &mut st,
        &tx(
            A,
            0,
            TransactionPayload::MultisigCreate {
                owners: vec![A, BB],
                threshold: 1,
            },
        ),
        NOW,
    )
    .unwrap();
    let ms = multisig_account(&A, 0);
    boing_tokenomics::credit_account(&mut st, ms, 10 * B);
    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, 4 * B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    assert_eq!(bal(&st, &PAYEE), 4 * B);
}

#[test]
fn bad_owner_sets_are_rejected() {
    let vm = vm_on();
    let mut st = funded(&[(A, 10 * B)]);
    for (owners, threshold) in [
        (vec![A, BB], 0u8),
        (vec![A, BB], 3),
        (vec![A, A], 1),
        (vec![], 1),
        (vec![A, boing_tokenomics::PROTOCOL_TREASURY], 1),
    ] {
        let err = run(
            &vm,
            &mut st,
            &tx(
                A,
                0,
                TransactionPayload::MultisigCreate { owners, threshold },
            ),
            NOW,
        )
        .unwrap_err();
        assert!(matches!(err, VmError::Multisig(_)), "{err}");
    }
    assert_eq!(nonce(&st, &A), 0);
}

#[test]
fn off_unless_activated() {
    let mut vm = Vm::new();
    let mut st = funded(&[(A, 10 * B)]);
    let create = tx(
        A,
        0,
        TransactionPayload::MultisigCreate {
            owners: vec![A, BB],
            threshold: 2,
        },
    );
    let err = run(&vm, &mut st, &create, NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("never")),
        "{err}"
    );
    vm.set_multisig_from(Some(11));
    let err = run(&vm, &mut st, &create, NOW).unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("11")),
        "{err}"
    );
    vm.set_multisig_from(Some(10));
    run(&vm, &mut st, &create, NOW).unwrap();
}

#[test]
fn approval_must_commit_to_the_proposed_action() {
    let (vm, mut st, ms) = setup();
    run(
        &vm,
        &mut st,
        &tx(A, 1, propose_transfer(ms, 300 * B, NOW + DAY)),
        NOW,
    )
    .unwrap();
    // BB was shown "send 1 BOING to PAYEE" by a lying RPC, so its wallet hashed that action.
    let shown = MultisigAction::Transfer {
        to: PAYEE,
        amount: B,
    };
    let err = run(
        &vm,
        &mut st,
        &tx(
            BB,
            0,
            TransactionPayload::MultisigApprove {
                multisig: ms,
                proposal_id: 1,
                action_hash: multisig_action_hash(&shown),
            },
        ),
        NOW + 60,
    )
    .unwrap_err();
    assert!(
        matches!(err, VmError::Multisig(ref m) if m.contains("action hash")),
        "{err}"
    );
    assert_eq!(bal(&st, &PAYEE), 0);
    assert_eq!(nonce(&st, &BB), 0);
    // Committing to the real action works.
    assert_eq!(
        run(&vm, &mut st, &tx(BB, 0, approve(ms, 1)), NOW + 60).unwrap(),
        vec![1]
    );
    assert_eq!(bal(&st, &PAYEE), 300 * B);
}
