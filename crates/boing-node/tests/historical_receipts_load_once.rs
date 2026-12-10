//! GHSA-6fpx-vjfx-7h9j: block-with-receipts RPC re-read the whole persisted receipt file once per
//! transaction for blocks whose receipts left the in-memory index. `receipts_in_block` must answer
//! the whole block from one read.

use std::fs;

use boing_node::{node::BoingNode, persistence::Persistence};
use boing_primitives::{
    AccessList, AccountId, Block, BlockHeader, ExecutionReceipt, Hash, Transaction,
    TransactionPayload,
};

const N: usize = 200;
const HEIGHT: u64 = 1;

#[test]
fn historical_block_receipts_come_from_one_file_read() {
    let dir = std::env::temp_dir().join(format!(
        "boing-receipts-once-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let node = BoingNode::with_data_dir(Some(&dir)).unwrap();
    let persistence = Persistence::new(&dir);
    let txs: Vec<Transaction> = (0..N)
        .map(|i| Transaction {
            nonce: i as u64,
            sender: AccountId([7; 32]),
            payload: TransactionPayload::Transfer {
                to: AccountId([8; 32]),
                amount: 1,
            },
            access_list: AccessList::default(),
        })
        .collect();
    let rows: Vec<ExecutionReceipt> = txs
        .iter()
        .enumerate()
        .map(|(i, tx)| ExecutionReceipt {
            tx_id: tx.id(),
            block_height: HEIGHT,
            tx_index: i as u32,
            success: true,
            gas_used: 21_000,
            return_data: vec![],
            logs: vec![],
            error: None,
        })
        .collect();
    persistence.save_receipts(HEIGHT, &rows).unwrap();
    assert!(node.receipts.is_empty());
    let block = Block {
        header: BlockHeader {
            parent_hash: Hash::ZERO,
            height: HEIGHT,
            timestamp: 0,
            proposer: AccountId([1; 32]),
            tx_root: Hash::ZERO,
            receipts_root: Hash::ZERO,
            state_root: Hash::ZERO,
            blobs_root: None,
        },
        transactions: txs,
        signatures: vec![],
        priority_tips: vec![],
        gas_limits: vec![],
    };
    let got = node.receipts_in_block(&block);
    assert_eq!(got.len(), N);
    for (i, r) in got.iter().enumerate() {
        let r = r.as_ref().expect("receipt from disk");
        assert_eq!(r.tx_index as usize, i);
        assert_eq!(r.tx_id, rows[i].tx_id);
    }
    // Same answers as the per-tx helper, so the RPC output is unchanged.
    for (i, tx) in block.transactions.iter().enumerate() {
        assert_eq!(node.receipt_in_block(HEIGHT, i, &tx.id()), got[i]);
    }
    let _ = fs::remove_dir_all(&dir);
}
