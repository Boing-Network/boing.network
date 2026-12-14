//! Native multisig through a node: mempool admission, block production, follower import (same
//! state), approval by a second owner, and the activation gate.
//! (Own test binary: it sets process env `BOING_CHAIN_ID`.)

use boing_execution::ExecutionHistory;
use boing_node::chain::ChainState;
use boing_node::mempool::MempoolError;
use boing_node::node::BoingNode;
use boing_primitives::{
    multisig_account, Account, AccountId, AccountState, MultisigAction, SignedTransaction,
    Transaction, TransactionPayload, BASE_UNITS_PER_BOING as B,
};
use boing_tokenomics::NetworkFeePolicy;
use ed25519_dalek::SigningKey;

const CHAIN_ID: u64 = 6913;
const DAY: u64 = 86_400;

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}
fn idk(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn net(multisig_from: Option<u64>) -> (BoingNode, BoingNode) {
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
            multisig_from,
            ..Default::default()
        }));
        n.state = boing_state::StateStore::new();
        for (id, balance) in [
            (idk(&key(10)), 1_000 * B),
            (idk(&key(11)), 10 * B),
            (idk(&key(12)), 10 * B),
            (vid, 1_000 * B),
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

fn signed(k: &SigningKey, nonce: u64, payload: TransactionPayload) -> SignedTransaction {
    let mut tx = Transaction {
        nonce,
        sender: idk(k),
        payload,
        access_list: Default::default(),
    };
    tx.access_list = tx.suggested_parallel_access_list();
    SignedTransaction::new_for_chain(tx, k, CHAIN_ID)
}

fn produce_and_sync(leader: &mut BoingNode, follower: &mut BoingNode) {
    leader.produce_block_if_ready().expect("block");
    let h = leader.chain.height();
    let b = leader.chain.get_block_by_height(h).unwrap();
    follower.import_network_block_catchup(&b).expect("imports");
    assert_eq!(follower.chain.latest_hash(), leader.chain.latest_hash());
}

#[test]
fn two_of_three_payout_and_follower_agree() {
    let (mut leader, mut follower) = net(Some(0));
    let (a, b, c) = (key(10), key(11), key(12));
    let payee = AccountId([0xd0; 32]);
    let ms = multisig_account(&idk(&a), 0);

    leader
        .submit_transaction(signed(
            &a,
            0,
            TransactionPayload::MultisigCreate {
                owners: vec![idk(&a), idk(&b), idk(&c)],
                threshold: 2,
            },
        ))
        .expect("create admitted");
    leader
        .submit_transaction(signed(
            &a,
            1,
            TransactionPayload::Transfer {
                to: ms,
                amount: 500 * B,
            },
        ))
        .expect("funding admitted");
    produce_and_sync(&mut leader, &mut follower);

    leader
        .submit_transaction(signed(
            &a,
            2,
            TransactionPayload::MultisigPropose {
                multisig: ms,
                action: MultisigAction::Transfer {
                    to: payee,
                    amount: 200 * B,
                },
                expires_at: now() + DAY,
            },
        ))
        .expect("propose admitted");
    produce_and_sync(&mut leader, &mut follower);
    assert!(
        leader.state.get(&payee).is_none(),
        "one approval is not enough"
    );

    // An outsider is refused at submit.
    let err = leader
        .submit_transaction(signed(
            &key(1),
            0,
            TransactionPayload::MultisigApprove {
                multisig: ms,
                proposal_id: 1,
                action_hash: boing_primitives::multisig_action_hash(&MultisigAction::Transfer {
                    to: payee,
                    amount: 200 * B,
                }),
            },
        ))
        .unwrap_err();
    assert!(
        matches!(err, MempoolError::MultisigRejected(ref m) if m.contains("only an owner")),
        "{err}"
    );

    leader
        .submit_transaction(signed(
            &b,
            0,
            TransactionPayload::MultisigApprove {
                multisig: ms,
                proposal_id: 1,
                action_hash: boing_primitives::multisig_action_hash(&MultisigAction::Transfer {
                    to: payee,
                    amount: 200 * B,
                }),
            },
        ))
        .expect("approve admitted");
    produce_and_sync(&mut leader, &mut follower);
    for n in [&leader, &follower] {
        assert_eq!(n.state.get(&payee).unwrap().balance, 200 * B);
        assert_eq!(n.state.get(&ms).unwrap().balance, 300 * B);
    }
}

#[test]
fn refused_before_activation() {
    let (leader, _) = net(None);
    let err = leader
        .submit_transaction(signed(
            &key(10),
            0,
            TransactionPayload::MultisigCreate {
                owners: vec![idk(&key(10)), idk(&key(11))],
                threshold: 2,
            },
        ))
        .unwrap_err();
    assert!(
        matches!(err, MempoolError::MultisigRejected(ref m) if m.contains("not active")),
        "{err}"
    );
}

async fn rpc(app: &axum::Router, method: &str, params: serde_json::Value) -> serde_json::Value {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

/// `boing_getMultisig` shows owners, threshold, balance and open proposals with who approved.
#[tokio::test]
async fn get_multisig_rpc() {
    let (mut leader, mut follower) = net(Some(0));
    let (a, b) = (key(10), key(11));
    let payee = AccountId([0xd1; 32]);
    let ms = multisig_account(&idk(&a), 0);
    leader
        .submit_transaction(signed(
            &a,
            0,
            TransactionPayload::MultisigCreate {
                owners: vec![idk(&a), idk(&b)],
                threshold: 2,
            },
        ))
        .unwrap();
    leader
        .submit_transaction(signed(
            &a,
            1,
            TransactionPayload::Transfer {
                to: ms,
                amount: 50 * B,
            },
        ))
        .unwrap();
    produce_and_sync(&mut leader, &mut follower);
    leader
        .submit_transaction(signed(
            &a,
            2,
            TransactionPayload::MultisigPropose {
                multisig: ms,
                action: MultisigAction::Transfer {
                    to: payee,
                    amount: 5 * B,
                },
                expires_at: now() + DAY,
            },
        ))
        .unwrap();
    produce_and_sync(&mut leader, &mut follower);

    let node = std::sync::Arc::new(tokio::sync::RwLock::new(leader));
    let app = boing_node::rpc::rpc_router(
        node,
        &boing_node::security::RateLimitConfig::default(),
        None,
        None,
        None,
    );
    let hex = |x: &AccountId| format!("0x{}", hex::encode(x.0));
    let v = rpc(&app, "boing_getMultisig", serde_json::json!([hex(&ms)])).await;
    let m = &v["result"]["multisig"];
    assert_eq!(m["threshold"], 2, "{v}");
    assert_eq!(
        m["owners"],
        serde_json::json!([hex(&idk(&a)), hex(&idk(&b))])
    );
    assert_eq!(m["balance"], (50 * B).to_string());
    assert_eq!(m["proposal_count"], 1);
    let p = &m["proposals"][0];
    assert_eq!(p["status"], "open");
    assert_eq!(p["approvals"], 1);
    assert_eq!(p["approved_by"], serde_json::json!([hex(&idk(&a))]));
    assert_eq!(p["action"]["type"], "transfer");
    assert_eq!(p["action"]["to"], hex(&payee));
    assert_eq!(v["result"]["active_from_height"], 0);

    let none = rpc(&app, "boing_getMultisig", serde_json::json!([hex(&payee)])).await;
    assert!(none["result"]["multisig"].is_null(), "{none}");
    let bad = rpc(&app, "boing_getMultisig", serde_json::json!([])).await;
    assert_eq!(bad["error"]["code"], -32602);
}
