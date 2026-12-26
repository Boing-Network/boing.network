//! Consensus-ordered ReportLiveness burns stake only during VM execution (H2).

use boing_execution::{Vm, VmExecutionContext};
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, LivenessEvidence, LivenessMissAttestation,
    Transaction, TransactionPayload,
};
use ed25519_dalek::SigningKey;
use rand::rngs::OsRng;

fn ctx(h: u64) -> VmExecutionContext {
    VmExecutionContext {
        block_height: h,
        block_timestamp: 0,
        native_value: false,
        vm_hardening: false,
        blake3_opcode: false,
        jump_strict: true,
        qa_canonical: false,
        execution_safety: false,
    }
}

#[test]
fn report_liveness_burns_ten_percent_when_activated() {
    let reporter_key = SigningKey::generate(&mut OsRng);
    let reporter = AccountId(reporter_key.verifying_key().to_bytes());
    let offender = AccountId([0x22u8; 32]);
    let att_keys: Vec<SigningKey> = (0..3).map(|_| SigningKey::generate(&mut OsRng)).collect();
    let attesters: Vec<AccountId> = att_keys
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .collect();

    let mut state = boing_state::StateStore::new();
    state.insert(Account {
        id: reporter,
        state: AccountState {
            balance: 1_000_000,
            ..Default::default()
        },
    });
    state.insert(Account {
        id: offender,
        state: AccountState {
            stake: 10_000,
            ..Default::default()
        },
    });
    // Validator set pinned for the block (as the producer / importer do).
    let mut set = attesters.clone();
    set.push(offender);
    state.set_slash_appeal_resolvers(Some(set));

    // n = 4 → BFT quorum 3.
    let evidence = LivenessEvidence::try_from_attestations(
        att_keys
            .iter()
            .map(|k| LivenessMissAttestation::sign(42, offender, 4, k))
            .collect(),
    )
    .unwrap();

    let slash_id = state.slash_appeals().peek_next_slash_id();
    let escrow = boing_tokenomics::slash_escrow_account(slash_id);
    let mk_tx = |evidence: LivenessEvidence| Transaction {
        nonce: 0,
        sender: reporter,
        payload: TransactionPayload::ReportLiveness { evidence },
        access_list: AccessList::new(
            vec![reporter, offender, escrow],
            vec![reporter, offender, escrow],
        ),
    };
    let tx = mk_tx(evidence);

    let mut vm = Vm::new();
    // Inactive by default.
    assert!(vm
        .execute_with_context(&tx, &mut state.snapshot(), ctx(100))
        .is_err());

    vm.set_liveness_slash_from(Some(1));
    vm.execute_with_context(&tx, &mut state, ctx(100))
        .expect("ReportLiveness executes when activated");

    assert_eq!(state.get(&offender).unwrap().stake, 9_000); // 10% of 10_000
    assert_eq!(
        state
            .get(&boing_tokenomics::slash_escrow_account(slash_id))
            .unwrap()
            .balance,
        1_000
    );
    let row = state
        .slash_appeals()
        .find_liveness_at_height(&offender, 42)
        .expect("liveness slash row");
    assert!(matches!(
        row.reason,
        boing_state::ConsensusSlashReason::Liveness
    ));
    assert_eq!(row.amount, 1_000);
}

/// Security review 2026-11 (M1): a reporter picked `validator_count` and attesters freely, so one
/// throwaway key claiming `validator_count = 2` slashed any validator.
#[test]
fn report_liveness_needs_a_quorum_of_real_validators() {
    let reporter_key = SigningKey::generate(&mut OsRng);
    let reporter = AccountId(reporter_key.verifying_key().to_bytes());
    let offender = AccountId([0x44u8; 32]);
    let real: Vec<SigningKey> = (0..3).map(|_| SigningKey::generate(&mut OsRng)).collect();
    let outsiders: Vec<SigningKey> = (0..3).map(|_| SigningKey::generate(&mut OsRng)).collect();
    let mut set: Vec<AccountId> = real
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .collect();
    set.push(offender);

    let mut state = boing_state::StateStore::new();
    state.insert(Account {
        id: reporter,
        state: AccountState {
            balance: 1_000_000,
            ..Default::default()
        },
    });
    state.insert(Account {
        id: offender,
        state: AccountState {
            stake: 10_000,
            ..Default::default()
        },
    });
    state.set_slash_appeal_resolvers(Some(set));

    // One attestation is no longer a quorum for n = 2.
    assert!(
        LivenessEvidence::try_from_attestations(vec![LivenessMissAttestation::sign(
            5,
            offender,
            2,
            &outsiders[0]
        )])
        .is_err()
    );

    let tx = |evidence: LivenessEvidence| Transaction {
        nonce: 0,
        sender: reporter,
        payload: TransactionPayload::ReportLiveness { evidence },
        access_list: AccessList::new(vec![reporter, offender], vec![reporter, offender]),
    };
    let mut vm = Vm::new();
    vm.set_liveness_slash_from(Some(0));

    // Outsiders claiming a 2-validator set: validator_count does not match the real set.
    let small = LivenessEvidence::try_from_attestations(
        outsiders[..2]
            .iter()
            .map(|k| LivenessMissAttestation::sign(5, offender, 2, k))
            .collect(),
    )
    .unwrap();
    assert!(vm
        .execute_with_context(&tx(small), &mut state.snapshot(), ctx(10))
        .is_err());
    // Outsiders with the right count: attesters are not validators.
    let fake = LivenessEvidence::try_from_attestations(
        outsiders
            .iter()
            .map(|k| LivenessMissAttestation::sign(5, offender, 4, k))
            .collect(),
    )
    .unwrap();
    assert!(vm
        .execute_with_context(&tx(fake), &mut state.snapshot(), ctx(10))
        .is_err());
    // Real validators, but for a future height.
    let future = LivenessEvidence::try_from_attestations(
        real.iter()
            .map(|k| LivenessMissAttestation::sign(10, offender, 4, k))
            .collect(),
    )
    .unwrap();
    assert!(vm
        .execute_with_context(&tx(future), &mut state.snapshot(), ctx(10))
        .is_err());
    assert_eq!(state.get(&offender).unwrap().stake, 10_000);
}

#[test]
fn report_liveness_identical_roots_on_two_clones() {
    let reporter_key = SigningKey::generate(&mut OsRng);
    let reporter = AccountId(reporter_key.verifying_key().to_bytes());
    let offender = AccountId([0x33u8; 32]);
    let a_key = SigningKey::generate(&mut OsRng);
    let b_key = SigningKey::generate(&mut OsRng);
    let c_key = SigningKey::generate(&mut OsRng);

    let mut state_a = boing_state::StateStore::new();
    state_a.insert(Account {
        id: reporter,
        state: AccountState {
            balance: 1_000_000,
            ..Default::default()
        },
    });
    state_a.insert(Account {
        id: offender,
        state: AccountState {
            stake: 10_000,
            pending_unbond: 2_000,
            ..Default::default()
        },
    });
    let set: Vec<AccountId> = [&a_key, &b_key, &c_key]
        .iter()
        .map(|k| AccountId(k.verifying_key().to_bytes()))
        .chain(std::iter::once(offender))
        .collect();
    state_a.set_slash_appeal_resolvers(Some(set));
    let mut state_b = state_a.snapshot();

    let evidence = LivenessEvidence::try_from_attestations(vec![
        LivenessMissAttestation::sign(7, offender, 4, &a_key),
        LivenessMissAttestation::sign(7, offender, 4, &b_key),
        LivenessMissAttestation::sign(7, offender, 4, &c_key),
    ])
    .unwrap();

    let mk_tx = |nonce: u64, evidence: LivenessEvidence| {
        let slash_id = 1u64; // peek would match on fresh registries
        let escrow = boing_tokenomics::slash_escrow_account(slash_id);
        Transaction {
            nonce,
            sender: reporter,
            payload: TransactionPayload::ReportLiveness { evidence },
            access_list: AccessList::new(
                vec![reporter, offender, escrow],
                vec![reporter, offender, escrow],
            ),
        }
    };

    let mut vm = Vm::new();
    vm.set_liveness_slash_from(Some(0));
    vm.execute_with_context(&mk_tx(0, evidence.clone()), &mut state_a, ctx(10))
        .unwrap();
    vm.execute_with_context(&mk_tx(0, evidence), &mut state_b, ctx(10))
        .unwrap();

    assert_eq!(
        state_a.state_root_at_height(10),
        state_b.state_root_at_height(10),
        "identical ReportLiveness txs must yield identical roots"
    );
    // 10% of (stake 10k + pending 2k) = 1200 from stake first
    assert_eq!(state_a.get(&offender).unwrap().stake, 8_800);
    assert_eq!(state_a.get(&offender).unwrap().pending_unbond, 2_000);
}

#[test]
fn liveness_slash_activation_default_never() {
    let vm = Vm::new();
    assert_eq!(vm.liveness_slash_from(), None);
    assert!(!vm.liveness_slash_active(u64::MAX));
}
