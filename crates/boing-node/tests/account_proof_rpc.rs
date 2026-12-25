//! Test boing_getAccountProof and boing_verifyAccountProof RPC.

use std::collections::HashMap;

use boing_node::node::BoingNode;
use boing_primitives::{Account, AccountId, AccountState};
use boing_state::StateStore;

fn node_with_accounts() -> BoingNode {
    // Use keys 0 and 128 for simple 2-leaf tree (proof works for these)
    let mut k0 = [0u8; 32];
    k0[0] = 0;
    let mut k128 = [0u8; 32];
    k128[0] = 128;
    let proposer = AccountId(k0);
    let genesis = boing_node::chain::ChainState::genesis(proposer);
    let chain = boing_node::chain::ChainState::from_genesis(genesis.clone());
    let mut consensus = boing_consensus::ConsensusEngine::single_validator(proposer);
    let _ = consensus.propose_and_commit(genesis);
    let mut state = StateStore::new();
    state.insert(Account {
        id: proposer,
        state: AccountState {
            balance: 1_000_000,
            nonce: 0,
            stake: 0,
            ..Default::default()
        },
    });
    state.insert(Account {
        id: AccountId(k128),
        state: AccountState {
            balance: 500,
            nonce: 1,
            stake: 0,
            ..Default::default()
        },
    });
    let native_aggregates = state.compute_native_aggregates();
    BoingNode {
        chain,
        consensus,
        state,
        executor: boing_execution::BlockExecutor::new(),
        producer: boing_node::block_producer::BlockProducer::new(proposer).with_max_txs(100),
        vm: boing_execution::Vm::new(),
        scheduler: boing_execution::TransactionScheduler::new(),
        mempool: boing_node::mempool::Mempool::new(),
        p2p: boing_p2p::P2pNode::default(),
        dapp_registry: boing_node::dapp_registry::DappRegistry::new(),
        intent_pool: boing_node::intent_pool::IntentPool::new(),
        qa_pool: boing_node::node::pending_qa_pool_default(),
        persistence: None,
        receipts: HashMap::new(),
        native_aggregates,
        head_broadcast: None,
        validator_signing_key: None,
        pending_commit: None,
        early_votes: HashMap::new(),
        stake_validator_set: None,
        slashed_equivocations: HashMap::new(),
        observed_votes: HashMap::new(),
        slash_registry: boing_governance::SlashRegistry::new(),
        governance: boing_governance::Governance::default(),
        liveness_miss_streak: HashMap::new(),
        leader_wait_started: None,
        open_validator_params: None,
        anchor_fallback_timeout: boing_node::node::DEFAULT_ANCHOR_FALLBACK_TIMEOUT,
        anchor_fallback_wait: None,
        last_local_vote_round: None,
        pending_since: None,
        proposal_timeout: boing_node::node::DEFAULT_PROPOSAL_TIMEOUT,
        media_blob_store: None,
        bls_dual_key_registry: boing_primitives::BlsDualKeyRegistry::new(),
        account_tx_cache_key: boing_node::account_tx_index::alloc_cache_key(),
        v2: Default::default(),
    }
}

#[test]
fn test_prove_account() {
    let mut node = node_with_accounts();
    let mut k128 = [0u8; 32];
    k128[0] = 128;
    let account_id = AccountId(k128);
    let proof = node.state.prove_account(&account_id).unwrap();
    assert!(proof.verify());
}

async fn request(app: &axum::Router, id: AccountId) -> serde_json::Value {
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let body = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"boing_getAccountProof","params":[hex::encode(id.0)]});
    let req = Request::post("/")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert!(res.status().is_success());
    serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[tokio::test]
async fn rpc_uses_current_proofs_under_shared_lock() {
    use boing_node::{rpc::rpc_router, security::RateLimitConfig};
    use std::sync::Arc;
    use tokio::sync::RwLock;
    let node = Arc::new(RwLock::new(node_with_accounts()));
    let app = rpc_router(node.clone(), &RateLimitConfig::default(), None, None, None);
    let id = AccountId([0; 32]);
    assert_eq!(
        request(&app, id).await["error"]["message"],
        "Account proof state is synchronizing; retry"
    );
    let expected = node.write().await.state.prove_account(&id).unwrap();
    let reader = node.read().await;
    let res = tokio::time::timeout(std::time::Duration::from_secs(5), request(&app, id))
        .await
        .unwrap();
    assert_eq!(res["result"]["root"], hex::encode(expected.root.0));
    assert_eq!(
        res["result"]["value_hash"],
        hex::encode(expected.value_hash.0)
    );
    assert_eq!(
        res["result"]["proof"],
        hex::encode(bincode::serialize(&expected).unwrap())
    );
    assert_eq!(
        request(&app, AccountId([42; 32])).await["error"]["message"],
        "Account not found"
    );
    drop(reader);
    node.write().await.state.get_mut(&id).unwrap().balance += 1;
    assert_eq!(
        request(&app, id).await["error"]["message"],
        "Account proof state is synchronizing; retry"
    );
    let root = node.write().await.state.state_root();
    assert_ne!(root, expected.root);
    assert_eq!(
        request(&app, id).await["result"]["root"],
        hex::encode(root.0)
    );
}

#[test]
fn proposal_revert_restores_committed_proof_at_activation() {
    let mut n = node_with_accounts();
    let id = AccountId([0; 32]);
    let height = n.chain.height();
    n.state.set_account_tree_v3_activation(Some(height + 1));
    n.state.set_storage_tree_v2_activation(Some(height + 1));
    let before = n.state.state_root_at_height(height);
    let proposal = n
        .producer
        .build_block(
            &n.chain,
            &n.mempool,
            &mut n.state,
            &n.executor,
            &n.consensus,
            true,
        )
        .expect("empty proposal");
    let committed = n.state.cached_account_proof(&id).unwrap().unwrap();
    let proposed = proposal
        .new_state
        .cached_account_proof(&id)
        .unwrap()
        .unwrap();
    assert_eq!(committed.root, before);
    assert_eq!(proposed.root, proposal.block.header.state_root);
    assert!(committed.verify() && proposed.verify());
}
