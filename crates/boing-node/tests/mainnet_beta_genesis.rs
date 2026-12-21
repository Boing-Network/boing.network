//! Mainnet beta (chain 6914): a node started from the pinned genesis spec gets the locked
//! allocations in base units, commits the v12-only QA registry at height 0, and refuses to deploy
//! native CP pool templates v1–v11 while v12 still deploys. Blake3 is on from genesis, so the
//! hashed-key token templates (reference fungible v5, secured v3) deploy and run.

use boing_execution::{
    constant_product_pool_bytecode_v10, constant_product_pool_bytecode_v11,
    constant_product_pool_bytecode_v12, constant_product_pool_bytecode_v2,
    constant_product_pool_bytecode_v8,
};
use boing_node::mainnet_genesis::{self, MAINNET_GENESIS_JSON};
use boing_node::network_preset;
use boing_node::node::BoingNode;
use boing_primitives::{
    AccessList, AccountId, SignedTransaction, Transaction, TransactionPayload, BASE_UNITS_PER_BOING,
};
use ed25519_dalek::SigningKey;

const MAINNET: u64 = network_preset::BOING_MAINNET_CHAIN_ID;
/// Bug bounty reporter key in the test genesis.
fn reporter_key() -> SigningKey {
    SigningKey::from_bytes(&[0x33; 32])
}

fn reporter() -> AccountId {
    AccountId(reporter_key().verifying_key().to_bytes())
}

/// Committed genesis file with the ceremony placeholders filled: validator = `validator_key`,
/// treasury = `treasury_key`, the rest distinct throwaway ids.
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
            continue; // keyless reward pool, no ceremony key
        }
        let id = if a["label"] == "treasury" {
            treasury
        } else {
            AccountId([0x40 + i as u8; 32])
        };
        a["account"] = serde_json::Value::String(hex::encode(id.0));
    }
    for b in v["bounty_awards"].as_array_mut().unwrap() {
        b["recipient"] = serde_json::Value::String(hex::encode(reporter().0));
    }
    mainnet_genesis::parse_mainnet_genesis(&v.to_string()).unwrap()
}

fn deploy(
    node: &mut BoingNode,
    key: &SigningKey,
    nonce: u64,
    bytecode: Vec<u8>,
) -> Option<boing_primitives::ExecutionReceipt> {
    deploy_as(node, key, nonce, bytecode, "dapp")
}

fn deploy_as(
    node: &mut BoingNode,
    key: &SigningKey,
    nonce: u64,
    bytecode: Vec<u8>,
    purpose: &str,
) -> Option<boing_primitives::ExecutionReceipt> {
    let sender = AccountId(key.verifying_key().to_bytes());
    let tx = Transaction {
        nonce,
        sender,
        payload: TransactionPayload::ContractDeployWithPurpose {
            bytecode,
            purpose_category: purpose.into(),
            description_hash: None,
            create2_salt: None,
        },
        access_list: AccessList::default(),
    };
    let tx = Transaction {
        access_list: tx.suggested_parallel_access_list(),
        ..tx
    };
    let signed = SignedTransaction::new_for_chain(tx, key, MAINNET);
    let id = signed.tx.id();
    if let Err(e) = node.submit_transaction(signed) {
        eprintln!("admission refused: {e:?}");
        return None; // refused at admission
    }
    node.produce_block_if_ready().expect("block");
    node.receipts.get(&id).cloned()
}

#[test]
fn mainnet_beta_genesis_allocations_and_v12_only_pools() {
    // Own test binary: the node reads the tx signature policy's chain id from the process env.
    std::env::set_var("BOING_CHAIN_ID", MAINNET.to_string());
    let validator_key = SigningKey::from_bytes(&[0x11; 32]);
    let validator = AccountId(validator_key.verifying_key().to_bytes());
    let treasury_key = SigningKey::from_bytes(&[0x22; 32]);
    let treasury = AccountId(treasury_key.verifying_key().to_bytes());
    let g = finalized(validator, treasury);
    let preset = mainnet_genesis::mainnet_preset(&g);

    let mut node = BoingNode::with_validators(vec![validator], validator, Some(validator_key));
    // Same proposer as the node's own genesis block, so only the state is (re)written.
    network_preset::apply_preset(&mut node, &preset);

    // Locked BN-155 allocations, in base units, sum to the 1B genesis supply.
    assert_eq!(
        node.state.get(&treasury).unwrap().balance,
        190_000_000 * BASE_UNITS_PER_BOING
    );
    let escrow = boing_primitives::vesting_escrow_account();
    let total: u128 = g
        .allocations
        .iter()
        .map(|a| node.state.get(&a.account).unwrap().balance)
        .sum::<u128>()
        + node.state.get(&reporter()).unwrap().balance
        + node.state.get(&escrow).unwrap().balance;
    assert_eq!(
        total,
        boing_tokenomics::INITIAL_SUPPLY * BASE_UNITS_PER_BOING
    );

    assert!(
        node.state.get(&validator).is_none(),
        "validator holds no genesis allocation"
    );

    // Bug bounty awards are paid at height 0: Medium / Low in full, each High / Critical award as a
    // vesting schedule (ids from 1, in file order; #1 is GHSA-rvrw).
    assert_eq!(
        node.state.get(&reporter()).unwrap().balance,
        183_000 * BASE_UNITS_PER_BOING
    );
    let bounty = g
        .allocations
        .iter()
        .find(|a| a.label == mainnet_genesis::BUG_BOUNTY_LABEL)
        .unwrap();
    assert_eq!(
        node.state.get(&bounty.account).unwrap().balance,
        28_972_000 * BASE_UNITS_PER_BOING
    );
    assert_eq!(boing_execution::vesting_schedule_count(&node.state), 8);
    let s = boing_execution::read_vesting_schedule(&node.state, 1).expect("schedule 1");
    assert_eq!(s.beneficiary, reporter());
    assert_eq!(s.creator, bounty.account);
    assert_eq!(s.amount, 75_000 * BASE_UNITS_PER_BOING);
    assert_eq!(s.claimed, 0);
    assert_eq!(s.terms.period_count, 36);
    assert_eq!(
        node.state.get(&escrow).unwrap().balance,
        845_000 * BASE_UNITS_PER_BOING
    );
    // The Critical award (GHSA-87m2) is schedule #2, from the 2026-12-21 award date.
    let c = boing_execution::read_vesting_schedule(&node.state, 2).expect("schedule 2");
    assert_eq!(c.beneficiary, reporter());
    assert_eq!(c.amount, 300_000 * BASE_UNITS_PER_BOING);
    assert_eq!(c.terms.period_count, 36);
    assert_eq!(
        c.terms.first_unlock_time, 1_797_811_200,
        "2026-12-21 00:00 UTC"
    );

    // The reporter can claim the High award's unlocked steps on chain (the first unlocked on the
    // award date, which is already past).
    let tx = Transaction {
        nonce: 0,
        sender: reporter(),
        payload: TransactionPayload::VestingClaim { schedule_id: 1 },
        access_list: AccessList::default(),
    };
    let tx = Transaction {
        access_list: tx.suggested_parallel_access_list(),
        ..tx
    };
    let signed = SignedTransaction::new_for_chain(tx, &reporter_key(), MAINNET);
    let id = signed.tx.id();
    node.submit_transaction(signed).expect("claim admitted");
    node.produce_block_if_ready().expect("block");
    let r = node.receipts.get(&id).cloned().expect("claim receipt");
    assert!(r.success, "{r:?}");
    let s = boing_execution::read_vesting_schedule(&node.state, 1).unwrap();
    assert!(s.claimed >= 75_000 * BASE_UNITS_PER_BOING / 36, "{s:?}");

    // The beta QA registry is committed at genesis.
    let (reg, _) = boing_execution::canonical_qa_policy(&node.state);
    assert_eq!(
        reg.blocklist().len(),
        13,
        "v1–v11 pool templates and the v1 directory / create-and-seed blocklisted"
    );

    // v1–v11 cannot be deployed; v12 can.
    let mut nonce = 0;
    for (label, code) in [
        ("v2", constant_product_pool_bytecode_v2()),
        ("v8", constant_product_pool_bytecode_v8()),
        ("v10", constant_product_pool_bytecode_v10()),
        ("v11", constant_product_pool_bytecode_v11()),
    ] {
        match deploy(&mut node, &treasury_key, nonce, code) {
            None => {}
            Some(r) => {
                eprintln!("{label}: {r:?}");
                assert!(
                    !r.success,
                    "{label} pool must not deploy on mainnet beta: {r:?}"
                );
                nonce += 1;
            }
        }
    }
    let r = deploy(
        &mut node,
        &treasury_key,
        nonce,
        constant_product_pool_bytecode_v12(),
    )
    .expect("v12 admitted");
    assert!(r.success, "v12 pool deploys: {r:?}");
    nonce += 1;

    // Blake3 is on from genesis, so the fixed token templates deploy: reference fungible v5
    // (GHSA-rc7f-6m44-f4j9) and secured v3 (GHSA-2774-c9f3-w5xh). Without it the beta could only
    // deploy the XOR-keyed v2/v4 and secured v1/v2 templates.
    assert_eq!(preset.blake3_opcode_from, Some(0));
    let supply: u128 = 1_000_000;
    let v5 = boing_execution::reference_fungible_deploy_bytecode(5, &treasury, supply).unwrap();
    let token = boing_primitives::nonce_derived_contract_address(&treasury, nonce);
    let r = deploy_as(&mut node, &treasury_key, nonce, v5, "token").expect("v5 admitted");
    assert!(r.success, "fungible v5 deploys: {r:?}");
    nonce += 1;
    let mut want = [0u8; 32];
    want[16..].copy_from_slice(&supply.to_be_bytes());
    assert_eq!(
        node.state.get_contract_storage(
            &token,
            &boing_execution::ref_fungible_v5_balance_key(&treasury)
        ),
        want,
        "supply minted under the hashed balance key"
    );
    let r = deploy_as(
        &mut node,
        &treasury_key,
        nonce,
        boing_execution::reference_fungible_secured_pinned_default_deploy_bytecode_v3(),
        "token",
    )
    .expect("secured v3 admitted");
    assert!(r.success, "secured v3 deploys: {r:?}");

    // The staking reserve is the keyless reward pool. The hook ran in every block above, but the
    // team-run genesis validator is excluded, so nothing is tracked and nothing is paid.
    let pool = boing_tokenomics::staking_reward_pool_account();
    assert_eq!(
        node.state.get(&pool).unwrap().balance,
        500_000_000 * BASE_UNITS_PER_BOING
    );
    let st = boing_tokenomics::reward_pool_status(&node.state);
    assert!(st.started && st.total_blocks > 0, "{st:?}");
    assert!(
        st.validators.is_empty(),
        "team validator is excluded: {st:?}"
    );
}
