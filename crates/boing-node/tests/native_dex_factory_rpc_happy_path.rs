//! Native DEX pair directory: deploy factory + pool → `register_pair` → read `pairs_count` / `get_pair_at` via RPC.
//!
//! Asserts **`Log3`** on register ([`NATIVE_DEX_FACTORY_TOPIC_REGISTER`]) and contract **`return_data`** on view-style calls.

use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use boing_execution::{
    encode_get_pair_at_calldata, encode_pairs_count_calldata, encode_register_pair_calldata,
    native_dex_factory_bytecode, NATIVE_DEX_FACTORY_TOPIC_REGISTER,
};
use boing_node::rpc::rpc_router;
use boing_node::security::RateLimitConfig;
use boing_primitives::{
    nonce_derived_contract_address, AccessList, Account, AccountId, AccountState,
    SignedTransaction, Transaction, TransactionPayload,
};
use boing_state::StateStore;
use ed25519_dalek::SigningKey;
use http_body_util::BodyExt;
use rand::rngs::OsRng;
use tokio::sync::RwLock;
use tower::ServiceExt;

fn node_with_proposer_key(signing_key: &SigningKey, balance: u128) -> boing_node::node::BoingNode {
    let proposer = AccountId(signing_key.verifying_key().to_bytes());
    let genesis = boing_node::chain::ChainState::genesis(proposer);
    let chain = boing_node::chain::ChainState::from_genesis(genesis.clone());
    let mut consensus = boing_consensus::ConsensusEngine::single_validator(proposer);
    let _ = consensus.propose_and_commit(genesis);

    let mut state = StateStore::new();
    state.insert(Account {
        id: proposer,
        state: AccountState {
            balance: balance * boing_primitives::BASE_UNITS_PER_BOING,
            nonce: 0,
            stake: 0,
            ..Default::default()
        },
    });

    let native_aggregates = state.compute_native_aggregates();
    boing_node::node::BoingNode {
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

async fn rpc_call(
    app: &mut axum::Router,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let req = Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).expect("json")
}

fn hex_account(id: &AccountId) -> String {
    format!("0x{}", hex::encode(id.0))
}

fn tx_id_hex(tx: &Transaction) -> String {
    format!("0x{}", hex::encode(tx.id().0))
}

fn assert_factory_register_log3(
    rpc: &serde_json::Value,
    token_a: &AccountId,
    token_b: &AccountId,
    pool: &AccountId,
) {
    let logs = rpc
        .get("result")
        .and_then(|r| r.get("logs"))
        .and_then(|l| l.as_array())
        .expect("transaction receipt logs");
    let t0 = format!("0x{}", hex::encode(NATIVE_DEX_FACTORY_TOPIC_REGISTER));
    let mut found = false;
    for log in logs {
        let topics = log
            .get("topics")
            .and_then(|t| t.as_array())
            .expect("topics");
        if topics.len() != 3 {
            continue;
        }
        if topics[0].as_str().unwrap() != t0 {
            continue;
        }
        assert_eq!(topics[1].as_str().unwrap(), hex_account(token_a));
        assert_eq!(topics[2].as_str().unwrap(), hex_account(token_b));
        let data = log.get("data").and_then(|d| d.as_str()).expect("data");
        let raw = hex::decode(data.trim_start_matches("0x")).unwrap();
        assert_eq!(raw.len(), 32);
        assert_eq!(raw.as_slice(), pool.0.as_slice());
        found = true;
        break;
    }
    assert!(found, "expected Log3 for register_pair");
}

#[tokio::test]
async fn native_dex_factory_deploy_register_and_query_via_rpc() {
    let signing_key = SigningKey::generate(&mut OsRng);
    let proposer = AccountId(signing_key.verifying_key().to_bytes());
    let node = Arc::new(RwLock::new(node_with_proposer_key(
        &signing_key,
        50_000_000,
    )));
    let mut app = rpc_router(node.clone(), &RateLimitConfig::default(), None, None, None);

    let pool_bytecode = boing_execution::constant_product_pool_bytecode();
    let deploy_pool = Transaction {
        nonce: 0,
        sender: proposer,
        payload: TransactionPayload::ContractDeployWithPurpose {
            bytecode: pool_bytecode,
            purpose_category: "dapp".to_string(),
            description_hash: None,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    };
    let signed_pool = SignedTransaction::new(deploy_pool, &signing_key);
    let hex_pool = format!(
        "0x{}",
        hex::encode(bincode::serialize(&signed_pool).unwrap())
    );
    let v0 = rpc_call(
        &mut app,
        "boing_submitTransaction",
        serde_json::json!([hex_pool]),
    )
    .await;
    assert!(v0.get("error").is_none(), "{v0:?}");
    {
        let mut n = node.write().await;
        n.produce_block_if_ready().expect("block with pool deploy");
    }

    let factory_bytecode = native_dex_factory_bytecode();
    let deploy_factory = Transaction {
        nonce: 1,
        sender: proposer,
        payload: TransactionPayload::ContractDeployWithPurpose {
            bytecode: factory_bytecode,
            purpose_category: "dapp".to_string(),
            description_hash: None,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    };
    let signed_factory = SignedTransaction::new(deploy_factory, &signing_key);
    let hex_factory = format!(
        "0x{}",
        hex::encode(bincode::serialize(&signed_factory).unwrap())
    );
    let v1 = rpc_call(
        &mut app,
        "boing_submitTransaction",
        serde_json::json!([hex_factory]),
    )
    .await;
    assert!(v1.get("error").is_none(), "{v1:?}");
    {
        let mut n = node.write().await;
        n.produce_block_if_ready()
            .expect("block with factory deploy");
    }

    let pool = nonce_derived_contract_address(&proposer, 0);
    let factory = nonce_derived_contract_address(&proposer, 1);
    let token_a = AccountId([0xAA; 32]);
    let token_b = AccountId([0xBB; 32]);

    let al = AccessList::new(vec![proposer, factory], vec![proposer, factory]);
    let reg_calldata = encode_register_pair_calldata(&token_a, &token_b, &pool);
    let reg_tx = Transaction {
        nonce: 2,
        sender: proposer,
        payload: TransactionPayload::ContractCall {
            contract: factory,
            calldata: reg_calldata,
        },
        access_list: al.clone(),
    };
    let signed_reg = SignedTransaction::new(reg_tx, &signing_key);
    let hex_reg = format!(
        "0x{}",
        hex::encode(bincode::serialize(&signed_reg).unwrap())
    );
    let v2 = rpc_call(
        &mut app,
        "boing_submitTransaction",
        serde_json::json!([hex_reg]),
    )
    .await;
    assert!(v2.get("error").is_none(), "{v2:?}");
    {
        let mut n = node.write().await;
        n.produce_block_if_ready().expect("block with register");
    }
    let register_block_height = {
        let n = node.read().await;
        n.chain.height()
    };

    let r_reg = rpc_call(
        &mut app,
        "boing_getTransactionReceipt",
        serde_json::json!([tx_id_hex(&signed_reg.tx)]),
    )
    .await;
    assert_factory_register_log3(&r_reg, &token_a, &token_b, &pool);

    let cnt_calldata = encode_pairs_count_calldata();
    let cnt_tx = Transaction {
        nonce: 3,
        sender: proposer,
        payload: TransactionPayload::ContractCall {
            contract: factory,
            calldata: cnt_calldata,
        },
        access_list: al.clone(),
    };
    let signed_cnt = SignedTransaction::new(cnt_tx, &signing_key);
    let hex_cnt = format!(
        "0x{}",
        hex::encode(bincode::serialize(&signed_cnt).unwrap())
    );
    let v3 = rpc_call(
        &mut app,
        "boing_submitTransaction",
        serde_json::json!([hex_cnt]),
    )
    .await;
    assert!(v3.get("error").is_none(), "{v3:?}");
    {
        let mut n = node.write().await;
        n.produce_block_if_ready().expect("block with pairs_count");
    }
    let r_cnt = rpc_call(
        &mut app,
        "boing_getTransactionReceipt",
        serde_json::json!([tx_id_hex(&signed_cnt.tx)]),
    )
    .await;
    let rd = r_cnt
        .get("result")
        .and_then(|r| r.get("return_data"))
        .and_then(|x| x.as_str())
        .expect("return_data");
    let raw = hex::decode(rd.trim_start_matches("0x")).unwrap();
    assert_eq!(raw.len(), 32);
    assert_eq!(raw[31], 1);

    let get_calldata = encode_get_pair_at_calldata(0);
    let get_tx = Transaction {
        nonce: 4,
        sender: proposer,
        payload: TransactionPayload::ContractCall {
            contract: factory,
            calldata: get_calldata,
        },
        access_list: al,
    };
    let signed_get = SignedTransaction::new(get_tx, &signing_key);
    let hex_get = format!(
        "0x{}",
        hex::encode(bincode::serialize(&signed_get).unwrap())
    );
    let v4 = rpc_call(
        &mut app,
        "boing_submitTransaction",
        serde_json::json!([hex_get]),
    )
    .await;
    assert!(v4.get("error").is_none(), "{v4:?}");
    {
        let mut n = node.write().await;
        n.produce_block_if_ready().expect("block with get_pair_at");
    }
    let r_get = rpc_call(
        &mut app,
        "boing_getTransactionReceipt",
        serde_json::json!([tx_id_hex(&signed_get.tx)]),
    )
    .await;
    let rd2 = r_get
        .get("result")
        .and_then(|r| r.get("return_data"))
        .and_then(|x| x.as_str())
        .expect("return_data");
    let raw2 = hex::decode(rd2.trim_start_matches("0x")).unwrap();
    assert_eq!(raw2.len(), 96);
    assert_eq!(&raw2[0..32], token_a.0.as_slice());
    assert_eq!(&raw2[32..64], token_b.0.as_slice());
    assert_eq!(&raw2[64..96], pool.0.as_slice());

    let factory_hex = hex_account(&factory);
    let pool_hex = hex_account(&pool);
    let token_a_hex = hex_account(&token_a);
    std::env::set_var("BOING_CANONICAL_NATIVE_DEX_FACTORY", &factory_hex);
    let lp = rpc_call(
        &mut app,
        "boing_listDexPools",
        serde_json::json!([{ "limit": 10 }]),
    )
    .await;
    assert!(lp.get("error").is_none(), "{lp:?}");
    let pools = lp
        .get("result")
        .and_then(|r| r.get("pools"))
        .and_then(|p| p.as_array())
        .expect("pools");
    assert_eq!(pools.len(), 1);
    assert_eq!(
        pools[0].get("poolHex").and_then(|x| x.as_str()),
        Some(pool_hex.as_str())
    );
    assert_eq!(
        pools[0].get("tokenAHex").and_then(|x| x.as_str()),
        Some(token_a_hex.as_str())
    );
    // No code at these ids and no operator map: decimals are unknown (null), never a guessed 18.
    assert!(pools[0]
        .get("tokenADecimals")
        .expect("tokenADecimals")
        .is_null());
    assert!(pools[0]
        .get("tokenBDecimals")
        .expect("tokenBDecimals")
        .is_null());
    assert_eq!(
        pools[0].get("createdAtHeight").and_then(|x| x.as_u64()),
        Some(register_block_height)
    );

    let lt = rpc_call(
        &mut app,
        "boing_listDexTokens",
        serde_json::json!([{ "limit": 50 }]),
    )
    .await;
    assert!(lt.get("error").is_none(), "{lt:?}");
    let tokens = lt
        .get("result")
        .and_then(|r| r.get("tokens"))
        .and_then(|p| p.as_array())
        .expect("tokens");
    assert_eq!(tokens.len(), 2);
    for t in tokens {
        assert_eq!(
            t.get("firstSeenHeight").and_then(|x| x.as_u64()),
            Some(register_block_height)
        );
        assert_eq!(
            t.get("metadataSource").and_then(|x| x.as_str()),
            Some("abbrev")
        );
        assert!(t.get("decimals").expect("decimals").is_null());
        assert!(t.get("decimalsSource").expect("decimalsSource").is_null());
    }

    let lt_diag = rpc_call(
        &mut app,
        "boing_listDexTokens",
        serde_json::json!([{ "limit": 50, "includeDiagnostics": true }]),
    )
    .await;
    assert!(lt_diag.get("error").is_none(), "{lt_diag:?}");
    let d = lt_diag
        .get("result")
        .and_then(|r| r.get("diagnostics"))
        .expect("diagnostics");
    assert!(d.get("receiptScans").and_then(|x| x.as_u64()).unwrap_or(0) >= 1);
    assert_eq!(
        d.get("receiptScanCapped").and_then(|x| x.as_bool()),
        Some(false)
    );

    let dec_json = serde_json::json!({ token_a_hex.clone(): 6 }).to_string();
    std::env::set_var("BOING_DEX_TOKEN_DECIMALS_JSON", dec_json);
    let lt_dec = rpc_call(
        &mut app,
        "boing_listDexTokens",
        serde_json::json!([{ "limit": 50 }]),
    )
    .await;
    assert!(lt_dec.get("error").is_none(), "{lt_dec:?}");
    let tokens2 = lt_dec
        .get("result")
        .and_then(|r| r.get("tokens"))
        .and_then(|p| p.as_array())
        .expect("tokens2");
    let row_a = tokens2
        .iter()
        .find(|t| t.get("id").and_then(|x| x.as_str()) == Some(token_a_hex.as_str()))
        .expect("token a row");
    assert_eq!(row_a.get("decimals").and_then(|x| x.as_u64()), Some(6));
    assert_eq!(
        row_a.get("decimalsSource").and_then(|x| x.as_str()),
        Some("env")
    );

    let lp_dec = rpc_call(
        &mut app,
        "boing_listDexPools",
        serde_json::json!([{ "limit": 10 }]),
    )
    .await;
    assert!(lp_dec.get("error").is_none(), "{lp_dec:?}");
    let pools_dec = lp_dec
        .get("result")
        .and_then(|r| r.get("pools"))
        .and_then(|p| p.as_array())
        .expect("pools_dec");
    assert_eq!(
        pools_dec[0].get("tokenADecimals").and_then(|x| x.as_u64()),
        Some(6)
    );
    assert!(pools_dec[0]
        .get("tokenBDecimals")
        .expect("tokenBDecimals")
        .is_null());

    std::env::remove_var("BOING_DEX_TOKEN_DECIMALS_JSON");

    let gt = rpc_call(
        &mut app,
        "boing_getDexToken",
        serde_json::json!([{ "id": token_a_hex.clone() }]),
    )
    .await;
    assert!(gt.get("error").is_none(), "{gt:?}");
    let one = gt.get("result").expect("result");
    assert!(!one.is_null());
    assert_eq!(
        one.get("id").and_then(|x| x.as_str()),
        Some(token_a_hex.as_str())
    );
    assert_eq!(
        one.get("firstSeenHeight").and_then(|x| x.as_u64()),
        Some(register_block_height)
    );

    std::env::remove_var("BOING_CANONICAL_NATIVE_DEX_FACTORY");
    let lp2 = rpc_call(
        &mut app,
        "boing_listDexPools",
        serde_json::json!([{ "factory": factory_hex.clone(), "limit": 5 }]),
    )
    .await;
    assert!(lp2.get("error").is_none(), "{lp2:?}");
    let pools2 = lp2
        .get("result")
        .and_then(|r| r.get("pools"))
        .and_then(|p| p.as_array())
        .expect("pools2");
    assert_eq!(pools2.len(), 1);

    let lp_light = rpc_call(
        &mut app,
        "boing_listDexPools",
        serde_json::json!([{ "factory": factory_hex.clone(), "light": true, "limit": 5 }]),
    )
    .await;
    assert!(lp_light.get("error").is_none(), "{lp_light:?}");
    let p0 = &lp_light
        .get("result")
        .and_then(|r| r.get("pools"))
        .and_then(|x| x.as_array())
        .unwrap()[0];
    assert!(p0.get("createdAtHeight").unwrap().is_null());
}
