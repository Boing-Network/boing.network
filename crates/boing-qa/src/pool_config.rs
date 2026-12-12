//! Governance JSON for the Unsure QA pool — membership, anti-congestion caps, vote thresholds, voter rewards.
//!
//! Apply via governance proposal `target_key` [`GOVERNANCE_QA_POOL_CONFIG_KEY`] or load from `qa_pool_config.json` on the node.
//! Production public membership (`public_membership`) lets any 32-byte account call `boing_qaPoolVote`;
//! `dev_open_voting` remains a local-dev shortcut when administrators are empty.

use boing_primitives::AccountId;
use serde::{Deserialize, Serialize};

/// JSON `default_on_expiry` field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QaPoolExpiryPolicy {
    #[default]
    Reject,
    Allow,
}

fn default_max_pending() -> u32 {
    32
}

fn default_max_per_deployer() -> u32 {
    2
}

fn default_review_secs() -> u64 {
    7 * 24 * 60 * 60
}

fn default_quorum() -> f64 {
    0.5
}

fn default_threshold() -> f64 {
    2.0 / 3.0
}

fn default_min_quorum_votes() -> u32 {
    3
}

fn default_reward_per_counted_vote() -> u128 {
    1
}

/// On-chain review window of [`QaPoolGovernanceConfig::canonical_default`] (blocks).
pub const CANONICAL_REVIEW_WINDOW_BLOCKS: u64 = 300;

/// Bonded stake (whole BOING) needed to vote in the QA v2 default canonical pool: the minimum
/// validator bond (`boing_tokenomics::MIN_VALIDATOR_STAKE`), so reviewers are validator-sized.
pub const CANONICAL_V2_MIN_VOTER_STAKE: u128 = 10_000;

/// Serializable governance payload for the QA pool. Keeps the queue **bounded** so review cannot be flooded.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct QaPoolGovernanceConfig {
    /// 32-byte account IDs as hex strings (optional `0x`). Used when `public_membership` is false
    /// (and `dev_open_voting` is false or admins are non-empty).
    #[serde(default)]
    pub administrators: Vec<String>,
    /// Max concurrent pending Unsure items globally. **Anti-congestion:** when reached, new Unsure submissions are refused.
    /// Set to `0` to disable the pool (no Unsure enqueue).
    #[serde(default = "default_max_pending")]
    pub max_pending_items: u32,
    /// Max pending pool slots per deployer (`0` = unlimited).
    #[serde(default = "default_max_per_deployer")]
    pub max_pending_per_deployer: u32,
    /// Review window in **seconds**. Drives the node-local off-chain queue, and from the QA v2
    /// height also the on-chain one: an Unsure deploy registered from then on carries its block
    /// timestamp and is dropped (rejected) at the start of the first block whose timestamp is at
    /// least `entered_timestamp + review_window_secs`. `0` = no on-chain time expiry.
    #[serde(default = "default_review_secs")]
    pub review_window_secs: u64,
    /// On-chain review window in **blocks** for Unsure deploys registered in state (`qa_pending`)
    /// **before** the QA v2 height (no entry timestamp), enforced from the canonical QA gate
    /// (`qa_canonical_from`): an item still undecided at `entered_height + review_window_blocks`
    /// is dropped (rejected) at the start of that block. `0` = no on-chain expiry.
    #[serde(default)]
    pub review_window_blocks: u64,
    #[serde(default = "default_quorum")]
    pub quorum_fraction: f64,
    #[serde(default = "default_threshold")]
    pub allow_threshold_fraction: f64,
    #[serde(default = "default_threshold")]
    pub reject_threshold_fraction: f64,
    #[serde(default)]
    pub default_on_expiry: QaPoolExpiryPolicy,
    /// When true **and** `administrators` is empty, any account may vote (development / open testnet only).
    /// Prefer [`Self::public_membership`] for production.
    #[serde(default)]
    pub dev_open_voting: bool,
    /// Production public-membership model: any 32-byte account may vote (subject to eligibility).
    #[serde(default)]
    pub public_membership: bool,
    /// Minimum active stake required to vote when `public_membership` is true (`0` = no stake gate).
    #[serde(default)]
    pub min_voter_stake: u128,
    /// Only current consensus validators may vote (decided 2026-12-12, audit finding 8). On a
    /// chain with an open validator set the voter must be in its consensus set (anchors plus
    /// active, unjailed open validators); elsewhere the stake gate alone applies. The QA v2
    /// default sets it, because the testnet's 100 BOING reviewer stake is what the faucet grants,
    /// so side accounts were cheap; running a validating node is not.
    #[serde(default)]
    pub validators_only: bool,
    /// Absolute minimum Allow+Reject votes to meet quorum under public membership (anti-sybil vs electorate size 1).
    #[serde(default = "default_min_quorum_votes")]
    pub min_quorum_votes: u32,
    /// Whole-BOING paid from the protocol treasury to each counted voter when a vote is applied
    /// toward quorum. `0` disables payouts.
    #[serde(default = "default_reward_per_counted_vote")]
    pub reward_per_counted_vote: u128,
    /// If true, Abstain is paid the same as Allow/Reject. Default false: abstain does **not** pay
    /// and does **not** count toward quorum.
    #[serde(default)]
    pub pay_abstain: bool,
}

impl Default for QaPoolGovernanceConfig {
    fn default() -> Self {
        Self {
            administrators: Vec::new(),
            max_pending_items: default_max_pending(),
            max_pending_per_deployer: default_max_per_deployer(),
            review_window_secs: default_review_secs(),
            review_window_blocks: 0,
            quorum_fraction: default_quorum(),
            allow_threshold_fraction: default_threshold(),
            reject_threshold_fraction: default_threshold(),
            default_on_expiry: QaPoolExpiryPolicy::Reject,
            dev_open_voting: false,
            public_membership: false,
            min_voter_stake: 0,
            validators_only: false,
            min_quorum_votes: default_min_quorum_votes(),
            reward_per_counted_vote: default_reward_per_counted_vote(),
            pay_abstain: false,
        }
    }
}

impl QaPoolGovernanceConfig {
    /// Production defaults: public membership, bounded queue, 3-vote quorum floor, stake gate,
    /// 1 BOING per counted vote (anti-sybil vs zero-stake farming — audit #61 item 42).
    pub fn production_default() -> Self {
        Self {
            public_membership: true,
            min_voter_stake: 1,
            validators_only: false,
            min_quorum_votes: default_min_quorum_votes(),
            reward_per_counted_vote: default_reward_per_counted_vote(),
            ..Self::default()
        }
    }

    /// Local tests and dev nodes: open voting, generous caps, 1-vote quorum (legacy `dev_open_voting`).
    pub fn development_default() -> Self {
        Self {
            administrators: Vec::new(),
            max_pending_items: 256,
            max_pending_per_deployer: 16,
            review_window_secs: 7 * 24 * 60 * 60,
            review_window_blocks: 0,
            quorum_fraction: 0.5,
            allow_threshold_fraction: 2.0 / 3.0,
            reject_threshold_fraction: 2.0 / 3.0,
            default_on_expiry: QaPoolExpiryPolicy::Reject,
            dev_open_voting: true,
            public_membership: false,
            min_voter_stake: 0,
            validators_only: false,
            min_quorum_votes: 1,
            reward_per_counted_vote: 0,
            pay_abstain: false,
        }
    }

    /// Protocol default for the **canonical** (committed, consensus) QA pool once the canonical QA
    /// gate is active (testnet from v0.1.24) and no `qa_pool_config` has been committed on chain.
    ///
    /// Public membership so Unsure deploys are registered for review instead of rejected:
    /// any funded account except the deployer may vote (no stake gate), 2 agreeing Allow/Reject
    /// votes decide (2-1 also decides), no voter rewards (no treasury farming), bounded queue
    /// (32 items, 2 per deployer), and items undecided after 300 blocks are dropped (rejected).
    pub fn canonical_default() -> Self {
        Self {
            administrators: Vec::new(),
            max_pending_items: 32,
            max_pending_per_deployer: 2,
            review_window_secs: default_review_secs(),
            review_window_blocks: CANONICAL_REVIEW_WINDOW_BLOCKS,
            quorum_fraction: 0.5,
            allow_threshold_fraction: 2.0 / 3.0,
            reject_threshold_fraction: 2.0 / 3.0,
            default_on_expiry: QaPoolExpiryPolicy::Reject,
            dev_open_voting: false,
            public_membership: true,
            min_voter_stake: 0,
            validators_only: false,
            min_quorum_votes: 2,
            reward_per_counted_vote: 0,
            pay_abstain: false,
        }
    }

    /// Default canonical pool once the QA v2 rules are active and no `qa_pool_config` has been
    /// committed: as [`Self::canonical_default`], but only accounts with at least
    /// [`CANONICAL_V2_MIN_VOTER_STAKE`] BOING bonded may vote, and 3 counted votes are needed.
    /// With no stake gate and a 2-vote quorum, a deployer could approve their own Unsure deploy
    /// from two funded side accounts.
    pub fn canonical_default_v2() -> Self {
        Self {
            min_voter_stake: CANONICAL_V2_MIN_VOTER_STAKE,
            validators_only: true,
            min_quorum_votes: 3,
            ..Self::canonical_default()
        }
    }

    /// Parse administrator hex strings to account IDs (invalid entries skipped).
    pub fn administrator_accounts(&self) -> Vec<AccountId> {
        self.administrators
            .iter()
            .filter_map(|s| parse_account_hex(s))
            .collect()
    }

    /// Whether new Unsure items may be enqueued (governance + capacity policy).
    pub fn accepts_new_pending(&self) -> bool {
        if self.max_pending_items == 0 {
            return false;
        }
        self.public_membership || self.dev_open_voting || !self.administrator_accounts().is_empty()
    }

    /// Membership gate (ignores stake and deployer conflict). Used by the in-memory pool.
    pub fn voter_may_vote(&self, voter: AccountId) -> bool {
        self.voter_eligibility(voter, None, None).is_ok()
    }

    /// Full eligibility: membership, optional min stake, deployer cannot vote on their own item.
    pub fn voter_eligibility(
        &self,
        voter: AccountId,
        deployer: Option<AccountId>,
        voter_stake: Option<u128>,
    ) -> Result<(), QaVoterIneligible> {
        if let Some(d) = deployer {
            if d == voter {
                return Err(QaVoterIneligible::DeployerConflict);
            }
        }
        if self.public_membership {
            if self.min_voter_stake > 0 {
                let stake = voter_stake.unwrap_or(0);
                if stake < self.min_voter_stake {
                    return Err(QaVoterIneligible::InsufficientStake);
                }
            }
            return Ok(());
        }
        let admins = self.administrator_accounts();
        if self.dev_open_voting && admins.is_empty() {
            return Ok(());
        }
        if admins.contains(&voter) {
            return Ok(());
        }
        Err(QaVoterIneligible::NotMember)
    }

    /// Effective electorate size for quorum math.
    /// Public membership uses `min_quorum_votes` as the denominator (not an unbounded public set).
    pub fn effective_electorate_size(&self) -> usize {
        if self.public_membership {
            return (self.min_quorum_votes as usize).max(1);
        }
        let admins = self.administrator_accounts();
        if self.dev_open_voting && admins.is_empty() {
            1
        } else {
            admins.len().max(1)
        }
    }

    /// Allow/Reject/Pending from counted votes (Abstain already excluded from `allow`/`reject`).
    ///
    /// For public membership, `min_quorum_votes` is a **hard floor** (not only the electorate
    /// denominator). With `quorum_fraction = 0.5` and `min_quorum_votes = 3`, two votes used to
    /// meet quorum (`2/3 ≥ 0.5`); they no longer do (audit #61 item 42).
    pub fn quorum_decision(&self, allow: usize, reject: usize) -> QaQuorumDecision {
        let total = allow.saturating_add(reject);
        if total == 0 {
            return QaQuorumDecision::Pending;
        }
        if self.public_membership && total < self.min_quorum_votes as usize {
            return QaQuorumDecision::Pending;
        }
        let electorate = self.effective_electorate_size().max(1);
        if (total as f64 / electorate as f64) < self.quorum_fraction {
            return QaQuorumDecision::Pending;
        }
        let allow_ratio = allow as f64 / total as f64;
        let reject_ratio = reject as f64 / total as f64;
        if allow_ratio >= self.allow_threshold_fraction {
            return QaQuorumDecision::Allow;
        }
        if reject_ratio >= self.reject_threshold_fraction {
            return QaQuorumDecision::Reject;
        }
        QaQuorumDecision::Pending
    }

    /// Reject configs that would silently disable review or break quorum math (issue #61 item 43).
    ///
    /// Call after deserialize (RPC / CLI / governance apply) before installing the config.
    pub fn validate(&self) -> Result<(), String> {
        fn frac_ok(name: &str, v: f64) -> Result<(), String> {
            if !v.is_finite() || v <= 0.0 || v > 1.0 {
                return Err(format!("{name} must be finite and in (0, 1] (got {v})"));
            }
            Ok(())
        }
        frac_ok("quorum_fraction", self.quorum_fraction)?;
        frac_ok("allow_threshold_fraction", self.allow_threshold_fraction)?;
        frac_ok("reject_threshold_fraction", self.reject_threshold_fraction)?;

        if self.review_window_secs == 0
            && matches!(self.default_on_expiry, QaPoolExpiryPolicy::Allow)
        {
            return Err(
                "review_window_secs=0 with default_on_expiry=allow would immediately allow every Unsure deploy"
                    .into(),
            );
        }

        if self.public_membership && self.min_quorum_votes == 0 {
            return Err("public_membership requires min_quorum_votes >= 1".into());
        }

        // Cap reward so a mis-set governance value cannot drain the treasury in one vote.
        const MAX_REWARD_PER_COUNTED_VOTE: u128 = 1_000_000;
        if self.reward_per_counted_vote > MAX_REWARD_PER_COUNTED_VOTE {
            return Err(format!(
                "reward_per_counted_vote must be <= {MAX_REWARD_PER_COUNTED_VOTE} (got {})",
                self.reward_per_counted_vote
            ));
        }

        Ok(())
    }
}

/// Outcome of [`QaPoolGovernanceConfig::quorum_decision`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QaQuorumDecision {
    Pending,
    Allow,
    Reject,
}

/// Why a voter cannot cast a QA pool vote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QaVoterIneligible {
    NotMember,
    DeployerConflict,
    InsufficientStake,
}

fn parse_account_hex(s: &str) -> Option<AccountId> {
    let s = s.trim();
    let s = s.strip_prefix("0x").unwrap_or(s);
    let bytes = hex::decode(s).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Some(AccountId(arr))
}

/// Governance proposal key for [`QaPoolGovernanceConfig`] JSON (`target_value`).
pub const GOVERNANCE_QA_POOL_CONFIG_KEY: &str = "qa_pool_config";

/// Deserialize pool config from JSON bytes (e.g. governance execution or `qa_pool_config.json`).
pub fn qa_pool_config_from_json(bytes: &[u8]) -> Result<QaPoolGovernanceConfig, serde_json::Error> {
    serde_json::from_slice(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_default_v2_gates_stake_and_needs_three_votes() {
        let c = QaPoolGovernanceConfig::canonical_default_v2();
        assert!(c.validate().is_ok());
        assert!(c.public_membership);
        let voter = AccountId::from_bytes([7u8; 32]);
        let deployer = AccountId::from_bytes([8u8; 32]);
        assert_eq!(
            c.voter_eligibility(voter, Some(deployer), Some(0)),
            Err(QaVoterIneligible::InsufficientStake),
            "a fresh funded account cannot vote"
        );
        assert!(c
            .voter_eligibility(voter, Some(deployer), Some(CANONICAL_V2_MIN_VOTER_STAKE))
            .is_ok());
        assert_eq!(c.quorum_decision(2, 0), QaQuorumDecision::Pending);
        assert_eq!(c.quorum_decision(3, 0), QaQuorumDecision::Allow);
        // Everything else matches the v1 default.
        let v1 = QaPoolGovernanceConfig::canonical_default();
        assert_eq!(
            QaPoolGovernanceConfig {
                min_voter_stake: v1.min_voter_stake,
                validators_only: false,
                min_quorum_votes: v1.min_quorum_votes,
                ..c
            },
            v1
        );
    }

    #[test]
    fn production_accepts_with_public_membership() {
        let c = QaPoolGovernanceConfig::production_default();
        assert!(c.accepts_new_pending());
        assert!(c.public_membership);
        assert_eq!(c.min_voter_stake, 1);
        // Stake gate: zero stake is ineligible under production defaults.
        assert_eq!(
            c.voter_eligibility(AccountId::from_bytes([9u8; 32]), None, Some(0)),
            Err(QaVoterIneligible::InsufficientStake)
        );
        assert!(c
            .voter_eligibility(AccountId::from_bytes([9u8; 32]), None, Some(1))
            .is_ok());
        assert_eq!(c.effective_electorate_size(), 3);
    }

    #[test]
    fn public_membership_requires_min_quorum_votes_floor() {
        let c = QaPoolGovernanceConfig::production_default();
        // Two Allow votes used to pass with electorate=3 and quorum_fraction=0.5.
        assert_eq!(c.quorum_decision(2, 0), QaQuorumDecision::Pending);
        assert_eq!(c.quorum_decision(3, 0), QaQuorumDecision::Allow);
        assert_eq!(c.quorum_decision(0, 3), QaQuorumDecision::Reject);
        assert_eq!(c.quorum_decision(2, 1), QaQuorumDecision::Allow);
    }

    #[test]
    fn development_accepts_with_open_voting() {
        let c = QaPoolGovernanceConfig::development_default();
        assert!(c.accepts_new_pending());
        assert!(!c.public_membership);
    }

    #[test]
    fn deployer_cannot_vote_on_own_item() {
        let c = QaPoolGovernanceConfig::production_default();
        let d = AccountId::from_bytes([1u8; 32]);
        assert_eq!(
            c.voter_eligibility(d, Some(d), Some(0)),
            Err(QaVoterIneligible::DeployerConflict)
        );
    }

    #[test]
    fn min_stake_gate() {
        let mut c = QaPoolGovernanceConfig::production_default();
        c.min_voter_stake = 100;
        let v = AccountId::from_bytes([2u8; 32]);
        assert_eq!(
            c.voter_eligibility(v, None, Some(0)),
            Err(QaVoterIneligible::InsufficientStake)
        );
        assert!(c.voter_eligibility(v, None, Some(100)).is_ok());
    }

    #[test]
    fn defaults_pass_validate() {
        QaPoolGovernanceConfig::production_default()
            .validate()
            .unwrap();
        QaPoolGovernanceConfig::development_default()
            .validate()
            .unwrap();
        QaPoolGovernanceConfig::default().validate().unwrap();
    }

    #[test]
    fn validate_rejects_zero_window_allow_expiry() {
        let mut c = QaPoolGovernanceConfig::production_default();
        c.review_window_secs = 0;
        c.default_on_expiry = QaPoolExpiryPolicy::Allow;
        assert!(c.validate().is_err());
        c.default_on_expiry = QaPoolExpiryPolicy::Reject;
        assert!(c.validate().is_ok());
    }

    #[test]
    fn validate_rejects_bad_fractions_and_reward_cap() {
        let mut c = QaPoolGovernanceConfig::production_default();
        c.quorum_fraction = 0.0;
        assert!(c.validate().is_err());
        c.quorum_fraction = 0.5;
        c.allow_threshold_fraction = f64::NAN;
        assert!(c.validate().is_err());
        c.allow_threshold_fraction = 2.0 / 3.0;
        c.reward_per_counted_vote = 1_000_001;
        assert!(c.validate().is_err());
    }
}
