//! Staking reward pool through a node: the block hook runs in the producer and in follower import
//! with the same result (state roots agree), records the leader's production, and leaves excluded
//! validators untracked. Monthly settlement is covered by `boing_tokenomics::reward_pool` tests.
//! (Own test binary: it sets process env `BOING_CHAIN_ID`.)

use boing_execution::ExecutionHistory;
use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_primitives::{
    Account, AccountId, AccountState, SignedTransaction, Transaction, TransactionPayload,
    BASE_UNITS_PER_BOING as B,
};
use boing_tokenomics::{
    reward_pool_status, staking_reward_pool_account, NetworkFeePolicy, RewardPoolRule,
};
use ed25519_dalek::SigningKey;

const CHAIN_ID: u64 = 6913;

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}
fn idk(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn net(rule: Option<RewardPoolRule>) -> (BoingNode, BoingNode) {
    std::env::set_var("BOING_CHAIN_ID", CHAIN_ID.to_string());
    let v = key(1);
    let vid = idk(&v);
    let genesis = ChainState::genesis(vid);
    let mk = |local: AccountId, sk: Option<SigningKey>| {
        let mut n = BoingNode::with_validators(vec![vid], local, sk);
        n.chain = ChainState::from_genesis(genesis.clone());
        n.executor
            .set_fee_policy(NetworkFeePolicy::micro_fee_default());
        n.executor.set_execution_history(Some(ExecutionHistory {
            chain_id: CHAIN_ID,
            reward_pool: rule.clone(),
            ..Default::default()
        }));
        n.state = boing_state::StateStore::new();
        for (id, balance) in [
            (idk(&key(10)), 1_000 * B),
            (staking_reward_pool_account(), 500_000_000 * B),
        ] {
            n.state.insert(Account {
                id,
                state: AccountState {
                    balance,
                    ..Default::default()
                },
            });
        }
        n
    };
    (mk(vid, Some(v)), mk(AccountId([0x77; 32]), None))
}

fn transfer(nonce: u64) -> SignedTransaction {
    let k = key(10);
    let mut tx = Transaction {
        nonce,
        sender: idk(&k),
        payload: TransactionPayload::Transfer {
            to: AccountId([0xd0; 32]),
            amount: B,
        },
        access_list: Default::default(),
    };
    tx.access_list = tx.suggested_parallel_access_list();
    SignedTransaction::new_for_chain(tx, &k, CHAIN_ID)
}

fn run_blocks(leader: &mut BoingNode, follower: &mut BoingNode, n: u64) {
    for nonce in 0..n {
        leader
            .submit_transaction(transfer(nonce))
            .expect("admitted");
        leader.produce_block_if_ready().expect("block");
        let b = leader
            .chain
            .get_block_by_height(leader.chain.height())
            .unwrap();
        follower.import_network_block_catchup(&b).expect("imports");
        assert_eq!(follower.chain.latest_hash(), leader.chain.latest_hash());
    }
}

#[test]
fn producer_and_follower_agree_and_leader_is_tracked() {
    let (mut leader, mut follower) = net(Some(RewardPoolRule {
        from: 0,
        excluded: Vec::new(),
    }));
    run_blocks(&mut leader, &mut follower, 3);
    let vid = idk(&key(1));
    for node in [&leader, &follower] {
        let st = reward_pool_status(&node.state);
        assert!(st.started);
        assert_eq!(st.total_blocks, 3);
        assert_eq!(st.validators.len(), 1);
        assert_eq!(st.validators[0].validator, vid);
        assert_eq!(st.validators[0].present, 3);
        assert_eq!(st.validators[0].uptime_bps(), 10_000);
    }
    // Nothing is paid inside the first month.
    assert_eq!(
        leader
            .state
            .get(&staking_reward_pool_account())
            .unwrap()
            .balance,
        500_000_000 * B
    );
}

#[test]
fn excluded_validator_is_not_tracked() {
    let (mut leader, mut follower) = net(Some(RewardPoolRule {
        from: 0,
        excluded: vec![idk(&key(1))],
    }));
    run_blocks(&mut leader, &mut follower, 2);
    let st = reward_pool_status(&follower.state);
    assert_eq!(st.total_blocks, 2);
    assert!(st.validators.is_empty());
}

#[test]
fn off_without_a_rule() {
    let (mut leader, mut follower) = net(None);
    run_blocks(&mut leader, &mut follower, 1);
    assert!(!reward_pool_status(&leader.state).started);
}
