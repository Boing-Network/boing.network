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
