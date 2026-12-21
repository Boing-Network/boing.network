//! Parallel transaction scheduler using declared access lists.
//!
//! Transactions with disjoint access lists execute in parallel.

use boing_primitives::Transaction;

/// Groups transactions into parallel batches based on access list conflicts.
pub struct TransactionScheduler;

impl TransactionScheduler {
    pub fn new() -> Self {
        Self
    }

    /// Schedule transactions into batches. Batches can run in parallel; within a batch, txs are sequential.
    pub fn schedule(&self, txs: &[Transaction]) -> Vec<Vec<usize>> {
        let mut batches: Vec<Vec<usize>> = vec![];
        let mut assigned = vec![false; txs.len()];

        for i in 0..txs.len() {
            if assigned[i] {
                continue;
            }
            let mut batch = vec![i];
            assigned[i] = true;

            for j in (i + 1)..txs.len() {
                if assigned[j] {
                    continue;
                }
                let conflicts = batch
                    .iter()
                    .any(|&k| txs[k].access_list.conflicts_with(&txs[j].access_list));
                if !conflicts {
                    batch.push(j);
                    assigned[j] = true;
                }
            }
            batches.push(batch);
        }
        batches
    }
}

impl TransactionScheduler {
    /// Like [`Self::schedule`], but order-preserving for conflicting txs (used under the strict
    /// nonce rule). Each tx touches its declared access list **plus its sender** (whose nonce and
    /// balance every tx writes). A tx joins the current batch only if it touches nothing that the
    /// batch touches and nothing that an earlier, still unplaced tx touches. So any two txs that
    /// share an account (in particular two txs of the same sender) execute in block order, and a
    /// sender's nonces are consumed exactly in the order the block lists them.
    pub fn schedule_in_order(&self, txs: &[Transaction]) -> Vec<Vec<usize>> {
        use boing_primitives::AccountId;
        use std::collections::HashSet;

        let touched: Vec<HashSet<AccountId>> = txs
            .iter()
            .map(|t| {
                let mut set: HashSet<AccountId> = t.access_list.all().copied().collect();
                set.insert(t.sender);
                set
            })
            .collect();
        let mut batches: Vec<Vec<usize>> = vec![];
        let mut assigned = vec![false; txs.len()];
        for i in 0..txs.len() {
            if assigned[i] {
                continue;
            }
            let mut batch = vec![i];
            assigned[i] = true;
            let mut in_batch: HashSet<AccountId> = touched[i].clone();
            let mut held_back: HashSet<AccountId> = HashSet::new();
            for j in (i + 1)..txs.len() {
                if assigned[j] {
                    continue;
                }
                let free = touched[j]
                    .iter()
                    .all(|a| !in_batch.contains(a) && !held_back.contains(a));
                if free {
                    batch.push(j);
                    assigned[j] = true;
                    in_batch.extend(touched[j].iter().copied());
                } else {
                    held_back.extend(touched[j].iter().copied());
                }
            }
            batches.push(batch);
        }
        batches
    }
}

impl Default for TransactionScheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{AccessList, AccountId, Transaction, TransactionPayload};

    fn tx_with_access(accounts: Vec<AccountId>) -> Transaction {
        Transaction {
            nonce: 0,
            sender: accounts[0],
            payload: TransactionPayload::Transfer {
                to: accounts.get(1).copied().unwrap_or(accounts[0]),
                amount: 1,
            },
            access_list: AccessList::new(accounts.clone(), accounts),
        }
    }

    /// Same-sender txs keep block order even when their access lists omit the sender, and a tx
    /// never jumps ahead of an earlier unplaced tx it shares an account with.
    #[test]
    fn schedule_in_order_keeps_conflicting_txs_in_block_order() {
        let s = TransactionScheduler::new();
        let a = AccountId::from_bytes([1u8; 32]);
        let c = AccountId::from_bytes([3u8; 32]);
        let x = AccountId::from_bytes([4u8; 32]);
        let mk = |sender: AccountId, nonce: u64, acc: Vec<AccountId>| Transaction {
            nonce,
            sender,
            payload: TransactionPayload::Transfer { to: x, amount: 1 },
            access_list: AccessList::new(acc.clone(), acc),
        };
        // C n0 {C,X}, A n5 {A,X}, A n6 {}, A n7 {}
        let txs = vec![
            mk(c, 0, vec![c, x]),
            mk(a, 5, vec![a, x]),
            mk(a, 6, vec![]),
            mk(a, 7, vec![]),
        ];
        let order: Vec<usize> = s.schedule_in_order(&txs).concat();
        assert_eq!(order, vec![0, 1, 2, 3]);
        // The legacy scheduler runs A's later txs before A n5 here (kept for old heights).
        let legacy: Vec<usize> = s.schedule(&txs).concat();
        assert_ne!(legacy, vec![0, 1, 2, 3]);
    }

    #[test]
    fn test_scheduler_independent_txs_in_same_batch() {
        let s = TransactionScheduler::new();
        let a = AccountId::from_bytes([1u8; 32]);
        let b = AccountId::from_bytes([2u8; 32]);
        let c = AccountId::from_bytes([3u8; 32]);
        let txs = vec![tx_with_access(vec![a, b]), tx_with_access(vec![c])];
        let batches = s.schedule(&txs);
        assert_eq!(batches.len(), 1, "Independent txs should be in one batch");
        assert_eq!(batches[0].len(), 2);
    }

    #[test]
    fn test_scheduler_conflicting_txs_separate_batches() {
        let s = TransactionScheduler::new();
        let a = AccountId::from_bytes([1u8; 32]);
        let b = AccountId::from_bytes([2u8; 32]);
        let txs = vec![tx_with_access(vec![a, b]), tx_with_access(vec![a])];
        let batches = s.schedule(&txs);
        assert_eq!(
            batches.len(),
            2,
            "Conflicting txs should be in separate batches"
        );
    }
}
