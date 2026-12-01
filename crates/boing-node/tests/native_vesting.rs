//! Native vesting through a node: mempool admission, block production, follower import (same
//! state), claims and the activation gate.
//! (Own test binary: it sets process env `BOING_CHAIN_ID`.)

use boing_execution::ExecutionHistory;
use boing_node::chain::ChainState;
use boing_node::mempool::MempoolError;
use boing_node::node::BoingNode;
use boing_primitives::{
    vesting_escrow_account, Account, AccountId, AccountState, SignedTransaction, Transaction,
    TransactionPayload, BASE_UNITS_PER_BOING as B,
};
use boing_tokenomics::NetworkFeePolicy;
use ed25519_dalek::SigningKey;

const CHAIN_ID: u64 = 6913;
const YEAR: u64 = 31_556_952;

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

fn net(vesting_from: Option<u64>) -> (BoingNode, BoingNode) {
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
            vesting_from,
            ..Default::default()
        }));
        n.state = boing_state::StateStore::new();
        for (id, balance) in [
            (idk(&key(10)), 1_000 * B),
            (idk(&key(11)), B),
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
fn create_claim_and_follower_agree() {
    let (mut leader, mut follower) = net(Some(0));
    let funder = key(10);
    let hunter = key(11);
    // Two steps: the first already unlocked, the second a year away.
    let create = TransactionPayload::VestingCreate {
        beneficiary: idk(&hunter),
        amount: 100 * B,
        first_unlock_time: now() - 60,
        period_secs: YEAR,
        period_count: 2,
    };
    leader
        .submit_transaction(signed(&funder, 0, create))
        .expect("create admitted");
    produce_and_sync(&mut leader, &mut follower);
    for n in [&leader, &follower] {
        assert_eq!(
            n.state.get(&vesting_escrow_account()).unwrap().balance,
            100 * B
        );
        let s = boing_execution::read_vesting_schedule(&n.state, 1).expect("schedule 1");
        assert_eq!((s.beneficiary, s.creator), (idk(&hunter), idk(&funder)));
    }

    // Only the beneficiary may claim: refused at submit.
    let err = leader
        .submit_transaction(signed(
            &funder,
            1,
            TransactionPayload::VestingClaim { schedule_id: 1 },
        ))
        .unwrap_err();
    assert!(
        matches!(err, MempoolError::VestingRejected(ref m) if m.contains("beneficiary")),
        "{err}"
    );

    let before = leader.state.get(&idk(&hunter)).unwrap().balance;
    leader
        .submit_transaction(signed(
            &hunter,
            0,
            TransactionPayload::VestingClaim { schedule_id: 1 },
        ))
        .expect("claim admitted");
    produce_and_sync(&mut leader, &mut follower);
    let after = leader.state.get(&idk(&hunter)).unwrap().balance;
    assert!(
        after > before + 49 * B && after <= before + 50 * B,
        "half minus fee"
    );
    assert_eq!(
        leader.state.get(&vesting_escrow_account()).unwrap().balance,
        50 * B
    );
    assert_eq!(
        follower.state.get(&idk(&hunter)).unwrap().balance,
        after,
        "follower executed the same claim"
    );

    // The second step is a year away: refused at submit.
    let err = leader
        .submit_transaction(signed(
            &hunter,
            1,
            TransactionPayload::VestingClaim { schedule_id: 1 },
        ))
        .unwrap_err();
    assert!(
        matches!(err, MempoolError::VestingRejected(ref m) if m.contains("nothing to claim yet")),
        "{err}"
    );
}

#[test]
fn refused_before_activation() {
    let (leader, _) = net(None);
    let create = TransactionPayload::VestingCreate {
        beneficiary: idk(&key(11)),
        amount: 10 * B,
        first_unlock_time: now(),
        period_secs: YEAR,
        period_count: 2,
    };
    let err = leader
        .submit_transaction(signed(&key(10), 0, create))
        .unwrap_err();
    assert!(
        matches!(err, MempoolError::VestingRejected(ref m) if m.contains("not active")),
        "{err}"
    );
}
