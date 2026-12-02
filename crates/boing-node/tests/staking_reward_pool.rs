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

async fn rpc_call(
    app: &mut axum::Router,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

#[tokio::test]
async fn rpc_reports_month_in_progress_and_settlements() {
    use boing_tokenomics::reward_pool::{apply_reward_pool_block, REWARD_POOL_MONTH_SECS};
    let (mut leader, mut follower) = net(Some(RewardPoolRule {
        from: 0,
        excluded: Vec::new(),
    }));
    run_blocks(&mut leader, &mut follower, 2);
    let vid = idk(&key(1));
    let vid_hex = format!("0x{}", hex::encode(vid.0));
    let start = reward_pool_status(&leader.state).start_time;
    let node = std::sync::Arc::new(tokio::sync::RwLock::new(leader));
    let mut app = boing_node::rpc::rpc_router(
        node.clone(),
        &boing_node::security::RateLimitConfig::default(),
        None,
        None,
        None,
    );

    let v = rpc_call(
        &mut app,
        "boing_getStakingRewardPool",
        serde_json::json!([]),
    )
    .await;
    let r = &v["result"];
    assert_eq!(r["balance"], (500_000_000 * B).to_string());
    assert_eq!(r["active_from_height"], 0);
    assert_eq!(r["rules"]["uptime_threshold_bps"], 9_000);
    assert_eq!(r["rules"]["min_shares"], 10);
    let m = &r["current_month"];
    assert_eq!(m["started"], true);
    assert_eq!(m["total_blocks"], "2");
    assert_eq!(m["settles_after"], start + REWARD_POOL_MONTH_SECS);
    let val = &m["validators"][0];
    assert_eq!(val["validator"], vid_hex);
    assert_eq!(val["produced_blocks"], "2.000");
    assert_eq!(val["expected_blocks"], "2.000");
    assert_eq!(val["uptime_bps"], 10_000);
    assert_eq!(val["qualifies"], true);
    let budget: u128 = r["rules"]["monthly_budget"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(val["estimated_payout"], (budget / 10).to_string());
    assert_eq!(r["settlement_count"], 0);
    assert!(r["latest_settlement"].is_null());

    // A block in the next month settles month 0.
    {
        let mut n = node.write().await;
        apply_reward_pool_block(
            &mut n.state,
            start + REWARD_POOL_MONTH_SECS,
            vid,
            &[vid],
            &[],
            boing_primitives::Denomination::BaseUnits,
        );
    }
    let v = rpc_call(
        &mut app,
        "boing_getStakingRewardPool",
        serde_json::json!([]),
    )
    .await;
    assert_eq!(v["result"]["settlement_count"], 1);
    assert_eq!(
        v["result"]["latest_settlement"]["paid"],
        (budget / 10).to_string()
    );

    let v = rpc_call(
        &mut app,
        "boing_getStakingRewardPoolSettlement",
        serde_json::json!([0]),
    )
    .await;
    let s = &v["result"]["settlement"];
    assert_eq!(s["month"], 0);
    assert_eq!(s["validators_tracked"], 1);
    assert_eq!(s["payouts"][0]["validator"], vid_hex);
    assert_eq!(s["payouts"][0]["amount"], (budget / 10).to_string());
    assert_eq!(s["payouts"][0]["uptime_bps"], 10_000);

    let v = rpc_call(
        &mut app,
        "boing_getStakingRewardPoolSettlement",
        serde_json::json!(["1"]),
    )
    .await;
    assert!(v["result"]["settlement"].is_null());
    let v = rpc_call(
        &mut app,
        "boing_getStakingRewardPoolSettlement",
        serde_json::json!([]),
    )
    .await;
    assert_eq!(v["error"]["code"], -32602);
}
