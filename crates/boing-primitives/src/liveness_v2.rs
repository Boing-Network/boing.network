//! Consensus v2 liveness evidence: a validator that led views which timed out.
//!
//! Under consensus v2 a [`TimeoutCert`] for `(height, view)` is a quorum of signed "we gave up on
//! this view" messages, and the view's leader is fixed by the validator set. So a timeout
//! certificate is signed proof that that view's leader did not get a block decided. A
//! [`crate::TransactionPayload::ReportLivenessV2`] carries [`LIVENESS_V2_REQUIRED_TIMEOUTS`] such
//! certificates for one leader within [`LIVENESS_V2_WINDOW_BLOCKS`]; execution re-derives every
//! leader and verifies every quorum against the block's validator set, burns
//! `boing_tokenomics::LIVENESS_V2_SLASH_BPS` (1%), and the node drops the validator from
//! the stake set for a jail period (decided 2026-12-12).
//!
//! Only views above 0 count (audit 2026-12-12). A view-0 leader proposes only when its own
//! mempool has something, so a view-0 timeout can be forced on an honest leader by flooding its
//! mempool or just by gossip lag. From view 1 on, a leader proposes even an empty block, so a
//! timeout there means it really did not show up.

use serde::{Deserialize, Serialize};

use crate::consensus_v2::TimeoutCert;
use crate::randomness::{dummy_vrf_output, leader_from_vrf};
use crate::types::AccountId;

/// Bincode / payload index for [`crate::TransactionPayload::ReportLivenessV2`] (append-only after
/// `MultisigApprove` = 48).
pub const REPORT_LIVENESS_V2_TX_INDEX: u32 = 49;
/// Timed-out views led by one validator that one report must prove.
pub const LIVENESS_V2_REQUIRED_TIMEOUTS: usize = 3;
/// Every certificate in a report lies within this many blocks of the report's block.
pub const LIVENESS_V2_WINDOW_BLOCKS: u64 = 1_000;

/// How the network picks a view-0 leader (must match the nodes' `--leader-election`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivenessLeaderRule {
    RoundRobin,
    Vrf,
}

/// Leader of `(height, view)` for a stake / static validator set without anchors: the same rule
/// as `boing_consensus::V2Membership::leader` when no anchors are active.
#[must_use]
pub fn v2_leader_without_anchors(
    validators: &[AccountId],
    rule: LivenessLeaderRule,
    height: u64,
    view: u64,
) -> Option<AccountId> {
    if validators.is_empty() {
        return None;
    }
    let n = validators.len();
    if view == 0 {
        return match rule {
            LivenessLeaderRule::RoundRobin => Some(validators[(height as usize) % n]),
            LivenessLeaderRule::Vrf => leader_from_vrf(validators, &dummy_vrf_output(height)),
        };
    }
    Some(validators[(height.wrapping_add(view) % n as u64) as usize])
}

/// [`LIVENESS_V2_REQUIRED_TIMEOUTS`] timeout certificates for views led by `offender`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivenessEvidenceV2 {
    pub offender: AccountId,
    /// Strictly ascending by `(height, view)`, all for one chain.
    pub certs: Vec<TimeoutCert>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LivenessV2Error {
    #[error("need exactly {need} timeout certificates, got {got}")]
    WrongCount { got: usize, need: usize },
    #[error("timeout certificates must be strictly ascending by (height, view)")]
    NotAscending,
    #[error("timeout certificates are for different chains")]
    MixedChains,
    #[error("timeout certificates span more than {LIVENESS_V2_WINDOW_BLOCKS} blocks")]
    WindowTooWide,
    #[error(
        "view-0 timeout certificates don't count (the leader may have had nothing to propose)"
    )]
    ViewZero,
}

impl LivenessEvidenceV2 {
    /// Structural checks only (count, order, one chain, window). Quorums and leaders need the
    /// validator set and are checked in execution.
    pub fn check_shape(&self) -> Result<(), LivenessV2Error> {
        if self.certs.len() != LIVENESS_V2_REQUIRED_TIMEOUTS {
            return Err(LivenessV2Error::WrongCount {
                got: self.certs.len(),
                need: LIVENESS_V2_REQUIRED_TIMEOUTS,
            });
        }
        if self.certs.iter().any(|c| c.view == 0) {
            return Err(LivenessV2Error::ViewZero);
        }
        let chain = self.certs[0].chain_id;
        for w in self.certs.windows(2) {
            if (w[0].height, w[0].view) >= (w[1].height, w[1].view) {
                return Err(LivenessV2Error::NotAscending);
            }
        }
        if self.certs.iter().any(|c| c.chain_id != chain) {
            return Err(LivenessV2Error::MixedChains);
        }
        if self.max_height() - self.min_height() >= LIVENESS_V2_WINDOW_BLOCKS {
            return Err(LivenessV2Error::WindowTooWide);
        }
        Ok(())
    }

    #[must_use]
    pub fn chain_id(&self) -> u64 {
        self.certs.first().map(|c| c.chain_id).unwrap_or(0)
    }

    #[must_use]
    pub fn min_height(&self) -> u64 {
        self.certs.first().map(|c| c.height).unwrap_or(0)
    }

    /// Highest certificate height: the slash record's height, and the floor for the next report
    /// against the same validator (certificates at or below it can't be reused).
    #[must_use]
    pub fn max_height(&self) -> u64 {
        self.certs.last().map(|c| c.height).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert(h: u64, v: u64) -> TimeoutCert {
        TimeoutCert {
            chain_id: 6913,
            height: h,
            view: v,
            timeouts: Vec::new(),
        }
    }

    #[test]
    fn shape_rules() {
        let ok = LivenessEvidenceV2 {
            offender: AccountId([1; 32]),
            certs: vec![cert(10, 1), cert(10, 3), cert(12, 1)],
        };
        assert_eq!(ok.check_shape(), Ok(()));
        assert_eq!(ok.max_height(), 12);
        let mut two = ok.clone();
        two.certs.pop();
        assert!(matches!(
            two.check_shape(),
            Err(LivenessV2Error::WrongCount { .. })
        ));
        let mut dup = ok.clone();
        dup.certs[1] = cert(10, 1);
        assert_eq!(dup.check_shape(), Err(LivenessV2Error::NotAscending));
        let mut wide = ok.clone();
        wide.certs[2] = cert(10 + LIVENESS_V2_WINDOW_BLOCKS, 1);
        assert_eq!(wide.check_shape(), Err(LivenessV2Error::WindowTooWide));
        let mut view0 = ok.clone();
        view0.certs[0] = cert(10, 0);
        assert_eq!(view0.check_shape(), Err(LivenessV2Error::ViewZero));
        let mut mixed = ok;
        mixed.certs[2].chain_id = 6914;
        assert_eq!(mixed.check_shape(), Err(LivenessV2Error::MixedChains));
    }

    #[test]
    fn leader_rule_matches_round_robin_and_view_rotation() {
        let set: Vec<AccountId> = (0..4u8).map(|i| AccountId([i; 32])).collect();
        let r = LivenessLeaderRule::RoundRobin;
        assert_eq!(v2_leader_without_anchors(&set, r, 5, 0), Some(set[1]));
        assert_eq!(v2_leader_without_anchors(&set, r, 5, 2), Some(set[3]));
        assert_eq!(v2_leader_without_anchors(&[], r, 5, 0), None);
    }

    #[test]
    fn payload_index_is_49() {
        let p = crate::TransactionPayload::ReportLivenessV2 {
            evidence: LivenessEvidenceV2 {
                offender: AccountId([1; 32]),
                certs: Vec::new(),
            },
        };
        let b = bincode::serialize(&p).unwrap();
        assert_eq!(&b[..4], &REPORT_LIVENESS_V2_TX_INDEX.to_le_bytes());
    }
}
