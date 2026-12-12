//! `ReportLivenessV2` in execution: leader re-derivation, quorum checks, epoch and reuse rules,
//! and the 1% burn (decided 2026-12-12).

use boing_execution::{LivenessV2Schedule, Vm, VmExecutionContext};
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, LivenessEvidenceV2, LivenessLeaderRule,
    TimeoutCert, TimeoutV2, Transaction, TransactionPayload,
};
use boing_state::StateStore;
use ed25519_dalek::SigningKey;

const CHAIN: u64 = 6913;
const STAKE: u128 = 1_000_000;

fn keys() -> Vec<SigningKey> {
    (1..=4u8)
        .map(|i| SigningKey::from_bytes(&[i; 32]))
        .collect()
}
fn id(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

/// Validators sorted by id (the order consensus uses), with their keys.
fn set() -> (Vec<AccountId>, Vec<SigningKey>) {
    let mut ks = keys();
    ks.sort_by_key(|k| id(k).0);
    (ks.iter().map(id).collect(), ks)
}

fn tc(ks: &[SigningKey], signers: usize, h: u64, v: u64) -> TimeoutCert {
    TimeoutCert {
        chain_id: CHAIN,
        height: h,
        view: v,
        timeouts: ks[..signers]
            .iter()
            .map(|k| TimeoutV2::sign(CHAIN, h, v, None, k))
            .collect(),
    }
}

/// Five certificates for views the offender (index 1) led at heights 4..=12; the first one is
/// signed by `first_signers` validators.
fn five(ks: &[SigningKey], first_signers: usize) -> Vec<TimeoutCert> {
    vec![
        tc(ks, first_signers, 4, 1),
        tc(ks, 3, 5, 0),
        tc(ks, 3, 8, 1),
        tc(ks, 3, 9, 0),
        tc(ks, 3, 12, 1),
    ]
}

fn vm(epoch_len: u64) -> Vm {
    let mut vm = Vm::new();
    vm.set_liveness_slash_from(Some(1));
    vm.set_consensus_v2_from(Some(1));
    vm.set_liveness_v2_schedule(Some(LivenessV2Schedule {
        leader_rule: LivenessLeaderRule::RoundRobin,
        epoch_len,
    }));
    vm
}

fn state(validators: &[AccountId], reporter: AccountId) -> StateStore {
    let mut st = StateStore::new();
    for v in validators {
        st.insert(Account {
            id: *v,
            state: AccountState {
                balance: 10,
                stake: STAKE,
                ..Default::default()
            },
        });
    }
    if st.get(&reporter).is_none() {
        st.insert(Account {
            id: reporter,
            state: AccountState {
                balance: 10,
                ..Default::default()
            },
        });
    }
    st.set_slash_appeal_resolvers(Some(validators.to_vec()));
    st
}

fn report(
    vm: &Vm,
    st: &mut StateStore,
    reporter: AccountId,
    evidence: LivenessEvidenceV2,
    at: u64,
) -> Result<(), String> {
    let nonce = st.get(&reporter).unwrap().nonce;
    let tx = Transaction {
        nonce,
        sender: reporter,
        payload: TransactionPayload::ReportLivenessV2 { evidence },
        access_list: AccessList::default(),
    };
    vm.execute_with_context(
        &tx,
        st,
        VmExecutionContext {
            block_height: at,
            block_timestamp: 1,
            ..Default::default()
        },
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Round robin over 4: view `v` at height `h` is led by validator `(h + v) % 4`, so the offender
/// (index 1) leads view 1 at heights 0, 4, 8, ... and view 0 at 1, 5, 9, ... A report needs 5.
#[test]
fn three_missed_views_burn_one_percent_and_cannot_be_reused() {
    let (vals, ks) = set();
    let off = vals[1];
    let reporter = vals[0];
    let vm = vm(0);
    let mut st = state(&vals, reporter);
    // View 0 counts too: (h, 1) for h % 4 == 0, (h, 0) for h % 4 == 1.
    let ev = |hs: [u64; 5]| LivenessEvidenceV2 {
        offender: off,
        certs: hs
            .iter()
            .map(|&h| tc(&ks, 3, h, if h % 4 == 1 { 0 } else { 1 }))
            .collect(),
    };
    report(&vm, &mut st, reporter, ev([4, 5, 8, 9, 12]), 20).unwrap();
    assert_eq!(st.get(&off).unwrap().stake, STAKE - STAKE / 100);
    // Certificates at or below the last report's block were already covered.
    let err = report(&vm, &mut st, reporter, ev([16, 21, 24, 25, 28]), 30).unwrap_err();
    assert!(err.contains("already reported"), "{err}");
    // Fresh ones after the last report's block are fine.
    report(&vm, &mut st, reporter, ev([21, 24, 25, 28, 29]), 40).unwrap();
}

#[test]
fn wrong_leader_below_quorum_and_epoch_are_rejected() {
    let (vals, ks) = set();
    let off = vals[1];
    let reporter = vals[0];
    let mut st = state(&vals, reporter);
    let vm0 = vm(0);
    // Height 5 view 1 is led by vals[2], not the offender.
    let wrong = LivenessEvidenceV2 {
        offender: off,
        certs: vec![
            tc(&ks, 3, 4, 1),
            tc(&ks, 3, 5, 1),
            tc(&ks, 3, 8, 1),
            tc(&ks, 3, 9, 0),
            tc(&ks, 3, 12, 1),
        ],
    };
    assert!(report(&vm0, &mut st, reporter, wrong, 20)
        .unwrap_err()
        .contains("did not lead"));
    // Two signers of four is below the BFT quorum (3).
    let thin = LivenessEvidenceV2 {
        offender: off,
        certs: five(&ks, 2),
    };
    assert!(report(&vm0, &mut st, reporter, thin, 20)
        .unwrap_err()
        .contains("timeout certificate"));
    // With 10-block epochs, height 4 (epoch 0) and a report at 20 (epoch 1) don't mix.
    let vm10 = vm(10);
    let cross = LivenessEvidenceV2 {
        offender: off,
        certs: five(&ks, 3),
    };
    assert!(report(&vm10, &mut st, reporter, cross, 20)
        .unwrap_err()
        .contains("epoch"));
    assert_eq!(st.get(&off).unwrap().stake, STAKE, "nothing burned");
}

#[test]
fn off_without_schedule_or_activation() {
    let (vals, ks) = set();
    let mut st = state(&vals, vals[0]);
    let ev = LivenessEvidenceV2 {
        offender: vals[1],
        certs: five(&ks, 3),
    };
    let mut no_schedule = vm(0);
    no_schedule.set_liveness_v2_schedule(None);
    assert!(report(&no_schedule, &mut st, vals[0], ev.clone(), 20).is_err());
    let mut off = vm(0);
    off.set_liveness_slash_from(None);
    assert!(report(&off, &mut st, vals[0], ev, 20).is_err());
}

/// Audit 2026-12-12 (finding 9): a report pays per signature it makes execution check, and a
/// report that fails verification still pays for those checks.
#[test]
fn report_pays_per_signature_even_when_it_fails() {
    let (vals, ks) = set();
    let off = vals[1];
    let reporter = vals[0];
    let vm = vm(0);
    let mut st = state(&vals, reporter);
    let ev = LivenessEvidenceV2 {
        offender: off,
        certs: vec![tc(&ks, 3, 4, 1), tc(&ks, 3, 8, 1), tc(&ks, 3, 12, 1)],
    };
    let want = boing_execution::GAS_PER_TRANSFER + 9 * boing_execution::GAS_PER_LIVENESS_SIGNATURE;
    assert_eq!(boing_execution::report_liveness_v2_gas(&ev), want);
    let tx = |nonce, evidence| Transaction {
        nonce,
        sender: reporter,
        payload: TransactionPayload::ReportLivenessV2 { evidence },
        access_list: AccessList::default(),
    };
    let ctx = VmExecutionContext {
        block_height: 20,
        block_timestamp: 1,
        ..Default::default()
    };
    // Wrong offender: fails after the signature work, and the failed gas covers it.
    let mut wrong = ev.clone();
    wrong.offender = vals[2];
    let (r, failed) = vm.execute_with_context_metered_limit(&tx(0, wrong), &mut st, ctx, 0);
    assert!(r.is_err());
    assert_eq!(failed, want);
    let (r, _) = vm.execute_with_context_metered_limit(&tx(0, ev), &mut st, ctx, 0);
    assert_eq!(r.unwrap().gas_used, want);
}
