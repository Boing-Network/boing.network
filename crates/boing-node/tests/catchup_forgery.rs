//! Security review 2026-11: catch-up (block-sync) blocks are appended without a commit certificate,
//! and the header's `proposer` is not signed. Anyone who answers a sync request can therefore hand
//! a node a fabricated block "proposed" by the scheduled leader, as long as it executes. These tests
//! pin down what is and is not defended today:
//!
//! - a **follower** accepts such a block (residual risk: mitigated operationally by
//!   `BOING_SYNC_TRUSTED_PEERS`, fixed properly only by commit certificates);
//! - the **sole validator** of a single-validator network refuses a block in its own name that it
//!   never voted for, but still accepts its own committed blocks.

use boing_execution::BlockExecutor;
use boing_node::block_validation::BlockValidationError;
use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_primitives::{
    receipts_root, tx_root, AccessList, Account, AccountId, AccountState, Block, BlockHeader,
    SignedTransaction, Transaction, TransactionPayload,
};
use ed25519_dalek::SigningKey;

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}
fn idk(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

/// Sole validator (key 1), a follower, and a funded user (key 10, the "attacker" peer's own key).
fn net() -> (BoingNode, BoingNode, SigningKey) {
    let v = key(1);
    let vid = idk(&v);
    let user = key(10);
    let genesis = ChainState::genesis(vid);
    let mk = |local: AccountId, sk: Option<SigningKey>| {
        let mut n = BoingNode::with_validators(vec![vid], local, sk);
        n.chain = ChainState::from_genesis(genesis.clone());
        n.state = boing_state::StateStore::new();
        for id in [idk(&user), vid] {
            n.state.insert(Account {
                id,
                state: AccountState {
                    balance: 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING,
                    ..Default::default()
                },
            });
        }
        n
    };
    (mk(vid, Some(v)), mk(AccountId([0x77; 32]), None), user)
}

/// What a malicious sync peer can build: a valid, executable next block naming the scheduled
/// leader as proposer and containing only txs the peer chose (here: one signed by its own key).
fn forge_next_block(tip: &BoingNode, user: &SigningKey) -> Block {
    let height = tip.chain.height() + 1;
    let proposer = tip.consensus.leader(height);
    let timestamp = tip.chain.tip_timestamp().saturating_add(1);
    let tx = Transaction {
        nonce: 0,
        sender: idk(user),
        payload: TransactionPayload::Transfer {
            to: AccountId([0xbb; 32]),
            amount: 123,
        },
        access_list: AccessList::new(
            vec![idk(user), AccountId([0xbb; 32])],
            vec![idk(user), AccountId([0xbb; 32])],
        ),
    };
    let sig = SignedTransaction::new(tx.clone(), user).signature;
    let txs = vec![tx];
    let mut state = tip.state.snapshot();
    let (_g, receipts) = BlockExecutor::new()
        .execute_block(height, timestamp, &txs, &mut state, proposer)
        .unwrap();
    let reward = boing_tokenomics::block_emission_validators_in(
        height,
        boing_tokenomics::Denomination::BaseUnits,
    );
    if reward > 0 {
        state.get_mut(&proposer).unwrap().balance += reward;
    }
    state.apply_open_validator_block_hook(height, proposer);
    Block {
        header: BlockHeader {
            parent_hash: tip.chain.latest_hash(),
            height,
            timestamp,
            proposer,
            tx_root: tx_root(&txs),
            receipts_root: receipts_root(&receipts),
            state_root: state.state_root(),
            blobs_root: None,
        },
        transactions: txs,
        signatures: vec![sig],
        priority_tips: vec![],
        gas_limits: Vec::new(),
    }
}

#[test]
fn sole_validator_rejects_forged_block_in_its_name() {
    let (mut validator, _follower, user) = net();
    let forged = forge_next_block(&validator, &user);
    match validator.import_network_block_catchup(&forged) {
        Err(BlockValidationError::ForgedOwnProposal) => {}
        other => panic!("forged block must be refused, got {other:?}"),
    }
    assert_eq!(validator.chain.height(), 0);
}

#[test]
fn follower_still_accepts_forged_catchup_block_residual() {
    // Documents the residual risk: a follower has no way to tell this block was never committed.
    // Operators must pin sync with BOING_SYNC_TRUSTED_PEERS until blocks carry commit certificates.
    let (validator, mut follower, user) = net();
    let forged = forge_next_block(&validator, &user);
    assert!(follower.import_network_block_catchup(&forged).is_ok());
    assert_eq!(follower.chain.height(), 1);
}

#[test]
fn honest_sync_still_works_for_followers() {
    let (mut validator, mut follower, user) = net();
    let tx = Transaction {
        nonce: 0,
        sender: idk(&user),
        payload: TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 5,
        },
        access_list: AccessList::new(
            vec![idk(&user), AccountId([2; 32])],
            vec![idk(&user), AccountId([2; 32])],
        ),
    };
    validator
        .submit_transaction(SignedTransaction::new(tx, &user))
        .unwrap();
    validator.produce_block_if_ready().expect("block 1");
    let b1 = validator.chain.get_block_by_height(1).unwrap();
    follower.import_network_block_catchup(&b1).unwrap();
    assert_eq!(follower.chain.latest_hash(), validator.chain.latest_hash());
}
