//! Mainnet beta (chain 6914): turning the DEX on (runbook §8) end to end on a node started from the
//! pinned genesis spec, with the mainnet QA registry and gas rails.
//!
//! The genesis `treasury` allocation is a ceremony Ed25519 key. `PROTOCOL_TREASURY` (where gas fees
//! go) is keyless, so a factory built with the default `native_dex_pool_factory_v2_bytecode()` can
//! never create a pool. The factory must be built for the key that will sign `create_pool`.

use boing_execution::{
    encode_approve_calldata, encode_create_pool_v2_calldata, encode_mint_first_calldata,
    encode_v8_add_liquidity_calldata, native_dex_directory_v2_bytecode,
    native_dex_pool_factory_v2_bytecode, native_dex_pool_factory_v2_bytecode_for,
    native_dex_v2_pool_address, reference_fungible_template_v4_bytecode,
    NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT, NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT,
};
use boing_node::mainnet_genesis::{self, MAINNET_GENESIS_JSON};
use boing_node::network_preset;
use boing_node::node::BoingNode;
use boing_primitives::{
    create2_contract_address, nonce_derived_contract_address, AccessList, AccountId, BatchCall,
    ExecutionReceipt, SignedTransaction, Transaction, TransactionPayload,
};
use ed25519_dalek::SigningKey;

const MAINNET: u64 = network_preset::BOING_MAINNET_CHAIN_ID;

/// Committed genesis file with the ceremony placeholders filled: validator and treasury from the
/// given keys, the rest distinct throwaway ids.
fn finalized(validator: AccountId, treasury: AccountId) -> mainnet_genesis::MainnetGenesis {
    let mut v: serde_json::Value = serde_json::from_str(MAINNET_GENESIS_JSON).unwrap();
    v["validator"] = serde_json::Value::String(hex::encode(validator.0));
    for (i, a) in v["allocations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        if a["label"] == mainnet_genesis::STAKING_RESERVE_LABEL {
            continue;
        }
        let id = if a["label"] == "treasury" {
            treasury
        } else {
            AccountId([0x40 + i as u8; 32])
        };
        a["account"] = serde_json::Value::String(hex::encode(id.0));
    }
    for b in v["bounty_awards"].as_array_mut().unwrap() {
        b["recipient"] = serde_json::Value::String(hex::encode([0xB0u8; 32]));
    }
    mainnet_genesis::parse_mainnet_genesis(&v.to_string()).unwrap()
}

struct Chain {
    node: BoingNode,
}

impl Chain {
    /// Sign, submit and produce one block. `Err` when admission refuses the tx.
    fn send(
        &mut self,
        key: &SigningKey,
        nonce: u64,
        payload: TransactionPayload,
        extra: &[AccountId],
    ) -> Result<ExecutionReceipt, String> {
        let sender = AccountId(key.verifying_key().to_bytes());
        let tx = Transaction {
            nonce,
            sender,
            payload,
            access_list: AccessList::default(),
        };
        let mut access_list = tx.suggested_parallel_access_list();
        for id in extra {
            if !access_list.write.contains(id) {
                access_list.write.push(*id);
            }
        }
        let tx = Transaction { access_list, ..tx };
        let signed = SignedTransaction::new_for_chain(tx, key, MAINNET);
        let id = signed.tx.id();
        self.node
            .submit_transaction(signed)
            .map_err(|e| format!("admission refused: {e:?}"))?;
        self.node.produce_block_if_ready().expect("block");
        Ok(self.node.receipts.get(&id).cloned().expect("receipt"))
    }

    fn deploy(
        &mut self,
        key: &SigningKey,
        nonce: u64,
        bytecode: Vec<u8>,
        purpose: &str,
        salt: Option<[u8; 32]>,
    ) -> Result<ExecutionReceipt, String> {
        self.send(
            key,
            nonce,
            TransactionPayload::ContractDeployWithPurpose {
                bytecode,
                purpose_category: purpose.into(),
                description_hash: None,
                create2_salt: salt,
            },
            &[],
        )
    }

    fn call(
        &mut self,
        key: &SigningKey,
        nonce: u64,
        contract: AccountId,
        calldata: Vec<u8>,
        extra: &[AccountId],
    ) -> Result<ExecutionReceipt, String> {
        self.send(
            key,
            nonce,
            TransactionPayload::ContractCall { contract, calldata },
            extra,
        )
    }
}

fn ok(label: &str, r: Result<ExecutionReceipt, String>) -> ExecutionReceipt {
    let r = r.unwrap_or_else(|e| panic!("{label}: {e}"));
    assert!(r.success, "{label} failed: {r:?}");
    r
}

/// The §8 batch for one pair: approve the predicted pool on both tokens, `create_pool`, seed.
#[allow(clippy::too_many_arguments)]
fn create_pool_batch(
    chain: &mut Chain,
    key: &SigningKey,
    nonce: u64,
    factory: AccountId,
    directory: AccountId,
    a: AccountId,
    b: AccountId,
    amount_a: u128,
    amount_b: u128,
) -> (AccountId, Result<ExecutionReceipt, String>) {
    let pool = native_dex_v2_pool_address(&factory, &a, &b);
    let calls = vec![
        BatchCall::ContractCall {
            contract: a,
            calldata: encode_approve_calldata(&pool, amount_a),
        },
        BatchCall::ContractCall {
            contract: b,
            calldata: encode_approve_calldata(&pool, amount_b),
        },
        BatchCall::ContractCall {
            contract: factory,
            calldata: encode_create_pool_v2_calldata(&a, &b, &directory),
        },
        BatchCall::ContractCall {
            contract: pool,
            calldata: encode_v8_add_liquidity_calldata(amount_a, amount_b, 1, 0),
        },
    ];
    let r = chain.send(
        key,
        nonce,
        TransactionPayload::Batch { calls },
        &[pool, directory, factory, a, b],
    );
    (pool, r)
}

#[test]
fn treasury_turns_the_dex_on_with_a_factory_built_for_its_key() {
    std::env::set_var("BOING_CHAIN_ID", MAINNET.to_string());
    let validator_key = SigningKey::from_bytes(&[0x11; 32]);
    let validator = AccountId(validator_key.verifying_key().to_bytes());
    let treasury_key = SigningKey::from_bytes(&[0x22; 32]);
    let treasury = AccountId(treasury_key.verifying_key().to_bytes());
    let issuer_key = SigningKey::from_bytes(&[0x33; 32]);
    let issuer = AccountId(issuer_key.verifying_key().to_bytes());
    let g = finalized(validator, treasury);
    let preset = mainnet_genesis::mainnet_preset(&g);
    let mut node = BoingNode::with_validators(vec![validator], validator, Some(validator_key));
    network_preset::apply_preset(&mut node, &preset);
    let mut chain = Chain { node };
    let mut tn = 0u64; // treasury nonce

    // Fund a second account that plays a token issuer / ordinary user.
    ok(
        "fund issuer",
        chain.send(
            &treasury_key,
            tn,
            TransactionPayload::Transfer {
                to: issuer,
                amount: 1_000 * boing_primitives::BASE_UNITS_PER_BOING,
            },
            &[],
        ),
    );
    tn += 1;

    // Two reference v4 tokens, minted to the treasury (it seeds the pools).
    let mut tokens = Vec::new();
    for _ in 0..3 {
        let t = nonce_derived_contract_address(&treasury, tn);
        ok(
            "token deploy",
            chain.deploy(
                &treasury_key,
                tn,
                reference_fungible_template_v4_bytecode(),
                "token",
                None,
            ),
        );
        tn += 1;
        ok(
            "mint",
            chain.call(
                &treasury_key,
                tn,
                t,
                encode_mint_first_calldata(&treasury, 1_000_000),
                &[],
            ),
        );
        tn += 1;
        tokens.push(t);
    }
    let (ta, tb, tc) = (tokens[0], tokens[1], tokens[2]);

    // §8 step 1: factory built for the treasury key, then the directory for that factory.
    let factory_code = native_dex_pool_factory_v2_bytecode_for(&treasury);
    let factory = create2_contract_address(
        &treasury,
        &NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT,
        &factory_code,
    );
    ok(
        "factory deploy",
        chain.deploy(
            &treasury_key,
            tn,
            factory_code,
            "dapp",
            Some(NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT),
        ),
    );
    tn += 1;
    let dir_code = native_dex_directory_v2_bytecode(&factory);
    let directory =
        create2_contract_address(&treasury, &NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT, &dir_code);
    ok(
        "directory deploy",
        chain.deploy(
            &treasury_key,
            tn,
            dir_code,
            "dapp",
            Some(NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT),
        ),
    );
    tn += 1;
    assert!(chain.node.state.get_contract_code(&factory).is_some());
    assert!(chain.node.state.get_contract_code(&directory).is_some());

    // §8 step 2: one batch per pair, from the treasury.
    let (pool, r) = create_pool_batch(
        &mut chain,
        &treasury_key,
        tn,
        factory,
        directory,
        ta,
        tb,
        10_000,
        40_000,
    );
    tn += 1;
    ok("treasury create_pool batch", r);
    assert_eq!(
        chain
            .node
            .state
            .get_contract_code(&pool)
            .map(|c| c.to_vec()),
        Some(boing_execution::constant_product_pool_bytecode_v12())
    );
    let count = chain
        .node
        .state
        .get_contract_storage(&directory, &boing_execution::native_dex_factory_count_key());
    assert_eq!(count[31], 1, "pair registered in the v2 directory");

    // Anyone else is refused, even with tokens and approvals of their own.
    ok(
        "give issuer tokens",
        chain.call(
            &treasury_key,
            tn,
            tc,
            boing_execution::encode_transfer_calldata(&issuer, 5_000),
            &[issuer],
        ),
    );
    tn += 1;
    ok(
        "give issuer tokens",
        chain.call(
            &treasury_key,
            tn,
            ta,
            boing_execution::encode_transfer_calldata(&issuer, 5_000),
            &[issuer],
        ),
    );
    tn += 1;
    let (other_pool, r) = create_pool_batch(
        &mut chain,
        &issuer_key,
        0,
        factory,
        directory,
        ta,
        tc,
        1_000,
        1_000,
    );
    let r = r.expect("admitted; it fails in execution");
    assert!(!r.success, "non-treasury create_pool must fail: {r:?}");
    assert!(chain.node.state.get_contract_code(&other_pool).is_none());

    // The default factory bakes the keyless PROTOCOL_TREASURY: deployable, but useless, because
    // no key can sign as that account. This is why §8 builds the factory for the treasury key.
    let dead_code = native_dex_pool_factory_v2_bytecode();
    let dead_salt = [0x5a; 32];
    let dead = create2_contract_address(&treasury, &dead_salt, &dead_code);
    ok(
        "default factory deploy",
        chain.deploy(&treasury_key, tn, dead_code, "dapp", Some(dead_salt)),
    );
    tn += 1;
    let dead_dir_code = native_dex_directory_v2_bytecode(&dead);
    let dead_dir = create2_contract_address(&treasury, &[0x5b; 32], &dead_dir_code);
    ok(
        "default directory deploy",
        chain.deploy(&treasury_key, tn, dead_dir_code, "dapp", Some([0x5b; 32])),
    );
    tn += 1;
    let (dead_pool, r) = create_pool_batch(
        &mut chain,
        &treasury_key,
        tn,
        dead,
        dead_dir,
        tb,
        tc,
        100,
        100,
    );
    let r = r.expect("admitted; it fails in execution");
    assert!(
        !r.success,
        "the treasury key cannot use a PROTOCOL_TREASURY factory: {r:?}"
    );
    assert!(chain.node.state.get_contract_code(&dead_pool).is_none());
}
