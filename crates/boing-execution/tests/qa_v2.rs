//! QA v2 rules (`qa_v2_from`): the deploy blocklist also rejects code that starts with a
//! blocklisted contract, scam patterns match only at instruction boundaries, and the default
//! canonical review pool needs validator-sized stake and 3 votes. Each is checked on both sides
//! of the activation height.

use boing_execution::{
    canonical_qa_policy_at, canonical_qa_policy_for_network, BlockExecutor, ExecutionHistory,
};
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, ExecutionReceipt, Transaction,
    TransactionPayload, BASE_UNITS_PER_BOING as B,
};
use boing_qa::{QaPoolGovernanceConfig, RuleRegistry};
use boing_state::StateStore;

const V2: u64 = 500;
const PROPOSER: AccountId = AccountId([0x99; 32]);
const DEPLOYER: AccountId = AccountId([0x11; 32]);

fn funded() -> StateStore {
    let mut st = StateStore::new();
    st.insert(Account {
        id: DEPLOYER,
        state: AccountState {
            balance: 1_000_000 * B,
            ..Default::default()
        },
    });
    st
}

fn executor(registry: RuleRegistry) -> BlockExecutor {
    let mut e = BlockExecutor::with_policies(
        registry,
        QaPoolGovernanceConfig::development_default(),
        boing_tokenomics::NetworkFeePolicy::treasury_default(),
    );
    e.set_execution_history(Some(ExecutionHistory {
        qa_v2_from: Some(V2),
        ..Default::default()
    }));
    e
}

fn deploy(bytecode: Vec<u8>) -> Transaction {
    Transaction {
        nonce: 0,
        sender: DEPLOYER,
        payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
            bytecode,
            purpose_category: "dapp".into(),
            description_hash: None,
            asset_name: None,
            asset_symbol: None,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    }
}

fn run(e: &BlockExecutor, h: u64, tx: Transaction) -> ExecutionReceipt {
    let mut st = funded();
    e.execute_block(h, 0, &[tx], &mut st, PROPOSER)
        .expect("block")
        .1
        .remove(0)
}

#[test]
fn blocklisted_contract_with_appended_stop_rejected_from_v2() {
    let bad = vec![0x60, 0x01, 0x00];
    let e = executor(RuleRegistry::new().with_blocklist(vec![*blake3::hash(&bad).as_bytes()]));
    let mut padded = bad.clone();
    padded.push(0x00);

    assert!(!run(&e, V2 - 1, deploy(bad.clone())).success);
    let r = run(&e, V2 - 1, deploy(padded.clone()));
    assert!(
        r.success,
        "below v2 the exact-hash blocklist misses it: {r:?}"
    );
    let r = run(&e, V2, deploy(padded));
    assert!(!r.success, "from v2 the prefix blocklist rejects it: {r:?}");
}

#[test]
fn scam_pattern_inside_push_data_allowed_from_v2() {
    let e = executor(RuleRegistry::new().with_scam_patterns(vec![vec![0x01, 0x02]]));
    let in_data = vec![0x61, 0x01, 0x02, 0x00];
    assert!(!run(&e, V2 - 1, deploy(in_data.clone())).success);
    assert!(run(&e, V2, deploy(in_data)).success);
    assert!(!run(&e, V2, deploy(vec![0x01, 0x02, 0x00])).success);
}

#[test]
fn default_canonical_pool_is_stricter_from_v2() {
    let st = StateStore::new();
    assert_eq!(
        canonical_qa_policy_at(&st, false).1,
        QaPoolGovernanceConfig::canonical_default()
    );
    assert_eq!(
        canonical_qa_policy_at(&st, true).1,
        QaPoolGovernanceConfig::canonical_default_v2()
    );
    // A committed pool config wins on both sides of the gate.
    let mut st = StateStore::new();
    let committed = QaPoolGovernanceConfig::production_default();
    st.qa_policy_mut().pool_config_json = Some(serde_json::to_vec(&committed).unwrap());
    assert_eq!(canonical_qa_policy_at(&st, true).1, committed);
}

/// A network can lower the v2 default pool's reviewer stake (testnet: its 100 BOING open-validator
/// bond); everything else about the v2 default stays, and a committed pool config still wins.
#[test]
fn network_reviewer_stake_override() {
    let st = StateStore::new();
    let pool = canonical_qa_policy_for_network(&st, true, Some(100)).1;
    assert_eq!(pool.min_voter_stake, 100);
    assert_eq!(
        pool.min_quorum_votes,
        QaPoolGovernanceConfig::canonical_default_v2().min_quorum_votes
    );
    assert_eq!(
        canonical_qa_policy_for_network(&st, true, None).1,
        QaPoolGovernanceConfig::canonical_default_v2()
    );
    // Below the v2 gate the override does nothing.
    assert_eq!(
        canonical_qa_policy_for_network(&st, false, Some(100)).1,
        QaPoolGovernanceConfig::canonical_default()
    );
    let mut st = StateStore::new();
    let committed = QaPoolGovernanceConfig::production_default();
    st.qa_policy_mut().pool_config_json = Some(serde_json::to_vec(&committed).unwrap());
    assert_eq!(
        canonical_qa_policy_for_network(&st, true, Some(100)).1,
        committed
    );
}

/// Audit 2026-12-12 (finding 8): on a chain with an open validator set, the QA v2 default pool
/// only takes votes from its current consensus set. A faucet-funded side account with the
/// reviewer stake can't vote; validators can, and three of them decide.
#[test]
fn only_current_validators_review_in_the_v2_pool() {
    use boing_primitives::QaPoolVoteKind;
    use boing_state::OpenValidatorParams;
    let vals = [
        AccountId([0x21; 32]),
        AccountId([0x22; 32]),
        AccountId([0x23; 32]),
    ];
    let side = AccountId([0x31; 32]);
    let mut st = funded();
    for id in vals.iter().chain([&side]) {
        st.insert(Account {
            id: *id,
            state: AccountState {
                balance: 1_000 * B,
                stake: 100 * B,
                ..Default::default()
            },
        });
    }
    st.qa_policy_mut().registry_json = Some(
        serde_json::to_vec(&RuleRegistry::new().with_always_review_categories(vec!["meme".into()]))
            .unwrap(),
    );
    st.set_open_validator_params(Some(OpenValidatorParams {
        anchors: vals.to_vec(),
        ..Default::default()
    }));
    st.apply_open_validator_block_hook(0, vals[0]);

    let mut e = BlockExecutor::with_policies(
        RuleRegistry::new(),
        QaPoolGovernanceConfig::development_default(),
        boing_tokenomics::NetworkFeePolicy::treasury_default(),
    );
    e.set_execution_history(Some(ExecutionHistory {
        qa_canonical_from: Some(0),
        qa_v2_from: Some(0),
        qa_v2_min_voter_stake: Some(100),
        ..Default::default()
    }));
    let mut d = deploy(vec![0x00]);
    if let TransactionPayload::ContractDeployWithPurposeAndMetadata {
        purpose_category, ..
    } = &mut d.payload
    {
        *purpose_category = "meme".into();
    }
    let block = |h: u64, st: &mut StateStore, tx: Transaction| {
        e.execute_block(h, 0, &[tx], st, PROPOSER)
            .expect("block")
            .1
            .remove(0)
    };
    let r = block(1, &mut st, d.clone());
    assert_eq!(r.return_data, b"qa_pending", "{r:?}");
    let vote = |sender: AccountId| Transaction {
        nonce: 0,
        sender,
        payload: TransactionPayload::QaPoolVote {
            subject: d.id(),
            vote: QaPoolVoteKind::Allow,
        },
        access_list: AccessList::default(),
    };
    let r = block(2, &mut st, vote(side));
    assert!(!r.success, "a non-validator can't review: {r:?}");
    for (i, v) in vals.iter().enumerate() {
        let r = block(3 + i as u64, &mut st, vote(*v));
        assert!(r.success, "{r:?}");
    }
    assert!(st.qa_pending(&d.id()).is_none(), "three validators decided");
}

/// An open (non-anchor) validator reviews from its owner account, which registered it and holds
/// its bond; the consensus set lists its node id, a different key.
#[test]
fn open_validator_reviews_from_its_owner_account() {
    use boing_primitives::QaPoolVoteKind;
    use boing_state::{OpenValidatorParams, ValidatorRecord, ValidatorStatus};
    let anchors = [AccountId([0x21; 32]), AccountId([0x22; 32])];
    let node = AccountId([0x41; 32]);
    let owner = AccountId([0x42; 32]);
    let mut st = funded();
    for id in anchors.iter().chain([&owner]) {
        st.insert(Account {
            id: *id,
            state: AccountState {
                balance: 1_000 * B,
                stake: 100 * B,
                ..Default::default()
            },
        });
    }
    st.qa_policy_mut().registry_json = Some(
        serde_json::to_vec(&RuleRegistry::new().with_always_review_categories(vec!["meme".into()]))
            .unwrap(),
    );
    st.set_open_validator_params(Some(OpenValidatorParams {
        anchors: anchors.to_vec(),
        ..Default::default()
    }));
    st.apply_open_validator_block_hook(0, anchors[0]);
    {
        let ov = st.open_validators_mut();
        ov.records.insert(
            node,
            ValidatorRecord {
                owner,
                bond: 100 * B,
                registered_at: 0,
                status: ValidatorStatus::Active,
                jail_count: 0,
            },
        );
        ov.active = vec![node];
    }

    let mut e = BlockExecutor::with_policies(
        RuleRegistry::new(),
        QaPoolGovernanceConfig::development_default(),
        boing_tokenomics::NetworkFeePolicy::treasury_default(),
    );
    e.set_execution_history(Some(ExecutionHistory {
        qa_canonical_from: Some(0),
        qa_v2_from: Some(0),
        qa_v2_min_voter_stake: Some(100),
        ..Default::default()
    }));
    let mut d = deploy(vec![0x00]);
    if let TransactionPayload::ContractDeployWithPurposeAndMetadata {
        purpose_category, ..
    } = &mut d.payload
    {
        *purpose_category = "meme".into();
    }
    let block = |h: u64, st: &mut StateStore, tx: Transaction| {
        e.execute_block(h, 0, &[tx], st, PROPOSER)
            .expect("block")
            .1
            .remove(0)
    };
    let r = block(1, &mut st, d.clone());
    assert_eq!(r.return_data, b"qa_pending", "{r:?}");
    let vote = |sender: AccountId, nonce: u64| Transaction {
        nonce,
        sender,
        payload: TransactionPayload::QaPoolVote {
            subject: d.id(),
            vote: QaPoolVoteKind::Allow,
        },
        access_list: AccessList::default(),
    };
    for (i, v) in anchors.iter().enumerate() {
        let r = block(2 + i as u64, &mut st, vote(*v, 0));
        assert!(r.success, "{v:?}: {r:?}");
    }
    // Registered at 0: the open validator waits QA_REVIEWER_MIN_EPOCHS epochs (anchors don't).
    let wait = boing_execution::QA_REVIEWER_MIN_EPOCHS * OpenValidatorParams::default().epoch_len;
    let r = block(wait - 1, &mut st, vote(owner, 0));
    assert!(!r.success, "too new to review: {r:?}");
    assert!(st.qa_pending(&d.id()).is_some());
    let nonce = st.get(&owner).unwrap().nonce;
    let r = block(wait, &mut st, vote(owner, nonce));
    assert!(r.success, "{r:?}");
    assert!(st.qa_pending(&d.id()).is_none(), "three reviewers decided");
}
