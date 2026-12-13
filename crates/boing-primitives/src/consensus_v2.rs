//! Consensus v2 wire types: two-phase (prepare / commit) votes bound to the pacemaker **view**,
//! quorum certificates, timeout certificates, signed proposals and v2 equivocation evidence.
//!
//! Replaces the single-phase `(round, block_hash)` [`crate::ConsensusVote`] from the v2 activation
//! height (security review 2026-11, findings C1 / C2 / H1 / H3):
//!
//! - every signature covers `chain_id`, `height`, `view` and a message kind, so an honest vote in a
//!   later view is **not** equivocation and a signature never replays across chains or phases;
//! - a block commits only on a quorum of **commit** votes, cast after a quorum of **prepare** votes
//!   (a [`QuorumCert`]) locks the block; the commit certificate travels with the block on sync;
//! - a proposal is signed by its proposer and, after a view change, carries the [`TimeoutCert`]
//!   that justifies it (and forces re-proposal of the highest locked block).
//!
//! Membership (which signers count, and the quorum size) is supplied by the caller: these types
//! only check signatures and structure.

use std::collections::BTreeSet;

use ed25519_dalek::{Signature as Ed25519Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::hash::{hasher, Hash};
use crate::signature::Signature;
use crate::types::{AccountId, Block};

/// Domain prefix of every consensus v2 signature (BLAKE3 input).
pub const CONSENSUS_V2_DOMAIN: &[u8] = b"boing.consensus.v2\0";

/// Bincode / payload index for [`crate::TransactionPayload::ReportEquivocationV2`].
pub const REPORT_EQUIVOCATION_V2_TX_INDEX: u32 = 43;

/// Upper bound on signatures in one certificate (bounds decode / verify cost of hostile input).
pub const MAX_CERT_SIGNATURES: usize = 1024;

/// Vote phase. A block is locked by a prepare quorum and committed by a commit quorum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum VotePhase {
    Prepare,
    Commit,
}

impl VotePhase {
    fn tag(self) -> u8 {
        match self {
            VotePhase::Prepare => 1,
            VotePhase::Commit => 2,
        }
    }
}

const KIND_VOTE: u8 = 1;
const KIND_TIMEOUT: u8 = 2;
const KIND_PROPOSAL: u8 = 3;

/// Errors from consensus v2 message verification.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConsensusV2Error {
    #[error("invalid public key")]
    InvalidPublicKey,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("certificate fields disagree")]
    Inconsistent,
    #[error("duplicate signer in certificate")]
    DuplicateSigner,
    #[error("signer not counted toward quorum")]
    NotCounted,
    #[error("certificate has {got} counted signatures, quorum is {need}")]
    BelowQuorum { got: usize, need: usize },
    #[error("certificate too large")]
    TooLarge,
    #[error("wrong vote phase")]
    WrongPhase,
    #[error("votes do not conflict")]
    NoConflict,
}

fn verify_sig(who: &AccountId, msg: &[u8; 32], sig: &Signature) -> Result<(), ConsensusV2Error> {
    let pk = VerifyingKey::from_bytes(&who.0).map_err(|_| ConsensusV2Error::InvalidPublicKey)?;
    pk.verify_strict(msg, &Ed25519Signature::from_bytes(&sig.0))
        .map_err(|_| ConsensusV2Error::InvalidSignature)
}

/// Digest signed by a v2 vote.
pub fn vote_v2_signable_hash(
    chain_id: u64,
    height: u64,
    view: u64,
    phase: VotePhase,
    block_hash: &Hash,
) -> [u8; 32] {
    let mut h = hasher();
    h.update(CONSENSUS_V2_DOMAIN);
    h.update(&[KIND_VOTE, phase.tag()]);
    h.update(&chain_id.to_le_bytes());
    h.update(&height.to_le_bytes());
    h.update(&view.to_le_bytes());
    h.update(&block_hash.0);
    *h.finalize().as_bytes()
}

/// One validator's signed prepare or commit vote for `block_hash` at `(height, view)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoteV2 {
    pub chain_id: u64,
    pub height: u64,
    pub view: u64,
    pub phase: VotePhase,
    pub block_hash: Hash,
    pub validator: AccountId,
    pub signature: Signature,
}

impl VoteV2 {
    pub fn sign(
        chain_id: u64,
        height: u64,
        view: u64,
        phase: VotePhase,
        block_hash: Hash,
        key: &SigningKey,
    ) -> Self {
        let msg = vote_v2_signable_hash(chain_id, height, view, phase, &block_hash);
        Self {
            chain_id,
            height,
            view,
            phase,
            block_hash,
            validator: AccountId(key.verifying_key().to_bytes()),
            signature: Signature(key.sign(&msg).to_bytes()),
        }
    }

    pub fn verify(&self) -> Result<(), ConsensusV2Error> {
        let msg = vote_v2_signable_hash(
            self.chain_id,
            self.height,
            self.view,
            self.phase,
            &self.block_hash,
        );
        verify_sig(&self.validator, &msg, &self.signature)
    }
}

/// A quorum of same-phase votes for one block at one `(height, view)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuorumCert {
    pub chain_id: u64,
    pub height: u64,
    pub view: u64,
    pub phase: VotePhase,
    pub block_hash: Hash,
    /// `(signer, signature)` pairs, sorted by signer.
    pub signatures: Vec<(AccountId, Signature)>,
}

impl QuorumCert {
    /// Assemble a certificate from votes (callers pass votes that already agree; checked here).
    pub fn from_votes<'a>(
        votes: impl IntoIterator<Item = &'a VoteV2>,
    ) -> Result<Self, ConsensusV2Error> {
        let mut it = votes.into_iter().peekable();
        let first = it.peek().ok_or(ConsensusV2Error::Inconsistent)?;
        let mut qc = QuorumCert {
            chain_id: first.chain_id,
            height: first.height,
            view: first.view,
            phase: first.phase,
            block_hash: first.block_hash,
            signatures: Vec::new(),
        };
        for v in it {
            if v.chain_id != qc.chain_id
                || v.height != qc.height
                || v.view != qc.view
                || v.phase != qc.phase
                || v.block_hash != qc.block_hash
            {
                return Err(ConsensusV2Error::Inconsistent);
            }
            qc.signatures.push((v.validator, v.signature));
        }
        qc.signatures.sort_by(|a, b| a.0.cmp(&b.0));
        qc.signatures.dedup_by(|a, b| a.0 == b.0);
        Ok(qc)
    }

    /// Check every signature, reject duplicates, and require at least `quorum` signers that
    /// `counts` accepts. Signers that do not count are allowed (non-anchor voters) but ignored.
    pub fn verify(
        &self,
        quorum: usize,
        counts: impl Fn(&AccountId) -> bool,
    ) -> Result<(), ConsensusV2Error> {
        if self.signatures.len() > MAX_CERT_SIGNATURES {
            return Err(ConsensusV2Error::TooLarge);
        }
        let msg = vote_v2_signable_hash(
            self.chain_id,
            self.height,
            self.view,
            self.phase,
            &self.block_hash,
        );
        let mut seen = BTreeSet::new();
        let mut counted = 0usize;
        for (who, sig) in &self.signatures {
            if !seen.insert(*who) {
                return Err(ConsensusV2Error::DuplicateSigner);
            }
            if !counts(who) {
                continue;
            }
            verify_sig(who, &msg, sig)?;
            counted += 1;
        }
        if counted < quorum {
            return Err(ConsensusV2Error::BelowQuorum {
                got: counted,
                need: quorum,
            });
        }
        Ok(())
    }
}

/// Digest signed by a timeout message. Binds the reported lock (`high_qc` view + hash).
pub fn timeout_v2_signable_hash(
    chain_id: u64,
    height: u64,
    view: u64,
    high_qc: Option<(u64, Hash)>,
) -> [u8; 32] {
    let mut h = hasher();
    h.update(CONSENSUS_V2_DOMAIN);
    h.update(&[KIND_TIMEOUT]);
    h.update(&chain_id.to_le_bytes());
    h.update(&height.to_le_bytes());
    h.update(&view.to_le_bytes());
    match high_qc {
        Some((v, hash)) => {
            h.update(&[1]);
            h.update(&v.to_le_bytes());
            h.update(&hash.0);
        }
        None => {
            h.update(&[0]);
        }
    }
    *h.finalize().as_bytes()
}

/// "I give up on `view` at `height`; my highest prepare certificate is `high_qc`."
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeoutV2 {
    pub chain_id: u64,
    pub height: u64,
    pub view: u64,
    pub high_qc: Option<QuorumCert>,
    pub validator: AccountId,
    pub signature: Signature,
}

impl TimeoutV2 {
    pub fn sign(
        chain_id: u64,
        height: u64,
        view: u64,
        high_qc: Option<QuorumCert>,
        key: &SigningKey,
    ) -> Self {
        let lock = high_qc.as_ref().map(|q| (q.view, q.block_hash));
        let msg = timeout_v2_signable_hash(chain_id, height, view, lock);
        Self {
            chain_id,
            height,
            view,
            high_qc,
            validator: AccountId(key.verifying_key().to_bytes()),
            signature: Signature(key.sign(&msg).to_bytes()),
        }
    }

    /// Signature + structural checks. The reported `high_qc` (if any) must be a prepare
    /// certificate for this chain and height from a view not after the timeout's view; its own
    /// quorum is verified by [`TimeoutCert::verify`] (membership is needed for that).
    pub fn verify(&self) -> Result<(), ConsensusV2Error> {
        if let Some(q) = &self.high_qc {
            if q.phase != VotePhase::Prepare {
                return Err(ConsensusV2Error::WrongPhase);
            }
            if q.chain_id != self.chain_id || q.height != self.height || q.view > self.view {
                return Err(ConsensusV2Error::Inconsistent);
            }
        }
        let lock = self.high_qc.as_ref().map(|q| (q.view, q.block_hash));
        let msg = timeout_v2_signable_hash(self.chain_id, self.height, self.view, lock);
        verify_sig(&self.validator, &msg, &self.signature)
    }
}

/// A quorum of timeouts for one `(height, view)`: permission to move to `view + 1`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeoutCert {
    pub chain_id: u64,
    pub height: u64,
    pub view: u64,
    pub timeouts: Vec<TimeoutV2>,
}

impl TimeoutCert {
    /// Check that counted signers reach `quorum`, then verify every counted timeout and its
    /// reported lock. Entries from signers that do not count are ignored, as in
    /// [`QuorumCert::verify`]: they are never signature-checked and [`TimeoutCert::max_qc`] never
    /// reads them (GHSA-87m2-hvcj-chg3). All structural checks run before any signature check, and
    /// each distinct reported lock is verified once, so a padded certificate costs at most one
    /// check per counting signer plus one quorum check per distinct lock.
    pub fn verify(
        &self,
        quorum: usize,
        counts: impl Fn(&AccountId) -> bool,
    ) -> Result<(), ConsensusV2Error> {
        if self.timeouts.len() > MAX_CERT_SIGNATURES {
            return Err(ConsensusV2Error::TooLarge);
        }
        let mut seen = BTreeSet::new();
        let mut counted = 0usize;
        for t in &self.timeouts {
            if t.chain_id != self.chain_id || t.height != self.height || t.view != self.view {
                return Err(ConsensusV2Error::Inconsistent);
            }
            if !seen.insert(t.validator) {
                return Err(ConsensusV2Error::DuplicateSigner);
            }
            if counts(&t.validator) {
                counted += 1;
            }
        }
        if counted < quorum {
            return Err(ConsensusV2Error::BelowQuorum {
                got: counted,
                need: quorum,
            });
        }
        let mut locks_ok: Vec<&QuorumCert> = Vec::new();
        for t in self.timeouts.iter().filter(|t| counts(&t.validator)) {
            t.verify()?;
            if let Some(q) = &t.high_qc {
                if !locks_ok.contains(&q) {
                    q.verify(quorum, &counts)?;
                    locks_ok.push(q);
                }
            }
        }
        Ok(())
    }

    /// Highest-view prepare certificate reported in the certificate (ties: any; two certificates
    /// for one `(height, view)` always name the same block when quorums intersect honestly).
    /// Reads counted entries only (pass the same `counts` as to [`TimeoutCert::verify`], which
    /// checks exactly those entries); a non-counting entry's lock is never trusted.
    pub fn max_qc(&self, counts: impl Fn(&AccountId) -> bool) -> Option<&QuorumCert> {
        self.timeouts
            .iter()
            .filter(|t| counts(&t.validator))
            .filter_map(|t| t.high_qc.as_ref())
            .max_by_key(|q| q.view)
    }
}

/// Digest signed by a proposer.
pub fn proposal_v2_signable_hash(
    chain_id: u64,
    height: u64,
    view: u64,
    proposer: &AccountId,
    block_hash: &Hash,
) -> [u8; 32] {
    let mut h = hasher();
    h.update(CONSENSUS_V2_DOMAIN);
    h.update(&[KIND_PROPOSAL]);
    h.update(&chain_id.to_le_bytes());
    h.update(&height.to_le_bytes());
    h.update(&view.to_le_bytes());
    h.update(&proposer.0);
    h.update(&block_hash.0);
    *h.finalize().as_bytes()
}

/// A block proposed for `(block.header.height, view)`, signed by `proposer` (the view's leader).
/// `proposer` differs from `block.header.proposer` only when re-proposing a locked block built in
/// an earlier view. From view 1 on, `justify` must be a timeout certificate for `view - 1`, and
/// `high_qc` is the leader's highest known prepare certificate (the timeout certificate may not
/// include every lock); the block must be the block of the higher of the two, when one exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalV2 {
    pub chain_id: u64,
    pub view: u64,
    pub proposer: AccountId,
    /// Carried as the block's own bincode bytes: [`Block`] omits empty optional fields from its
    /// encoding, which only [`Block::from_bincode`] can read back.
    #[serde(with = "block_bytes")]
    pub block: Block,
    pub justify: Option<TimeoutCert>,
    pub high_qc: Option<QuorumCert>,
    pub signature: Signature,
}

impl ProposalV2 {
    pub fn sign(
        chain_id: u64,
        view: u64,
        block: Block,
        justify: Option<TimeoutCert>,
        high_qc: Option<QuorumCert>,
        key: &SigningKey,
    ) -> Self {
        let proposer = AccountId(key.verifying_key().to_bytes());
        let msg = proposal_v2_signable_hash(
            chain_id,
            block.header.height,
            view,
            &proposer,
            &block.hash(),
        );
        Self {
            chain_id,
            view,
            proposer,
            block,
            justify,
            high_qc,
            signature: Signature(key.sign(&msg).to_bytes()),
        }
    }

    pub fn height(&self) -> u64 {
        self.block.header.height
    }

    /// Proposer signature only (justification needs membership: see the consensus engine).
    pub fn verify_signature(&self) -> Result<(), ConsensusV2Error> {
        let msg = proposal_v2_signable_hash(
            self.chain_id,
            self.block.header.height,
            self.view,
            &self.proposer,
            &self.block.hash(),
        );
        verify_sig(&self.proposer, &msg, &self.signature)
    }
}

mod block_bytes {
    use super::Block;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &Block, s: S) -> Result<S::Ok, S::Error> {
        let bytes = bincode::serialize(b).map_err(serde::ser::Error::custom)?;
        s.serialize_bytes(&bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Block, D::Error> {
        let bytes: Vec<u8> = serde_bytes_vec(d)?;
        Block::from_bincode(&bytes).map_err(serde::de::Error::custom)
    }

    fn serde_bytes_vec<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("block bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
            fn visit_byte_buf<E: serde::de::Error>(self, v: Vec<u8>) -> Result<Vec<u8>, E> {
                Ok(v)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Vec<u8>, A::Error> {
                let mut out = Vec::new();
                while let Some(b) = a.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(out)
            }
        }
        d.deserialize_bytes(V)
    }
}

/// Every consensus v2 gossip message (one topic).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsensusMsgV2 {
    Proposal(Box<ProposalV2>),
    Vote(VoteV2),
    Timeout(Box<TimeoutV2>),
    /// A timeout certificate, re-broadcast on timer ticks so validators that missed timeouts
    /// (message loss, restarts) can catch up to the current view.
    TimeoutCert(Box<TimeoutCert>),
}

impl ConsensusMsgV2 {
    pub fn height(&self) -> u64 {
        match self {
            ConsensusMsgV2::Proposal(p) => p.height(),
            ConsensusMsgV2::Vote(v) => v.height,
            ConsensusMsgV2::Timeout(t) => t.height,
            ConsensusMsgV2::TimeoutCert(tc) => tc.height,
        }
    }
}

/// Two votes by one validator for different blocks at the same `(chain, height, view, phase)`.
/// Honest validators vote at most once per `(height, view, phase)`, so this is always misbehaviour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquivocationEvidenceV2 {
    pub vote_a: VoteV2,
    pub vote_b: VoteV2,
}

impl EquivocationEvidenceV2 {
    pub fn try_from_votes(a: VoteV2, b: VoteV2) -> Result<Self, ConsensusV2Error> {
        let e = Self {
            vote_a: a,
            vote_b: b,
        };
        e.verify()?;
        Ok(e)
    }

    pub fn verify(&self) -> Result<(), ConsensusV2Error> {
        let (a, b) = (&self.vote_a, &self.vote_b);
        if a.validator != b.validator
            || a.chain_id != b.chain_id
            || a.height != b.height
            || a.view != b.view
            || a.phase != b.phase
        {
            return Err(ConsensusV2Error::NoConflict);
        }
        if a.block_hash == b.block_hash {
            return Err(ConsensusV2Error::NoConflict);
        }
        a.verify()?;
        b.verify()
    }

    pub fn validator(&self) -> AccountId {
        self.vote_a.validator
    }

    pub fn height(&self) -> u64 {
        self.vote_a.height
    }

    pub fn chain_id(&self) -> u64 {
        self.vote_a.chain_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(b: u8) -> SigningKey {
        SigningKey::from_bytes(&[b; 32])
    }
    fn id(k: &SigningKey) -> AccountId {
        AccountId(k.verifying_key().to_bytes())
    }
    const H: Hash = Hash([7; 32]);

    #[test]
    fn vote_binds_every_field() {
        let k = key(1);
        let v = VoteV2::sign(6914, 5, 2, VotePhase::Prepare, H, &k);
        assert!(v.verify().is_ok());
        for mutate in [
            |v: &mut VoteV2| v.chain_id = 6913,
            |v: &mut VoteV2| v.height = 6,
            |v: &mut VoteV2| v.view = 3,
            |v: &mut VoteV2| v.phase = VotePhase::Commit,
            |v: &mut VoteV2| v.block_hash = Hash([8; 32]),
        ] {
            let mut w = v.clone();
            mutate(&mut w);
            assert!(w.verify().is_err());
        }
    }

    #[test]
    fn different_views_are_not_equivocation() {
        let k = key(1);
        let a = VoteV2::sign(1, 5, 0, VotePhase::Prepare, H, &k);
        let b = VoteV2::sign(1, 5, 1, VotePhase::Prepare, Hash([8; 32]), &k);
        assert!(EquivocationEvidenceV2::try_from_votes(a.clone(), b).is_err());
        let c = VoteV2::sign(1, 5, 0, VotePhase::Commit, Hash([8; 32]), &k);
        assert!(EquivocationEvidenceV2::try_from_votes(a.clone(), c).is_err());
        let d = VoteV2::sign(1, 5, 0, VotePhase::Prepare, Hash([8; 32]), &k);
        assert!(EquivocationEvidenceV2::try_from_votes(a, d).is_ok());
    }

    #[test]
    fn qc_counts_only_members_and_rejects_duplicates() {
        let ks: Vec<SigningKey> = (1..=4).map(key).collect();
        let votes: Vec<VoteV2> = ks
            .iter()
            .map(|k| VoteV2::sign(1, 3, 0, VotePhase::Commit, H, k))
            .collect();
        let qc = QuorumCert::from_votes(&votes[..3]).unwrap();
        let members: Vec<AccountId> = ks.iter().map(id).collect();
        assert!(qc.verify(3, |a| members.contains(a)).is_ok());
        assert!(qc.verify(4, |a| members.contains(a)).is_err());
        assert!(qc.verify(3, |a| *a != members[0]).is_err());
        let mut dup = qc.clone();
        dup.signatures.push(dup.signatures[0]);
        assert_eq!(
            dup.verify(3, |_| true),
            Err(ConsensusV2Error::DuplicateSigner)
        );
        let mut forged = qc.clone();
        forged.block_hash = Hash([9; 32]);
        assert!(forged.verify(1, |_| true).is_err());
    }

    #[test]
    fn timeout_cert_reports_max_lock() {
        let ks: Vec<SigningKey> = (1..=4).map(key).collect();
        let members: Vec<AccountId> = ks.iter().map(id).collect();
        let qc_votes: Vec<VoteV2> = ks
            .iter()
            .map(|k| VoteV2::sign(1, 3, 1, VotePhase::Prepare, H, k))
            .collect();
        let qc = QuorumCert::from_votes(&qc_votes[..3]).unwrap();
        let ts: Vec<TimeoutV2> = ks
            .iter()
            .enumerate()
            .map(|(i, k)| TimeoutV2::sign(1, 3, 2, (i == 0).then(|| qc.clone()), k))
            .collect();
        let tc = TimeoutCert {
            chain_id: 1,
            height: 3,
            view: 2,
            timeouts: ts[..3].to_vec(),
        };
        tc.verify(3, |a| members.contains(a)).unwrap();
        assert_eq!(tc.max_qc(|_| true).unwrap().block_hash, H);
        // A timeout whose lock is from a later view than the timeout is malformed.
        let bad = TimeoutV2::sign(1, 3, 0, Some(qc), &ks[0]);
        assert!(bad.verify().is_err());
    }

    #[test]
    fn proposal_roundtrips_through_bincode_and_cbor_style_serde() {
        let k = key(1);
        let block = crate::Block {
            header: crate::BlockHeader {
                parent_hash: Hash::ZERO,
                height: 3,
                timestamp: 5,
                proposer: id(&k),
                tx_root: Hash::ZERO,
                receipts_root: Hash::ZERO,
                state_root: Hash::ZERO,
                blobs_root: None,
            },
            transactions: vec![],
            signatures: vec![],
            priority_tips: vec![],
            gas_limits: vec![],
        };
        let msg = ConsensusMsgV2::Proposal(Box::new(ProposalV2::sign(9, 2, block, None, None, &k)));
        let bytes = bincode::serialize(&msg).unwrap();
        let back: ConsensusMsgV2 = bincode::deserialize(&bytes).unwrap();
        assert_eq!(back, msg);
        let json = serde_json::to_vec(&msg).unwrap();
        let back: ConsensusMsgV2 = serde_json::from_slice(&json).unwrap();
        assert_eq!(back, msg);
        if let ConsensusMsgV2::Proposal(p) = back {
            assert!(p.verify_signature().is_ok());
        }
    }

    #[test]
    fn proposal_signature_binds_view_and_block() {
        let k = key(1);
        let block = Block {
            header: crate::BlockHeader {
                parent_hash: Hash::ZERO,
                height: 1,
                timestamp: 0,
                proposer: id(&k),
                tx_root: Hash::ZERO,
                receipts_root: Hash::ZERO,
                state_root: Hash::ZERO,
                blobs_root: None,
            },
            transactions: vec![],
            signatures: vec![],
            priority_tips: vec![],
            gas_limits: vec![],
        };
        let p = ProposalV2::sign(9, 0, block, None, None, &k);
        assert!(p.verify_signature().is_ok());
        let mut q = p.clone();
        q.view = 1;
        assert!(q.verify_signature().is_err());
        let mut r = p.clone();
        r.proposer = id(&key(2));
        assert!(r.verify_signature().is_err());
    }
}
