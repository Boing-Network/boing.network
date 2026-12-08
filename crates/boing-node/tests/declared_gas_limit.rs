//! Declared per-tx gas limit: signed into the tx, carried in the block, verified on import, and
//! used for the up-front VM fee check (so a contract call no longer needs the fee for the whole
//! network budget in its balance).
//! (Own test binary: it sets process env `BOING_CHAIN_ID`.)

use boing_execution::ExecutionHistory;
use boing_node::block_validation::BlockValidationError;
use boing_node::chain::ChainState;
use boing_node::mempool::MempoolError;
use boing_node::node::BoingNode;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, Block, SignedTransaction, Transaction,
    TransactionPayload, BASE_UNITS_PER_BOING as B,
};
use boing_tokenomics::NetworkFeePolicy;
use ed25519_dalek::SigningKey;

const CHAIN_ID: u64 = 6913;
const CONTRACT: AccountId = AccountId([0xC0; 32]);

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}
fn idk(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

fn history() -> ExecutionHistory {
    ExecutionHistory {
        chain_id: CHAIN_ID,
        vm_gas_upfront_from: Some(0),
        ..Default::default()
    }
}

fn net(user_balance: u128) -> (BoingNode, BoingNode, SigningKey) {
    std::env::set_var("BOING_CHAIN_ID", CHAIN_ID.to_string());
    let v = key(1);
    let vid = idk(&v);
    let user = key(10);
    let genesis = ChainState::genesis(vid);
    let mk = |local: AccountId, sk: Option<SigningKey>| {
        let mut n = BoingNode::with_validators(vec![vid], local, sk);
        n.chain = ChainState::from_genesis(genesis.clone());
        n.executor
            .set_fee_policy(NetworkFeePolicy::micro_fee_default());
        n.executor.set_execution_history(Some(history()));
        n.state = boing_state::StateStore::new();
        for (id, balance) in [(idk(&user), user_balance), (vid, 1_000 * B)] {
            n.state.insert(Account {
                id,
                state: AccountState {
                    balance,
                    ..Default::default()
                },
            });
        }
        n.state.insert(Account {
            id: CONTRACT,
            state: AccountState::default(),
        });
        n.state.set_contract_code(CONTRACT, vec![0x00]); // STOP
        n
    };
    (mk(vid, Some(v)), mk(AccountId([0x77; 32]), None), user)
}

fn call(sender: AccountId) -> Transaction {
    Transaction {
        nonce: 0,
        sender,
        payload: TransactionPayload::ContractCall {
            contract: CONTRACT,
            calldata: vec![],
        },
        access_list: AccessList::new(vec![sender, CONTRACT], vec![sender, CONTRACT]),
    }
}

/// 0.01 BOING: far below the 0.4 BOING a 40M-gas reserve needs, plenty for a 100k-gas limit.
const SMALL: u128 = B / 100;

#[test]
fn declared_limit_lets_a_small_balance_call_and_imports() {
    let (mut leader, mut follower, user) = net(SMALL);
    let signed =
        SignedTransaction::new_for_chain_full(call(idk(&user)), &user, CHAIN_ID, 0, 100_000);
    leader
        .submit_transaction(signed)
        .expect("admitted under its declared limit");
    leader.produce_block_if_ready().expect("block");
    let b = leader.chain.get_block_by_height(1).unwrap();
    assert_eq!(b.gas_limits, vec![100_000]);
    let enc = bincode::serialize(&b).unwrap();
    assert_eq!(Block::from_bincode(&enc).unwrap(), b);
    follower.import_network_block_catchup(&b).expect("imports");
    assert_eq!(follower.chain.latest_hash(), leader.chain.latest_hash());
    assert_eq!(follower.state.get(&idk(&user)).unwrap().nonce, 1);

    // Same balance, no declared limit: refused at submit (needs the 40M-gas reserve).
    let (leader, _, user) = net(SMALL);
    let signed = SignedTransaction::new_for_chain(call(idk(&user)), &user, CHAIN_ID);
    assert!(matches!(
        leader.submit_transaction(signed),
        Err(MempoolError::InsufficientFee { .. })
    ));
}

#[test]
fn tampered_gas_limit_breaks_the_signature() {
    let (mut leader, mut follower, user) = net(SMALL);
    let signed =
        SignedTransaction::new_for_chain_full(call(idk(&user)), &user, CHAIN_ID, 0, 100_000);
    leader.submit_transaction(signed).unwrap();
    leader.produce_block_if_ready().expect("block");
    let mut b = leader.chain.get_block_by_height(1).unwrap();
    b.gas_limits = vec![200_000];
    assert!(matches!(
        follower.import_network_block_catchup(&b),
        Err(BlockValidationError::InvalidTxSignature { index: 0, .. })
    ));
    // Dropping the limit (all-zero wire form) also breaks it.
    b.gas_limits = vec![];
    assert!(matches!(
        follower.import_network_block_catchup(&b),
        Err(BlockValidationError::InvalidTxSignature { index: 0, .. })
    ));
}

#[test]
fn gas_limit_is_refused_on_transfers_and_before_activation() {
    let (leader, _, user) = net(10 * B);
    let transfer = Transaction {
        nonce: 0,
        sender: idk(&user),
        payload: TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 1,
        },
        access_list: AccessList::default(),
    };
    let signed = SignedTransaction::new_for_chain_full(transfer, &user, CHAIN_ID, 0, 50_000);
    assert!(matches!(
        leader.submit_transaction(signed),
        Err(MempoolError::GasLimitInvalid(_))
    ));

    let (mut leader, _, user) = net(10 * B);
    leader
        .executor
        .set_execution_history(Some(ExecutionHistory {
            chain_id: CHAIN_ID,
            vm_gas_upfront_from: None,
            ..Default::default()
        }));
    let signed =
        SignedTransaction::new_for_chain_full(call(idk(&user)), &user, CHAIN_ID, 0, 100_000);
    assert!(matches!(
        leader.submit_transaction(signed),
        Err(MempoolError::GasLimitInvalid(_))
    ));
}

/// GHSA-xhjc-wwj3-r63g: a deploy declaring less than its fixed gas (e.g. `gas_limit = 1`) used to be
/// admitted and weigh ~nothing in the block builder. It is refused; the fixed gas itself is fine.
#[test]
fn gas_limit_below_the_fixed_deploy_gas_is_refused() {
    let deploy = |sender| Transaction {
        nonce: 0,
        sender,
        payload: TransactionPayload::ContractDeploy {
            bytecode: vec![0x00; 1024],
            create2_salt: None,
        },
        access_list: AccessList::new(vec![sender], vec![sender]),
    };
    let fixed = boing_execution::max_vm_gas_with(&deploy(AccountId([0; 32])).payload, 0).unwrap();
    for limit in [1, fixed - 1] {
        let (leader, _, user) = net(10 * B);
        let signed =
            SignedTransaction::new_for_chain_full(deploy(idk(&user)), &user, CHAIN_ID, 0, limit);
        let r = leader.submit_transaction(signed);
        assert!(
            matches!(r, Err(MempoolError::GasLimitInvalid(_))),
            "limit {limit}: {r:?}"
        );
    }
    let (leader, _, user) = net(10 * B);
    let signed =
        SignedTransaction::new_for_chain_full(deploy(idk(&user)), &user, CHAIN_ID, 0, fixed);
    let r = leader.submit_transaction(signed);
    assert!(r.is_ok(), "limit {fixed}: {r:?}");
}
