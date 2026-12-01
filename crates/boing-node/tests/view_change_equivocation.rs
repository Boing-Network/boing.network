//! Security review 2026-11 (finding C3, open): consensus votes sign only `(round, block_hash)`, not
//! the pacemaker view. After an ordinary proposal timeout, an honest validator that voted for the
//! abandoned view-0 block votes for the view-1 block at the same height, and those two signed votes
//! are valid `EquivocationEvidence`: the node even queues a `ReportEquivocation` against **itself**.
//! With equivocation slashing active (default from height 0 on new chains) any view change in a
//! multi-validator network slashes honest voters.
//!
//! **Fixed by consensus v2** (`BOING_CONSENSUS_V2_FROM`): v2 votes sign `(chain, height, view,
//! phase)` and a lock makes the re-vote safe; see `consensus_v2_node.rs`
//! (`revote_after_view_change_is_not_reported`). This test drives the **legacy** path, which keeps
//! the flaw below the v2 activation height (the public testnet until its scheduled switch), so it
//! stays ignored as a record. Run with `--ignored` to reproduce on the legacy path.

use boing_node::chain::ChainState;
use boing_node::node::BoingNode;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, SignedTransaction, Transaction,
    TransactionPayload,
};
use ed25519_dalek::SigningKey;
use std::time::Duration;

fn key(b: u8) -> SigningKey {
    SigningKey::from_bytes(&[b; 32])
}
fn idk(k: &SigningKey) -> AccountId {
    AccountId(k.verifying_key().to_bytes())
}

#[test]
#[ignore = "legacy consensus only (H1): fixed from the consensus v2 height; see module docs"]
fn honest_revote_after_view_change_is_not_equivocation() {
    let keys: Vec<SigningKey> = (1..=4).map(key).collect();
    let ids: Vec<AccountId> = keys.iter().map(idk).collect();
    let user = key(50);
    let genesis = ChainState::genesis(ids[0]);
    let mk = |i: usize| {
        let mut n = BoingNode::with_validators(ids.clone(), ids[i], Some(keys[i].clone()));
        n.chain = ChainState::from_genesis(genesis.clone());
        n.state = boing_state::StateStore::new();
        for id in ids.iter().copied().chain([idk(&user)]) {
            n.state.insert(Account {
                id,
                state: AccountState {
                    balance: 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING,
                    ..Default::default()
                },
            });
        }
        n.consensus.sync_round(1);
        n.proposal_timeout = Duration::from_millis(0);
        n
    };
    let mut nodes: Vec<BoingNode> = (0..4).map(mk).collect();
    let l0 = ids
        .iter()
        .position(|x| *x == nodes[0].consensus.leader(1))
        .unwrap();
    let tx = |nonce: u64| {
        SignedTransaction::new(
            Transaction {
                nonce,
                sender: idk(&user),
                payload: TransactionPayload::Transfer {
                    to: AccountId([9; 32]),
                    amount: 1,
                },
                access_list: AccessList::new(
                    vec![idk(&user), AccountId([9; 32])],
                    vec![idk(&user), AccountId([9; 32])],
                ),
            },
            &user,
        )
    };
    for n in nodes.iter_mut() {
        n.submit_transaction(tx(0)).unwrap();
    }
    // View 0: leader proposes A; voter v votes for A (votes don't reach quorum).
    assert!(nodes[l0].produce_block_if_ready().is_none());
    let a = nodes[l0].pending_commit.as_ref().unwrap().block.clone();
    let v = (0..4).find(|i| *i != l0).unwrap();
    assert_eq!(nodes[v].handle_network_block(&a).unwrap(), None);
    let mempool_before = nodes[v].mempool.len();
    // Timeout -> view change on v.
    std::thread::sleep(Duration::from_millis(5));
    nodes[v].tick_proposal_timeout();
    assert_eq!(nodes[v].consensus.view(), 1);
    // The view-1 leader proposes B at the same height.
    let l1 = ids
        .iter()
        .position(|x| *x == nodes[v].consensus.leader(1))
        .unwrap();
    let _ = nodes[l1].handle_network_block(&a);
    std::thread::sleep(Duration::from_millis(5));
    nodes[l1].tick_proposal_timeout();
    assert_eq!(nodes[l1].consensus.view(), 1);
    assert!(nodes[l1].produce_block_if_ready().is_none());
    let b = nodes[l1].pending_commit.as_ref().unwrap().block.clone();
    assert_ne!(a.hash(), b.hash());
    assert_eq!(nodes[v].handle_network_block(&b).unwrap(), None);
    assert!(
        !nodes[v].slashed_equivocations.contains_key(&(ids[v], 1)),
        "honest re-vote after a view change was treated as equivocation"
    );
    assert_eq!(
        nodes[v].mempool.len(),
        mempool_before,
        "no slash report queued"
    );
}
