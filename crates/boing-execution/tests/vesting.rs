//! Native vesting (`VestingCreate` / `VestingClaim`, payload indices 44 / 45): locking, monthly
//! release by block timestamp, beneficiary-only claims, no early release, activation gate, and the
//! block executor's fee / revert behaviour.

use boing_execution::{
    read_vesting_schedule, vesting_schedule_count, BlockExecutor, ExecutionHistory, Vm, VmError,
    VmExecutionContext,
};
use boing_primitives::{
    vesting_escrow_account, AccessList, Account, AccountId, AccountState, Transaction,
    TransactionPayload, BASE_UNITS_PER_BOING as B, VESTING_MAX_START_DELAY_SECS,
    VESTING_MONTH_SECS as MONTH,
};
use boing_state::StateStore;

const PROPOSER: AccountId = AccountId([0x99; 32]);
const BOUNTY: AccountId = AccountId([0xb0; 32]);
const HUNTER: AccountId = AccountId([0xb1; 32]);
const OTHER: AccountId = AccountId([0xb2; 32]);
/// Award date used by the tests (unix seconds).
const AWARD: u64 = 1_800_000_000;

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
    st.get(id).map(|s| s.balance).unwrap_or(0)
}

fn create(amount: u128, first: u64, count: u32) -> TransactionPayload {
    TransactionPayload::VestingCreate {
        beneficiary: HUNTER,
        amount,
        first_unlock_time: first,
        period_secs: MONTH,
        period_count: count,
    }
}

fn claim(id: u64) -> TransactionPayload {
    TransactionPayload::VestingClaim { schedule_id: id }
}

/// A 36-month Critical award, first payment on the award date.
#[test]
fn bounty_award_pays_monthly_and_never_early() {
    let vm = Vm::new();
    let total = 360_000 * B;
    let mut st = funded(&[(BOUNTY, 1_000_000 * B), (HUNTER, B)]);

    let out = vm
        .execute_with_context(
            &tx(BOUNTY, 0, create(total, AWARD, 36)),
            &mut st,
            ctx(1, AWARD - 10),
        )
        .expect("create");
    assert_eq!(out.return_data, 1u64.to_le_bytes());
    assert_eq!(bal(&st, &BOUNTY), 640_000 * B);
    assert_eq!(bal(&st, &vesting_escrow_account()), total);
    assert_eq!(vesting_schedule_count(&st), 1);
    let s = read_vesting_schedule(&st, 1).unwrap();
    assert_eq!(
        (s.beneficiary, s.creator, s.amount, s.claimed),
        (HUNTER, BOUNTY, total, 0)
    );

    // Before the award date nothing is claimable.
    let err = vm
        .execute_with_context(&tx(HUNTER, 0, claim(1)), &mut st, ctx(2, AWARD - 1))
        .unwrap_err();
    assert!(
        matches!(err, VmError::Vesting(ref m) if m.contains("nothing to claim yet")),
        "{err}"
    );

    // On the award date: first payment.
    let out = vm
        .execute_with_context(&tx(HUNTER, 0, claim(1)), &mut st, ctx(3, AWARD))
        .expect("first claim");
    assert_eq!(out.return_data, (10_000 * B).to_le_bytes());
    assert_eq!(bal(&st, &HUNTER), B + 10_000 * B);

    // A second claim in the same month gets nothing.
    assert!(vm
        .execute_with_context(&tx(HUNTER, 1, claim(1)), &mut st, ctx(4, AWARD + MONTH - 1))
        .is_err());

    // Skipping months: claim catches up on every unlocked step at once.
    let out = vm
        .execute_with_context(&tx(HUNTER, 1, claim(1)), &mut st, ctx(5, AWARD + 5 * MONTH))
        .expect("catch-up claim");
    assert_eq!(out.return_data, (50_000 * B).to_le_bytes());

    // After the last step everything is out and the escrow is empty.
    vm.execute_with_context(
        &tx(HUNTER, 2, claim(1)),
        &mut st,
        ctx(6, AWARD + 40 * MONTH),
    )
    .expect("final claim");
    assert_eq!(bal(&st, &HUNTER), B + total);
    assert_eq!(bal(&st, &vesting_escrow_account()), 0);
    assert_eq!(read_vesting_schedule(&st, 1).unwrap().claimed, total);
    let err = vm
        .execute_with_context(
            &tx(HUNTER, 3, claim(1)),
            &mut st,
            ctx(7, AWARD + 41 * MONTH),
        )
        .unwrap_err();
    assert!(
        matches!(err, VmError::Vesting(ref m) if m.contains("fully claimed")),
        "{err}"
    );
}

#[test]
fn only_the_beneficiary_can_claim_and_creator_cannot_take_it_back() {
    let vm = Vm::new();
    let mut st = funded(&[(BOUNTY, 100 * B), (HUNTER, B), (OTHER, B)]);
    vm.execute_with_context(
        &tx(BOUNTY, 0, create(36 * B, AWARD, 36)),
        &mut st,
        ctx(1, AWARD),
    )
    .unwrap();
    for who in [OTHER, BOUNTY] {
        let nonce = st.get(&who).unwrap().nonce;
        let err = vm
            .execute_with_context(
                &tx(who, nonce, claim(1)),
                &mut st,
                ctx(2, AWARD + 99 * MONTH),
            )
            .unwrap_err();
        assert!(
            matches!(err, VmError::Vesting(ref m) if m.contains("beneficiary")),
            "{err}"
        );
    }
    assert_eq!(bal(&st, &vesting_escrow_account()), 36 * B);
    let err = vm
        .execute_with_context(&tx(HUNTER, 0, claim(2)), &mut st, ctx(3, AWARD))
        .unwrap_err();
    assert!(
        matches!(err, VmError::Vesting(ref m) if m.contains("no vesting schedule 2")),
        "{err}"
    );
}

#[test]
fn schedules_are_independent_and_share_one_escrow() {
    let vm = Vm::new();
    let mut st = funded(&[(BOUNTY, 1_000 * B), (HUNTER, B)]);
    vm.execute_with_context(
        &tx(BOUNTY, 0, create(36 * B, AWARD, 36)),
        &mut st,
        ctx(1, AWARD),
    )
    .unwrap();
    // Second schedule unlocks later; claiming it must not touch the first one's balance.
    vm.execute_with_context(
        &tx(BOUNTY, 1, create(600 * B, AWARD + 12 * MONTH, 1)),
        &mut st,
        ctx(2, AWARD),
    )
    .unwrap();
    assert_eq!(vesting_schedule_count(&st), 2);
    assert!(vm
        .execute_with_context(
            &tx(HUNTER, 0, claim(2)),
            &mut st,
            ctx(3, AWARD + 12 * MONTH - 1)
        )
        .is_err());
    vm.execute_with_context(
        &tx(HUNTER, 0, claim(1)),
        &mut st,
        ctx(4, AWARD + 12 * MONTH),
    )
    .unwrap();
    assert_eq!(bal(&st, &HUNTER), B + 13 * B);
    vm.execute_with_context(
        &tx(HUNTER, 1, claim(2)),
        &mut st,
        ctx(5, AWARD + 12 * MONTH),
    )
    .unwrap();
    assert_eq!(bal(&st, &HUNTER), B + 13 * B + 600 * B);
    assert_eq!(bal(&st, &vesting_escrow_account()), 23 * B);
}

#[test]
fn create_rejects_bad_terms_and_overdraft() {
    let vm = Vm::new();
    let mut st = funded(&[(BOUNTY, 100 * B)]);
    let bad = [
        create(0, AWARD, 36),
        create(35, AWARD, 36),
        create(36 * B, AWARD, 0),
        create(36 * B, AWARD + VESTING_MAX_START_DELAY_SECS + 1, 36),
        TransactionPayload::VestingCreate {
            beneficiary: AccountId([0u8; 32]),
            amount: B,
            first_unlock_time: AWARD,
            period_secs: MONTH,
            period_count: 1,
        },
        TransactionPayload::VestingCreate {
            beneficiary: boing_tokenomics::PROTOCOL_TREASURY,
            amount: B,
            first_unlock_time: AWARD,
            period_secs: MONTH,
            period_count: 1,
        },
        TransactionPayload::VestingCreate {
            beneficiary: HUNTER,
            amount: 36 * B,
            first_unlock_time: AWARD,
            period_secs: 0,
            period_count: 36,
        },
    ];
    for p in bad {
        let err = vm
            .execute_with_context(&tx(BOUNTY, 0, p.clone()), &mut st, ctx(1, AWARD))
            .unwrap_err();
        assert!(matches!(err, VmError::Vesting(_)), "{p:?}: {err}");
    }
    let err = vm
        .execute_with_context(
            &tx(BOUNTY, 0, create(101 * B, AWARD, 36)),
            &mut st,
            ctx(1, AWARD),
        )
        .unwrap_err();
    assert!(matches!(err, VmError::InsufficientBalance), "{err}");
    assert_eq!(bal(&st, &BOUNTY), 100 * B);
    assert_eq!(vesting_schedule_count(&st), 0);
}

#[test]
fn activation_gate() {
    let mut vm = Vm::new();
    vm.set_vesting_from(None);
    let mut st = funded(&[(BOUNTY, 100 * B)]);
    let err = vm
        .execute_with_context(
            &tx(BOUNTY, 0, create(36 * B, AWARD, 36)),
            &mut st,
            ctx(10, AWARD),
        )
        .unwrap_err();
    assert!(
        matches!(err, VmError::Vesting(ref m) if m.contains("never")),
        "{err}"
    );
    vm.set_vesting_from(Some(11));
    assert!(vm
        .execute_with_context(
            &tx(BOUNTY, 0, create(36 * B, AWARD, 36)),
            &mut st,
            ctx(10, AWARD)
        )
        .is_err());
    vm.execute_with_context(
        &tx(BOUNTY, 0, create(36 * B, AWARD, 36)),
        &mut st,
        ctx(11, AWARD),
    )
    .expect("active at 11");
}

/// Through the block executor: fees charged, failed claims revert, the history gate applies.
#[test]
fn executor_charges_fees_and_reverts_failed_claims() {
    let mut e = BlockExecutor::new();
    e.set_execution_history(Some(ExecutionHistory {
        vesting_from: Some(0),
        ..Default::default()
    }));
    let mut st = funded(&[(BOUNTY, 1_000 * B), (HUNTER, B)]);
    let (_, r) = e
        .execute_block(
            1,
            AWARD,
            &[tx(BOUNTY, 0, create(360 * B, AWARD + MONTH, 36))],
            &mut st,
            PROPOSER,
        )
        .unwrap();
    assert!(r[0].success, "{:?}", r[0].error);
    let paid = 1_000 * B - 360 * B - bal(&st, &BOUNTY);
    assert!(paid > 0, "a create pays a fee");
    assert_eq!(bal(&st, &vesting_escrow_account()), 360 * B);

    // Too early: the claim fails, its nonce is consumed, escrow untouched.
    let (_, r) = e
        .execute_block(2, AWARD + 10, &[tx(HUNTER, 0, claim(1))], &mut st, PROPOSER)
        .unwrap();
    assert!(!r[0].success);
    assert_eq!(st.get(&HUNTER).unwrap().nonce, 1);
    assert_eq!(bal(&st, &vesting_escrow_account()), 360 * B);
    assert_eq!(read_vesting_schedule(&st, 1).unwrap().claimed, 0);

    let before = bal(&st, &HUNTER);
    let (_, r) = e
        .execute_block(
            3,
            AWARD + MONTH,
            &[tx(HUNTER, 1, claim(1))],
            &mut st,
            PROPOSER,
        )
        .unwrap();
    assert!(r[0].success, "{:?}", r[0].error);
    let got = bal(&st, &HUNTER) - before;
    assert!(
        got > 9 * B && got <= 10 * B,
        "10 BOING minus the fee, got {got}"
    );
    assert_eq!(bal(&st, &vesting_escrow_account()), 350 * B);

    // History without vesting: the same tx fails.
    let mut off = BlockExecutor::new();
    off.set_execution_history(Some(ExecutionHistory::default()));
    let mut st2 = funded(&[(BOUNTY, 1_000 * B)]);
    let (_, r) = off
        .execute_block(
            1,
            AWARD,
            &[tx(BOUNTY, 0, create(36 * B, AWARD, 36))],
            &mut st2,
            PROPOSER,
        )
        .unwrap();
    assert!(!r[0].success);
    assert_eq!(bal(&st2, &vesting_escrow_account()), 0);
}
