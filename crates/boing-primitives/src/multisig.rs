//! Native M-of-N multisig accounts (for the treasury and other shared funds).
//!
//! Wire indices (append-only after [`crate::VESTING_CLAIM_TX_INDEX`] = 45):
//! - [`MULTISIG_CREATE_TX_INDEX`] = 46: create a new multisig account with a set of owners and a threshold
//! - [`MULTISIG_PROPOSE_TX_INDEX`] = 47: an owner proposes an action (counts as the proposer's approval)
//! - [`MULTISIG_APPROVE_TX_INDEX`] = 48: another owner approves; the action runs when approvals reach the threshold
//!
//! A multisig account id is a hash ([`multisig_account`]), not a public key, so nobody holds a key for
//! it and no ordinary signed transaction can move its funds. BOING reaches it with a normal
//! `Transfer`. It leaves only through a [`MultisigAction`] approved by `threshold` distinct owners.
//!
//! The signing hash and the [`crate::SignedTransaction`] layout are unchanged: every owner signs an
//! ordinary transaction with their own key. Approvals are on chain, so the history of who approved
//! what is public.
//!
//! Configuration and proposals live in the multisig account's own contract storage, so they are part
//! of the state root. Changing the owners or threshold ([`MultisigAction::SetOwners`]) bumps the
//! account's epoch, which voids every proposal made under the old owners.
//!
//! Proposals expire at `expires_at` (unix seconds, compared with the block timestamp), at most
//! [`MULTISIG_MAX_PROPOSAL_LIFETIME_SECS`] after the proposing block.

use serde::{Deserialize, Serialize};

use crate::hash::hasher;
use crate::types::AccountId;

/// Bincode / payload index for [`crate::TransactionPayload::MultisigCreate`].
pub const MULTISIG_CREATE_TX_INDEX: u32 = 46;
/// Bincode / payload index for [`crate::TransactionPayload::MultisigPropose`].
pub const MULTISIG_PROPOSE_TX_INDEX: u32 = 47;
/// Bincode / payload index for [`crate::TransactionPayload::MultisigApprove`].
pub const MULTISIG_APPROVE_TX_INDEX: u32 = 48;

/// Env var for the height from which multisig txs are admitted. Unset keeps the network preset
/// (off everywhere for now); `off` / `never` turns it off. Refused on mainnet, where it stays off
/// until a release turns it on after its own review.
pub const MULTISIG_ACTIVATION_ENV: &str = "BOING_MULTISIG_ACTIVATION_HEIGHT";

/// Most owners of one multisig (approvals are a 16-bit bitmap).
pub const MULTISIG_MAX_OWNERS: usize = 16;
/// Longest a proposal may stay open (90 days).
pub const MULTISIG_MAX_PROPOSAL_LIFETIME_SECS: u64 = 90 * 86_400;

/// Domain of the multisig account id derivation.
pub const MULTISIG_ACCOUNT_DOMAIN: &[u8] = b"BOING_MULTISIG_ACCOUNT_V1";

/// What a multisig does once enough owners approve.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MultisigAction {
    /// Send `amount` of the multisig's BOING to `to`.
    Transfer { to: AccountId, amount: u128 },
    /// Replace the owners and threshold. Voids every other open proposal.
    SetOwners {
        owners: Vec<AccountId>,
        threshold: u8,
    },
}

impl MultisigAction {
    /// Accounts the action writes besides the multisig itself.
    #[must_use]
    pub fn touched_accounts(&self) -> Vec<AccountId> {
        match self {
            Self::Transfer { to, .. } => vec![*to],
            Self::SetOwners { .. } => Vec::new(),
        }
    }

    /// Short human description (for signing displays and explorers).
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Transfer { to, amount } => {
                format!("send {amount} to {}", hex::encode(&to.0[..8]))
            }
            Self::SetOwners { owners, threshold } => {
                format!("change owners to {threshold} of {}", owners.len())
            }
        }
    }
}

/// Id of the multisig account created by `creator`'s transaction with nonce `creator_nonce`.
/// A hash, so no private key exists for it.
#[must_use]
pub fn multisig_account(creator: &AccountId, creator_nonce: u64) -> AccountId {
    let mut h = hasher();
    h.update(MULTISIG_ACCOUNT_DOMAIN);
    h.update(&creator.0);
    h.update(&creator_nonce.to_le_bytes());
    AccountId(*h.finalize().as_bytes())
}

fn key(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = hasher();
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

/// Storage key of the config word: threshold (u8) | owner count (u8) | epoch (u32 LE), zero padded.
/// All zero = not a multisig.
#[must_use]
pub fn multisig_config_key() -> [u8; 32] {
    key(&[b"BOING_MULTISIG_CONFIG_V1"])
}

/// Storage key of owner `index` (0-based).
#[must_use]
pub fn multisig_owner_key(index: u8) -> [u8; 32] {
    key(&[b"BOING_MULTISIG_OWNER_V1", &[index]])
}

/// Storage key of the last proposal id issued (ids start at 1).
#[must_use]
pub fn multisig_last_proposal_key() -> [u8; 32] {
    key(&[b"BOING_MULTISIG_LAST_PROPOSAL_V1"])
}

/// Storage key of a proposal's meta word (see [`ProposalMeta`]).
#[must_use]
pub fn multisig_proposal_meta_key(id: u64) -> [u8; 32] {
    key(&[b"BOING_MULTISIG_PROPOSAL_META_V1", &id.to_le_bytes()])
}

/// Storage key of word `chunk` of a proposal's bincode-encoded action. Chunk 0 holds the byte length.
#[must_use]
pub fn multisig_proposal_action_key(id: u64, chunk: u32) -> [u8; 32] {
    key(&[
        b"BOING_MULTISIG_PROPOSAL_ACTION_V1",
        &id.to_le_bytes(),
        &chunk.to_le_bytes(),
    ])
}

/// Decoded config word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultisigConfig {
    pub threshold: u8,
    pub owner_count: u8,
    pub epoch: u32,
}

impl MultisigConfig {
    #[must_use]
    pub fn to_storage_word(&self) -> [u8; 32] {
        let mut w = [0u8; 32];
        w[0] = self.threshold;
        w[1] = self.owner_count;
        w[2..6].copy_from_slice(&self.epoch.to_le_bytes());
        w
    }

    /// `None` when the word is all zero (no multisig at this account).
    #[must_use]
    pub fn from_storage_word(w: &[u8; 32]) -> Option<Self> {
        if w[0] == 0 {
            return None;
        }
        let mut e = [0u8; 4];
        e.copy_from_slice(&w[2..6]);
        Some(Self {
            threshold: w[0],
            owner_count: w[1],
            epoch: u32::from_le_bytes(e),
        })
    }
}

/// Decoded proposal meta word: epoch (u32) | expires_at (u64) | approvals bitmap (u16) | executed (u8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProposalMeta {
    pub epoch: u32,
    pub expires_at: u64,
    pub approvals: u16,
    pub executed: bool,
}

impl ProposalMeta {
    #[must_use]
    pub fn to_storage_word(&self) -> [u8; 32] {
        let mut w = [0u8; 32];
        w[0..4].copy_from_slice(&self.epoch.to_le_bytes());
        w[4..12].copy_from_slice(&self.expires_at.to_le_bytes());
        w[12..14].copy_from_slice(&self.approvals.to_le_bytes());
        w[14] = u8::from(self.executed);
        w[15] = 1; // marks the proposal as existing
        w
    }

    /// `None` when no proposal is stored under this key.
    #[must_use]
    pub fn from_storage_word(w: &[u8; 32]) -> Option<Self> {
        if w[15] != 1 {
            return None;
        }
        let mut e = [0u8; 4];
        e.copy_from_slice(&w[0..4]);
        let mut x = [0u8; 8];
        x.copy_from_slice(&w[4..12]);
        let mut a = [0u8; 2];
        a.copy_from_slice(&w[12..14]);
        Some(Self {
            epoch: u32::from_le_bytes(e),
            expires_at: u64::from_le_bytes(x),
            approvals: u16::from_le_bytes(a),
            executed: w[14] == 1,
        })
    }

    #[must_use]
    pub fn approval_count(&self) -> u32 {
        self.approvals.count_ones()
    }
}

/// Split bytes into storage words: word 0 = length (u32 LE), then 32-byte chunks.
#[must_use]
pub fn bytes_to_storage_words(bytes: &[u8]) -> Vec<[u8; 32]> {
    let mut out = Vec::with_capacity(1 + bytes.len().div_ceil(32));
    let mut len = [0u8; 32];
    len[..4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.push(len);
    for c in bytes.chunks(32) {
        let mut w = [0u8; 32];
        w[..c.len()].copy_from_slice(c);
        out.push(w);
    }
    out
}

/// Inverse of [`bytes_to_storage_words`]; `read(i)` returns word `i`.
#[must_use]
pub fn bytes_from_storage_words(read: impl Fn(u32) -> [u8; 32], max_len: usize) -> Option<Vec<u8>> {
    let w0 = read(0);
    let mut l = [0u8; 4];
    l.copy_from_slice(&w0[..4]);
    let len = u32::from_le_bytes(l) as usize;
    if len == 0 || len > max_len {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    let mut i = 1u32;
    while out.len() < len {
        let w = read(i);
        let take = (len - out.len()).min(32);
        out.extend_from_slice(&w[..take]);
        i += 1;
    }
    Some(out)
}

/// Bincode encoding of an action (as stored with a proposal).
#[must_use]
pub fn encode_multisig_action(action: &MultisigAction) -> Vec<u8> {
    bincode::serialize(action).expect("MultisigAction always encodes")
}

/// Decode a stored action; `None` if the bytes are not a valid action.
#[must_use]
pub fn decode_multisig_action(bytes: &[u8]) -> Option<MultisigAction> {
    bincode::deserialize(bytes).ok()
}

/// Domain of [`multisig_action_hash`].
pub const MULTISIG_ACTION_HASH_DOMAIN: &[u8] = b"boing.multisig.action.v1\0";

/// Hash an approver commits to in [`crate::TransactionPayload::MultisigApprove`]:
/// `blake3(domain ‖ bincode(action))`. Execution refuses an approval whose hash does not match the
/// stored proposal, so an owner can only approve the action their wallet decoded and showed, even
/// if the RPC it read the proposal from lied (independent audit 2026-12-13, W-M1).
#[must_use]
pub fn multisig_action_hash(action: &MultisigAction) -> [u8; 32] {
    let mut h = hasher();
    h.update(MULTISIG_ACTION_HASH_DOMAIN);
    h.update(&encode_multisig_action(action));
    *h.finalize().as_bytes()
}

/// Largest encoded action (a 16-owner `SetOwners` is ~540 bytes).
pub const MULTISIG_MAX_ACTION_BYTES: usize = 1024;

/// Why an owner set is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MultisigOwnersError {
    #[error("a multisig needs 1 to {MULTISIG_MAX_OWNERS} owners, got {0}")]
    OwnerCount(usize),
    #[error("threshold must be between 1 and the number of owners ({owners}), got {threshold}")]
    Threshold { threshold: u8, owners: usize },
    #[error("owner listed twice: {0}")]
    Duplicate(String),
    #[error("owner {0} is a keyless protocol account, so it could never approve")]
    Reserved(String),
}

/// Check an owner set and threshold. `reserved` lists keyless accounts that may not be owners.
pub fn validate_multisig_owners(
    owners: &[AccountId],
    threshold: u8,
    reserved: &[AccountId],
) -> Result<(), MultisigOwnersError> {
    if owners.is_empty() || owners.len() > MULTISIG_MAX_OWNERS {
        return Err(MultisigOwnersError::OwnerCount(owners.len()));
    }
    if threshold == 0 || usize::from(threshold) > owners.len() {
        return Err(MultisigOwnersError::Threshold {
            threshold,
            owners: owners.len(),
        });
    }
    for (i, o) in owners.iter().enumerate() {
        if owners[..i].contains(o) {
            return Err(MultisigOwnersError::Duplicate(hex::encode(o.0)));
        }
        if reserved.contains(o) || o.0 == [0u8; 32] {
            return Err(MultisigOwnersError::Reserved(hex::encode(o.0)));
        }
    }
    Ok(())
}

/// Parse [`MULTISIG_ACTIVATION_ENV`]: `None` = unset (keep the preset), `Some(None)` = off,
/// `Some(Some(h))` = active from `h`.
pub fn parse_multisig_activation_height(raw: Option<&str>) -> Result<Option<Option<u64>>, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.eq_ignore_ascii_case("never") || s.eq_ignore_ascii_case("off") {
        return Ok(Some(None));
    }
    s.parse::<u64>()
        .map(|h| Some(Some(h)))
        .map_err(|e| format!("invalid {MULTISIG_ACTIVATION_ENV}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(b: u8) -> AccountId {
        AccountId([b; 32])
    }

    #[test]
    fn account_id_depends_on_creator_and_nonce() {
        let a = multisig_account(&acct(1), 0);
        assert_ne!(a, multisig_account(&acct(1), 1));
        assert_ne!(a, multisig_account(&acct(2), 0));
        assert_eq!(a, multisig_account(&acct(1), 0));
    }

    #[test]
    fn config_and_meta_round_trip() {
        let c = MultisigConfig {
            threshold: 2,
            owner_count: 3,
            epoch: 7,
        };
        assert_eq!(
            MultisigConfig::from_storage_word(&c.to_storage_word()),
            Some(c)
        );
        assert_eq!(MultisigConfig::from_storage_word(&[0u8; 32]), None);
        let m = ProposalMeta {
            epoch: 7,
            expires_at: 1_800_000_000,
            approvals: 0b101,
            executed: false,
        };
        assert_eq!(
            ProposalMeta::from_storage_word(&m.to_storage_word()),
            Some(m)
        );
        assert_eq!(m.approval_count(), 2);
        assert_eq!(ProposalMeta::from_storage_word(&[0u8; 32]), None);
    }

    #[test]
    fn action_bytes_round_trip_through_storage_words() {
        let action = MultisigAction::SetOwners {
            owners: (1..=16).map(acct).collect(),
            threshold: 9,
        };
        let bytes = bincode::serialize(&action).unwrap();
        assert!(bytes.len() <= MULTISIG_MAX_ACTION_BYTES);
        let words = bytes_to_storage_words(&bytes);
        let back =
            bytes_from_storage_words(|i| words[i as usize], MULTISIG_MAX_ACTION_BYTES).unwrap();
        assert_eq!(back, bytes);
        assert_eq!(
            bincode::deserialize::<MultisigAction>(&back).unwrap(),
            action
        );
    }

    #[test]
    fn owner_set_rules() {
        let ok = [acct(1), acct(2), acct(3)];
        assert!(validate_multisig_owners(&ok, 2, &[]).is_ok());
        assert!(matches!(
            validate_multisig_owners(&ok, 0, &[]),
            Err(MultisigOwnersError::Threshold { .. })
        ));
        assert!(matches!(
            validate_multisig_owners(&ok, 4, &[]),
            Err(MultisigOwnersError::Threshold { .. })
        ));
        assert!(matches!(
            validate_multisig_owners(&[acct(1), acct(1)], 1, &[]),
            Err(MultisigOwnersError::Duplicate(_))
        ));
        assert!(matches!(
            validate_multisig_owners(&ok, 1, &[acct(2)]),
            Err(MultisigOwnersError::Reserved(_))
        ));
        assert!(matches!(
            validate_multisig_owners(&[], 1, &[]),
            Err(MultisigOwnersError::OwnerCount(0))
        ));
        let many: Vec<_> = (1..=17).map(acct).collect();
        assert!(matches!(
            validate_multisig_owners(&many, 1, &[]),
            Err(MultisigOwnersError::OwnerCount(17))
        ));
    }

    #[test]
    fn payload_wire_indices() {
        use crate::TransactionPayload;
        let idx = |p: &TransactionPayload| bincode::serialize(p).unwrap()[..4].to_vec();
        assert_eq!(
            idx(&TransactionPayload::MultisigCreate {
                owners: vec![acct(1)],
                threshold: 1
            }),
            MULTISIG_CREATE_TX_INDEX.to_le_bytes()
        );
        assert_eq!(
            idx(&TransactionPayload::MultisigPropose {
                multisig: acct(9),
                action: MultisigAction::Transfer {
                    to: acct(2),
                    amount: 5
                },
                expires_at: 10
            }),
            MULTISIG_PROPOSE_TX_INDEX.to_le_bytes()
        );
        assert_eq!(
            idx(&TransactionPayload::MultisigApprove {
                multisig: acct(9),
                proposal_id: 1,
                action_hash: [0; 32],
            }),
            MULTISIG_APPROVE_TX_INDEX.to_le_bytes()
        );
    }

    #[test]
    fn activation_env_parsing() {
        assert_eq!(parse_multisig_activation_height(None), Ok(None));
        assert_eq!(
            parse_multisig_activation_height(Some("off")),
            Ok(Some(None))
        );
        assert_eq!(
            parse_multisig_activation_height(Some(" 120 ")),
            Ok(Some(Some(120)))
        );
        assert!(parse_multisig_activation_height(Some("soon")).is_err());
    }
}

/// Golden bincode vectors for the TypeScript SDK (`boing-sdk/tests/bincode.test.ts`): if one of
/// these changes, the SDK encoder must change with it.
#[cfg(test)]
mod sdk_golden_vectors {
    use crate::{AccountId, MultisigAction, TransactionPayload};

    fn hex_of(p: &TransactionPayload) -> String {
        hex::encode(bincode::serialize(p).unwrap())
    }

    #[test]
    fn multisig_payload_vectors() {
        let create = TransactionPayload::MultisigCreate {
            owners: vec![AccountId([1; 32]), AccountId([2; 32])],
            threshold: 2,
        };
        assert_eq!(
            hex_of(&create),
            concat!(
                "2e000000",
                "0200000000000000",
                "0101010101010101010101010101010101010101010101010101010101010101",
                "0202020202020202020202020202020202020202020202020202020202020202",
                "02"
            )
        );
        let propose = TransactionPayload::MultisigPropose {
            multisig: AccountId([3; 32]),
            action: MultisigAction::Transfer {
                to: AccountId([4; 32]),
                amount: 5,
            },
            expires_at: 1_800_000_000,
        };
        assert_eq!(
            hex_of(&propose),
            concat!(
                "2f000000",
                "0303030303030303030303030303030303030303030303030303030303030303",
                "00000000",
                "0404040404040404040404040404040404040404040404040404040404040404",
                "05000000000000000000000000000000",
                "00d2496b00000000"
            )
        );
        let set_owners = TransactionPayload::MultisigPropose {
            multisig: AccountId([3; 32]),
            action: MultisigAction::SetOwners {
                owners: vec![AccountId([5; 32])],
                threshold: 1,
            },
            expires_at: 1_800_000_000,
        };
        assert_eq!(
            hex_of(&set_owners),
            concat!(
                "2f000000",
                "0303030303030303030303030303030303030303030303030303030303030303",
                "01000000",
                "0100000000000000",
                "0505050505050505050505050505050505050505050505050505050505050505",
                "01",
                "00d2496b00000000"
            )
        );
        // Account derivation vector for the SDK's `multisigAccountId`.
        assert_eq!(
            hex::encode(crate::multisig_account(&AccountId([1; 32]), 7).0),
            "39907b3a3d18f446d43ce69140ecd1d6cdd7e0125fed524846dbc197233d345d"
        );
        let approve = TransactionPayload::MultisigApprove {
            multisig: AccountId([3; 32]),
            proposal_id: 7,
            action_hash: [6; 32],
        };
        assert_eq!(
            hex_of(&approve),
            concat!(
                "30000000",
                "0303030303030303030303030303030303030303030303030303030303030303",
                "0700000000000000",
                "0606060606060606060606060606060606060606060606060606060606060606"
            )
        );
        // Action hash vector for the SDK's `multisigActionHash` (the Transfer action above).
        assert_eq!(
            hex::encode(crate::multisig_action_hash(&MultisigAction::Transfer {
                to: AccountId([4; 32]),
                amount: 5,
            })),
            "bf3c7af09bd98ba88e97a0e81a72f8c5765d82f903713ab4b77b9478a9d4de12"
        );
    }
}
