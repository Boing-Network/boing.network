//! Boing Consensus.
//!
//! * [`bft`] — **consensus v2** (`model: "locked_two_phase_bft"`): view-based two-phase BFT with
//!   locking, signed proposals, timeout certificates and commit certificates (security review
//!   2026-11). Used from the node's consensus v2 activation height.
//! * [`ConsensusEngine`] — the legacy **single-round quorum commit** path
//!   (`model: "single_round_quorum_commit"`): a wall-clock pacemaker with one round of quorum votes
//!   and no lock across views. It also owns the validator set, anchors and leader schedule that
//!   [`V2Membership`] snapshots for v2.

pub mod bft;
mod engine;

pub use bft::{Bft, BftMembership, BftOutput, BftReject, BftSafetyState};
pub use boing_primitives::{Block, BlockHeader, Hash};
pub use engine::{
    bft_quorum, ConsensusEngine, ConsensusError, LeaderElection, V2Membership, VRF_PROOF_LOOKAHEAD,
};
