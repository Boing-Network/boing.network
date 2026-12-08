//! On-chain pending QA pool items (Unsure deploys waiting for public votes).

use std::collections::{BTreeMap, BTreeSet};

use boing_primitives::{hasher, AccountId, Hash, QaPoolVoteKind, Transaction};
use serde::{Deserialize, Serialize};

/// One Unsure deploy registered in state until Allow (contract created) or Reject (dropped).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QaPendingRecord {
    pub deployer: AccountId,
    pub deploy_nonce: u64,
    pub tx: Transaction,
    pub votes: BTreeMap<AccountId, QaPoolVoteKind>,
    pub rewarded: BTreeSet<AccountId>,
    pub entered_height: u64,
    /// Block timestamp (unix seconds) of the block that registered the deploy. Set only for
    /// deploys registered once the QA v2 rules are active; they expire by time
    /// (`review_window_secs`). `None`: registered earlier, expires by height
    /// (`review_window_blocks`).
    pub entered_timestamp: Option<u64>,
}

/// Pre-QA-v2 layout of [`QaPendingRecord`] (no `entered_timestamp`). Its bincode is what records
/// without a timestamp commit to and what `qa_pending.bin` holds, so existing state roots and
/// files are unchanged.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LegacyQaPendingRecord {
    pub deployer: AccountId,
    pub deploy_nonce: u64,
    pub tx: Transaction,
    pub votes: BTreeMap<AccountId, QaPoolVoteKind>,
    pub rewarded: BTreeSet<AccountId>,
    pub entered_height: u64,
}

impl From<LegacyQaPendingRecord> for QaPendingRecord {
    fn from(r: LegacyQaPendingRecord) -> Self {
        Self {
            deployer: r.deployer,
            deploy_nonce: r.deploy_nonce,
            tx: r.tx,
            votes: r.votes,
            rewarded: r.rewarded,
            entered_height: r.entered_height,
            entered_timestamp: None,
        }
    }
}

impl From<&QaPendingRecord> for LegacyQaPendingRecord {
    fn from(r: &QaPendingRecord) -> Self {
        r.legacy_view()
    }
}

impl QaPendingRecord {
    pub fn new(tx: Transaction, entered_height: u64) -> Self {
        Self {
            deployer: tx.sender,
            deploy_nonce: tx.nonce,
            tx,
            votes: BTreeMap::new(),
            rewarded: BTreeSet::new(),
            entered_height,
            entered_timestamp: None,
        }
    }

    /// Same record, registered at block timestamp `ts` (QA v2: expires by time).
    pub fn with_entered_timestamp(mut self, ts: u64) -> Self {
        self.entered_timestamp = Some(ts);
        self
    }

    fn legacy_view(&self) -> LegacyQaPendingRecord {
        LegacyQaPendingRecord {
            deployer: self.deployer,
            deploy_nonce: self.deploy_nonce,
            tx: self.tx.clone(),
            votes: self.votes.clone(),
            rewarded: self.rewarded.clone(),
            entered_height: self.entered_height,
        }
    }

    /// Whether the record has expired at (`height`, `timestamp`): by time when it carries an
    /// entry timestamp (`window_secs`), else by height (`window_blocks`). A window of 0 never
    /// expires.
    pub fn expired_at(
        &self,
        height: u64,
        timestamp: u64,
        window_blocks: u64,
        window_secs: u64,
    ) -> bool {
        match self.entered_timestamp {
            Some(t) => window_secs != 0 && t.saturating_add(window_secs) <= timestamp,
            None => {
                window_blocks != 0 && self.entered_height.saturating_add(window_blocks) <= height
            }
        }
    }

    pub fn commitment_hash(&self) -> Hash {
        // Records without a timestamp commit to the pre-v2 layout under the v1 domain, so state
        // roots of chains that never ran QA v2 do not change.
        let (domain, bytes): (&[u8], Vec<u8>) = match self.entered_timestamp {
            None => (
                b"boing.qa_pending.v1",
                bincode::serialize(&self.legacy_view()).expect("registry serialize for commitment"),
            ),
            Some(_) => (
                b"boing.qa_pending.v2",
                bincode::serialize(self).expect("registry serialize for commitment"),
            ),
        };
        let mut h = hasher();
        h.update(domain);
        h.update(&bytes);
        let mut out = [0u8; 32];
        out.copy_from_slice(h.finalize().as_bytes());
        Hash(out)
    }

    /// SMT leaf key: domain-separated so it cannot collide with account ids.
    pub fn smt_key(subject: &Hash) -> [u8; 32] {
        let mut h = hasher();
        h.update(b"boing.qa_pending.key.v1");
        h.update(&subject.0);
        let mut out = [0u8; 32];
        out.copy_from_slice(h.finalize().as_bytes());
        out
    }
}

/// Counted Allow/Reject (and optional Abstain) voters that have not yet been paid.
pub fn unpaid_counted_voters(record: &QaPendingRecord, pay_abstain: bool) -> Vec<AccountId> {
    record
        .votes
        .iter()
        .filter(|(id, kind)| {
            if record.rewarded.contains(id) {
                return false;
            }
            match kind {
                QaPoolVoteKind::Allow | QaPoolVoteKind::Reject => true,
                QaPoolVoteKind::Abstain => pay_abstain,
            }
        })
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{AccessList, TransactionPayload};

    fn rec() -> QaPendingRecord {
        QaPendingRecord::new(
            Transaction {
                nonce: 3,
                sender: AccountId([1; 32]),
                payload: TransactionPayload::Transfer {
                    to: AccountId([2; 32]),
                    amount: 1,
                },
                access_list: AccessList::default(),
            },
            100,
        )
    }

    #[test]
    fn record_without_timestamp_commits_to_pre_v2_bytes() {
        let r = rec();
        let legacy = bincode::serialize(&r.legacy_view()).unwrap();
        let mut h = hasher();
        h.update(b"boing.qa_pending.v1");
        h.update(&legacy);
        assert_eq!(r.commitment_hash().0, *h.finalize().as_bytes());
        // Legacy bytes decode back to an identical record.
        let back: QaPendingRecord = bincode::deserialize::<LegacyQaPendingRecord>(&legacy)
            .unwrap()
            .into();
        assert_eq!(back.commitment_hash(), r.commitment_hash());
        assert_ne!(
            r.clone().with_entered_timestamp(5).commitment_hash(),
            r.commitment_hash()
        );
    }

    #[test]
    fn expiry_by_time_with_timestamp_else_by_height() {
        let by_height = rec();
        assert!(!by_height.expired_at(399, u64::MAX, 300, 60));
        assert!(by_height.expired_at(400, 0, 300, 60));
        let by_time = rec().with_entered_timestamp(1_000);
        assert!(!by_time.expired_at(u64::MAX, 1_059, 300, 60));
        assert!(by_time.expired_at(0, 1_060, 300, 60));
        // A zero window never expires.
        assert!(!by_time.expired_at(0, u64::MAX, 300, 0));
        assert!(!by_height.expired_at(u64::MAX, 0, 0, 60));
    }
}
