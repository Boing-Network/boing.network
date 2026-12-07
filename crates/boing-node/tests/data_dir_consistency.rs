//! Startup check: saved account state must match the saved chain tip.

use boing_node::node::BoingNode;
use boing_primitives::{
    AccessList, Account, AccountId, AccountState, SignedTransaction, Transaction,
    TransactionPayload,
};
use ed25519_dalek::SigningKey;
use std::path::PathBuf;

fn user_key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

/// Open (or reopen) a node on `dir`; a brand-new chain gets one funded account to send from.
fn open(dir: Option<&std::path::Path>) -> BoingNode {
    let mut node = BoingNode::with_data_dir(dir).unwrap();
    if node.chain.height() == 0 {
        node.state.insert(Account {
            id: AccountId(user_key().verifying_key().to_bytes()),
            state: AccountState {
                balance: 1_000_000 * boing_primitives::BASE_UNITS_PER_BOING,
                ..Default::default()
            },
        });
    }
    node
}

fn fresh_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("boing-consistency-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn state_file(dir: &std::path::Path) -> PathBuf {
    dir.join("state").join("accounts.bin")
}

/// Produce `n` blocks, each carrying one transfer, so every height has its own state root.
fn produce(node: &mut BoingNode, n: u64) {
    let key = user_key();
    let sender = AccountId(key.verifying_key().to_bytes());
    let to = AccountId([0xb0; 32]);
    for _ in 0..n {
        let before = node.chain.height();
        let nonce = node.state.get(&sender).expect("funded sender").nonce;
        let tx = Transaction {
            nonce,
            sender,
            payload: TransactionPayload::Transfer { to, amount: 1 },
            access_list: AccessList::new(vec![sender, to], vec![sender, to]),
        };
        node.submit_transaction(SignedTransaction::new(tx, &key))
            .expect("tx admitted");
        node.produce_block_if_ready().expect("block");
        assert_eq!(node.chain.height(), before + 1);
    }
}

#[test]
fn clean_restart_passes_the_check() {
    let dir = fresh_dir("clean");
    {
        let mut node = open(Some(&dir));
        // Fresh directory: nothing to compare yet.
        node.verify_saved_state_matches_chain_tip().unwrap();
        produce(&mut node, 3);
    }
    let mut node = open(Some(&dir));
    assert_eq!(node.chain.height(), 3);
    node.verify_saved_state_matches_chain_tip().unwrap();
    // And the reloaded node keeps producing blocks the check accepts.
    produce(&mut node, 1);
    drop(node);
    let mut node = open(Some(&dir));
    node.verify_saved_state_matches_chain_tip().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn state_behind_or_ahead_of_the_chain_is_refused_with_recovery_steps() {
    // Behind: the state file is from height 2, the chain is at 4 (interrupted save, or a second
    // process that overwrote the state file with its older copy).
    let dir = fresh_dir("behind");
    let (at_2, at_4);
    {
        let mut node = open(Some(&dir));
        produce(&mut node, 2);
        at_2 = std::fs::read(state_file(&dir)).unwrap();
        produce(&mut node, 2);
        at_4 = std::fs::read(state_file(&dir)).unwrap();
    }
    assert_ne!(
        at_2, at_4,
        "blocks must change state for this test to mean anything"
    );
    std::fs::write(state_file(&dir), &at_2).unwrap();
    let mut node = open(Some(&dir));
    assert_eq!(node.chain.height(), 4);
    let msg = node.verify_saved_state_matches_chain_tip().unwrap_err();
    assert!(msg.contains("inconsistent"), "{msg}");
    assert!(msg.contains("height 4"), "{msg}");
    assert!(msg.contains("two node processes"), "{msg}");
    assert!(msg.contains("snapshot"), "{msg}");
    drop(node);

    // Ahead: the reported failure. State from height 4 next to a chain saved at height 2.
    let ahead = fresh_dir("ahead");
    {
        let mut node = open(Some(&ahead));
        produce(&mut node, 2);
    }
    std::fs::write(state_file(&ahead), &at_4).unwrap();
    let mut node = open(Some(&ahead));
    assert_eq!(node.chain.height(), 2);
    assert!(node.verify_saved_state_matches_chain_tip().is_err());

    // Putting the matching state back makes the same directory start again.
    drop(node);
    std::fs::write(state_file(&ahead), &at_2).unwrap();
    let mut node = open(Some(&ahead));
    node.verify_saved_state_matches_chain_tip().unwrap();

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&ahead);
}

#[test]
fn a_node_without_a_data_dir_is_not_checked() {
    let mut node = open(None::<&std::path::Path>);
    produce(&mut node, 1);
    node.verify_saved_state_matches_chain_tip().unwrap();
}
