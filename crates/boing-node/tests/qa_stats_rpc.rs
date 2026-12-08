//! `boing_qaStats`: deploy QA outcome counts at admission plus review pool fill.

use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use boing_node::node::BoingNode;
use boing_node::rpc::rpc_router;
use boing_node::security::RateLimitConfig;
use boing_primitives::{AccessList, AccountId, SignedTransaction, Transaction, TransactionPayload};
use ed25519_dalek::SigningKey;
use http_body_util::BodyExt;
use rand::rngs::OsRng;
use tokio::sync::RwLock;
use tower::ServiceExt;

async fn rpc(node: Arc<RwLock<BoingNode>>, method: &str) -> serde_json::Value {
    let app = rpc_router(node, &RateLimitConfig::default(), None, None, None);
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": [] });
    let req = Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn qa_stats_reports_admission_counts_and_pool() {
    let node = Arc::new(RwLock::new(BoingNode::new()));
    {
        let n = node.read().await;
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let bad = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeploy {
                bytecode: vec![0xee],
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        assert!(n.mempool.insert(SignedTransaction::new(bad, &key)).is_err());
    }
    let v = rpc(node, "boing_qaStats").await;
    let r = &v["result"];
    assert_eq!(r["admission"]["checked"], 1, "{v}");
    assert_eq!(r["admission"]["reject"], 1);
    assert_eq!(r["admission"]["reject_by_rule"]["INVALID_OPCODE"], 1);
    assert!(r["pool"]["pending_count"].is_u64());
    assert!(r["pool"]["source"].is_string());
}
