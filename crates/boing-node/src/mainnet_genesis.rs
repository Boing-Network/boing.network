//! Mainnet beta (chain 6914): pinned genesis spec and launch rails.
//!
//! Before this module a node started with `BOING_CHAIN_ID=6914` got no preset and ran on dev
//! defaults (genesis funded from the local validator key, no QA policy, equivocation slashing on).
//! Now chain 6914 has a preset built from `crates/boing-node/config/genesis.mainnet-6914.json` (compiled in;
//! `BOING_MAINNET_GENESIS_FILE` overrides it for the key-ceremony rehearsal) and the node refuses to
//! start unless:
//!
//! * the genesis file is finalized (no `CEREMONY:` placeholder accounts) and allocates exactly
//!   [`boing_tokenomics::INITIAL_SUPPLY`];
//! * the beta rails hold (see [`check_mainnet_beta_rails`]): exactly one static validator, the
//!   genesis one; no open / stake validator set; block-sync pinned to trusted peers; slashing,
//!   governance txs, the bridge and media blobs off; no env/CLI override of the pinned consensus gates.
//!
//! Lifting a rail is a code change and a new release, never an env flag (security review 2026-11,
//! "Mainnet beta safety rails").

use boing_execution::ExecutionHistory;
use boing_primitives::AccountId;
use boing_tokenomics::{NetworkFeePolicy, INITIAL_SUPPLY};
use serde::Deserialize;

use crate::network_preset::{GenesisSpec, NetworkPreset, BOING_MAINNET_CHAIN_ID};

/// Compiled-in genesis file. Finalized by the key ceremony (accounts filled in) in the release that
/// launches mainnet.
pub const MAINNET_GENESIS_JSON: &str = include_str!("../config/genesis.mainnet-6914.json");

/// QA rule registry committed into state at genesis: the canonical registry plus the BLAKE3 hashes
/// of native CP pool templates v1–v11 and of the v1 pair directory and create-and-seed factory, so
/// only v12 pools (on-chain fee cap) can be deployed (review C3, L3, M2, H4).
pub const MAINNET_BETA_QA_REGISTRY_JSON: &str =
    include_str!("../config/qa_registry.mainnet-beta.json");

/// QA pool config committed into state at genesis: public review off (`public_membership: false`,
/// no administrators, empty queue). With canonical QA on, an Unsure deploy is then rejected. Under
/// the protocol default any two funded accounts other than the deployer decide a review, so a
/// deployer could approve their own Unsure deploy with two fresh accounts (internal review 2026-11,
/// QG-1). Fixed bytes on purpose: they are part of the genesis state root.
pub const MAINNET_BETA_QA_POOL_CONFIG_JSON: &str =
    include_str!("../config/qa_pool_config.mainnet-beta.json");

/// Path override for the genesis file (rehearsals; the published release pins the compiled-in one).
pub const MAINNET_GENESIS_FILE_ENV: &str = "BOING_MAINNET_GENESIS_FILE";

/// Prefix marking an account not yet produced by the key ceremony.
pub const CEREMONY_PLACEHOLDER_PREFIX: &str = "CEREMONY:";

/// Env vars that would move a pinned mainnet consensus gate. Refused on chain 6914.
pub const MAINNET_PINNED_GATE_ENVS: &[&str] = &[
    "BOING_NETWORK_PRESET",
    "BOING_TX_V2_FROM",
    "BOING_BLOCK_SIGS_FROM",
    "BOING_MICRO_FEES_ACTIVATION_HEIGHT",
    "BOING_VM_HARDENING_ACTIVATION_HEIGHT",
    "BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT",
    "BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT",
    "BOING_QA_CANONICAL_ACTIVATION_HEIGHT",
    "BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT",
    "BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT",
    "BOING_CONSENSUS_V2_FROM",
    "BOING_VESTING_ACTIVATION_HEIGHT",
    "BOING_MULTISIG_ACTIVATION_HEIGHT",
    crate::network_preset::QA_V2_ACTIVATION_ENV,
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GenesisFile {
    chain_id: u64,
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    #[serde(default)]
    economics: Option<String>,
    validator: String,
    allocations: Vec<GenesisFileAllocation>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GenesisFileAllocation {
    label: String,
    account: String,
    /// Whole BOING (the mainnet ledger is in base units from genesis; converted on load).
    boing: u64,
}

/// One funded genesis account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainnetAllocation {
    pub label: String,
    pub account: AccountId,
    pub boing: u64,
}

/// Parsed, validated mainnet genesis.
#[derive(Clone, Debug)]
pub struct MainnetGenesis {
    pub validator: AccountId,
    pub allocations: Vec<MainnetAllocation>,
    /// BLAKE3 of the genesis file bytes, logged at startup and published in the launch runbook so
    /// operators can confirm they run the same genesis.
    pub file_hash: [u8; 32],
}

fn parse_account(label: &str, raw: &str) -> Result<AccountId, String> {
    let s = raw.trim();
    let s = s.strip_prefix("0x").unwrap_or(s);
    let bytes = hex::decode(s).map_err(|e| format!("{label}: account is not hex ({e})"))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| format!("{label}: account must be 32 bytes"))?;
    Ok(AccountId(arr))
}

/// Label of the genesis staking reserve allocation.
pub const STAKING_RESERVE_LABEL: &str = "staking_reserve";
/// Account value in the genesis file that names the keyless staking reward pool
/// ([`boing_tokenomics::staking_reward_pool_account`]): no key ceremony, nobody can spend it.
pub const STAKING_REWARD_POOL_REF: &str = "PROTOCOL:staking_reward_pool";

/// Parse and validate a genesis file. Errors name every unfinished `CEREMONY:` entry.
pub fn parse_mainnet_genesis(json: &str) -> Result<MainnetGenesis, String> {
    let f: GenesisFile =
        serde_json::from_str(json).map_err(|e| format!("mainnet genesis JSON: {e}"))?;
    if f.chain_id != BOING_MAINNET_CHAIN_ID {
        return Err(format!(
            "mainnet genesis: chain_id is {}, expected {BOING_MAINNET_CHAIN_ID}",
            f.chain_id
        ));
    }
    let mut pending: Vec<String> = Vec::new();
    if f.validator.starts_with(CEREMONY_PLACEHOLDER_PREFIX) {
        pending.push("validator".into());
    }
    for a in &f.allocations {
        if a.account.starts_with(CEREMONY_PLACEHOLDER_PREFIX) {
            pending.push(a.label.clone());
        }
    }
    if !pending.is_empty() {
        return Err(format!(
            "mainnet genesis is not finalized: run the key ceremony and fill in {} (docs/MAINNET-BETA-LAUNCH-RUNBOOK.md §2)",
            pending.join(", ")
        ));
    }
    let validator = parse_account("validator", &f.validator)?;
    let reserved = [
        boing_tokenomics::PROTOCOL_TREASURY,
        boing_tokenomics::FEE_BURN_SINK,
        boing_primitives::bridge::bridge_escrow_account(),
        boing_primitives::vesting_escrow_account(),
        boing_tokenomics::staking_reward_pool_account(),
        crate::faucet::testnet_faucet_account_id(),
    ];
    let mut allocations = Vec::with_capacity(f.allocations.len());
    let mut total: u128 = 0;
    for a in &f.allocations {
        if a.boing == 0 {
            return Err(format!("{}: allocation must be > 0", a.label));
        }
        let pool_ref = a.account.trim() == STAKING_REWARD_POOL_REF;
        if (a.label == STAKING_RESERVE_LABEL) != pool_ref {
            return Err(format!(
                "{}: the {STAKING_RESERVE_LABEL} allocation (and only it) must use account \"{STAKING_REWARD_POOL_REF}\" (keyless reward pool)",
                a.label
            ));
        }
        let account = if pool_ref {
            boing_tokenomics::staking_reward_pool_account()
        } else {
            parse_account(&a.label, &a.account)?
        };
        if !pool_ref && reserved.contains(&account) {
            return Err(format!(
                "{}: account is a keyless protocol / testnet account",
                a.label
            ));
        }
        if account == validator {
            return Err(format!(
                "{}: the validator key must not hold a genesis allocation (its rewards are labelled staking reserve)",
                a.label
            ));
        }
        if allocations
            .iter()
            .any(|x: &MainnetAllocation| x.label == a.label)
        {
            return Err(format!("duplicate label {}", a.label));
        }
        if allocations
            .iter()
            .any(|x: &MainnetAllocation| x.account == account)
        {
            return Err(format!("{}: account used twice", a.label));
        }
        total += u128::from(a.boing);
        allocations.push(MainnetAllocation {
            label: a.label.clone(),
            account,
            boing: a.boing,
        });
    }
    if total != INITIAL_SUPPLY {
        return Err(format!(
            "mainnet genesis allocates {total} BOING, expected exactly {INITIAL_SUPPLY}"
        ));
    }
    let mut h = boing_primitives::hasher();
    h.update(json.as_bytes());
    Ok(MainnetGenesis {
        validator,
        allocations,
        file_hash: *h.finalize().as_bytes(),
    })
}

/// Load the genesis from [`MAINNET_GENESIS_FILE_ENV`] or the compiled-in file.
pub fn load_mainnet_genesis() -> Result<MainnetGenesis, String> {
    match std::env::var(MAINNET_GENESIS_FILE_ENV) {
        Ok(path) if !path.trim().is_empty() => {
            let json = std::fs::read_to_string(path.trim())
                .map_err(|e| format!("{MAINNET_GENESIS_FILE_ENV}={path}: {e}"))?;
            parse_mainnet_genesis(&json)
        }
        _ => parse_mainnet_genesis(MAINNET_GENESIS_JSON),
    }
}

/// Per-call interpreter gas budget on mainnet. The up-front VM fee check reserves the fee for this
/// much gas: 10M × 10^12 base units × 1% (micro fee) = 0.1 BOING. The heaviest measured DEX op
/// (v2 factory `create_pool`) uses ~3.8M; a v12 swap or add-liquidity ~0.27M. A reference-NFT
/// `mint_batch` fits ~140 tokens per call (the 500 max needs ~33M).
pub const MAINNET_CONTRACT_CALL_GAS_LIMIT: u64 = 10_000_000;

/// Mainnet runs every current rule from genesis, except equivocation slashing, which stays off
/// until votes are bound to the view (review H1). Canonical on-chain QA is on from genesis so the
/// committed v12-only registry governs block execution.
pub fn mainnet_history() -> ExecutionHistory {
    ExecutionHistory {
        chain_id: BOING_MAINNET_CHAIN_ID,
        fee_eras: Vec::new(),
        current_from: 0,
        failed_tx_fee_from: 0,
        tx_v2_from: 0,
        block_sigs_from: 0,
        registration_proof_v2_from: 0,
        security_v4_from: 0,
        base_units_from: 0,
        native_value_from: 0,
        micro_fees_from: 0,
        vm_hardening_from: 0,
        equivocation_slash_from: u64::MAX,
        vm_jump_strict_from: 0,
        qa_canonical_from: Some(0),
        vm_gas_upfront_from: Some(0),
        contract_call_gas_limit: Some(MAINNET_CONTRACT_CALL_GAS_LIMIT),
        // Native vesting from genesis: bug bounty awards (36 monthly payments) and the team
        // allocation can be locked on chain instead of by custody (docs/BOING-NATIVE-VESTING.md).
        vesting_from: Some(0),
        // Native multisig stays off in the beta: it gets its own review and a release that sets
        // a height (docs/BOING-NATIVE-MULTISIG.md).
        multisig_from: None,
        // QA v2 rules stay off in the beta until a release sets a height (the beta already commits
        // a review-off pool config and an exact-hash v12-only DEX registry at genesis).
        qa_v2_from: None,
        qa_v2_min_voter_stake: None,
        bls_aggregate_resolve_refused_from: Some(0),
        // Staking reward pool from genesis: the 500M staking reserve sits in the keyless pool
        // account and is paid monthly by validator uptime (docs/BOING-STAKING-REWARD-POOL.md).
        // `mainnet_preset` excludes the team-run genesis validator from payouts.
        reward_pool: Some(boing_tokenomics::RewardPoolRule {
            from: 0,
            excluded: Vec::new(),
        }),
    }
}

/// Genesis state: allocations in base units plus the committed beta QA registry.
pub fn mainnet_genesis_spec(g: &MainnetGenesis) -> GenesisSpec {
    GenesisSpec {
        proposer: g.validator,
        allocations: g
            .allocations
            .iter()
            .map(|a| {
                (
                    a.account,
                    u128::from(a.boing) * boing_primitives::BASE_UNITS_PER_BOING,
                )
            })
            .collect(),
        qa_registry_json: Some(MAINNET_BETA_QA_REGISTRY_JSON.as_bytes().to_vec()),
        qa_pool_config_json: Some(MAINNET_BETA_QA_POOL_CONFIG_JSON.as_bytes().to_vec()),
    }
}

pub fn mainnet_preset(g: &MainnetGenesis) -> NetworkPreset {
    NetworkPreset {
        chain_id: BOING_MAINNET_CHAIN_ID,
        anchors: vec![g.validator],
        genesis: mainnet_genesis_spec(g),
        history: {
            let mut h = mainnet_history();
            if let Some(r) = h.reward_pool.as_mut() {
                r.excluded = vec![g.validator];
            }
            h
        },
        // BN-155: 100% of gas to the treasury, micro execution fee (same policy as testnet today).
        fee_policy: Some(NetworkFeePolicy::micro_fee_default()),
        media_blobs_from: None,
        media_blobs_phase7_cap_from: None,
        storage_tree_v2_from: Some(0),
        account_tree_v3_from: Some(0),
        blake3_opcode_from: None,
        blobs_root_header_from: None,
        anchor_rotation: None,
    }
}

/// Startup configuration checked against the beta rails.
#[derive(Clone, Debug, Default)]
pub struct BetaRailsInput {
    pub validators: Vec<AccountId>,
    pub open_validator_set: bool,
    pub stake_validator_set: bool,
    pub vrf_leader_election: bool,
    /// P2P enabled and `BOING_SYNC_TRUSTED_PEERS` empty.
    pub p2p_without_sync_trusted_peers: bool,
    pub liveness_slash_from: Option<u64>,
    pub governance_consensus_from: Option<u64>,
    pub blake3_opcode_from: Option<u64>,
    pub bridge_from: Option<u64>,
    pub media_blobs_from: Option<u64>,
    /// Pinned gate env vars / CLI flags that are set (names, for the error message).
    pub gate_overrides: Vec<String>,
}

/// Refuse to start chain 6914 outside the beta rails. Returns every violation at once.
pub fn check_mainnet_beta_rails(g: &MainnetGenesis, cfg: &BetaRailsInput) -> Result<(), String> {
    let mut errs: Vec<String> = Vec::new();
    if cfg.validators != [g.validator] {
        errs.push(format!(
            "exactly one validator is allowed and it must be the genesis validator {} (got {} configured); \
             multi-validator consensus has open fork/slashing findings (C2, H1, H3)",
            hex::encode(g.validator.0),
            cfg.validators.len()
        ));
    }
    if cfg.open_validator_set {
        errs.push("open validator set must be off".into());
    }
    if cfg.stake_validator_set {
        errs.push("stake-weighted validator set must be off".into());
    }
    if cfg.vrf_leader_election {
        errs.push("leader election must be round_robin".into());
    }
    if cfg.p2p_without_sync_trusted_peers {
        errs.push(
            "BOING_SYNC_TRUSTED_PEERS must list the validator / bootnode peer ids (catch-up blocks carry no commit certificate, C1)"
                .into(),
        );
    }
    for (name, v) in [
        ("liveness slashing", cfg.liveness_slash_from),
        ("governance consensus txs", cfg.governance_consensus_from),
        ("Blake3 opcode", cfg.blake3_opcode_from),
        ("Base bridge", cfg.bridge_from),
        ("media blobs", cfg.media_blobs_from),
    ] {
        if let Some(h) = v {
            errs.push(format!(
                "{name} must stay off during the beta (activation height {h} configured)"
            ));
        }
    }
    if !cfg.gate_overrides.is_empty() {
        errs.push(format!(
            "pinned mainnet consensus gates cannot be overridden: unset {}",
            cfg.gate_overrides.join(", ")
        ));
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "refusing to start mainnet beta (chain {BOING_MAINNET_CHAIN_ID}):\n  - {}",
            errs.join("\n  - ")
        ))
    }
}

/// Names of [`MAINNET_PINNED_GATE_ENVS`] that are set (non-empty) in this process.
pub fn set_pinned_gate_envs() -> Vec<String> {
    MAINNET_PINNED_GATE_ENVS
        .iter()
        .filter(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
        .map(|k| (*k).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(b: u8) -> String {
        hex::encode([b; 32])
    }

    /// The committed file with every ceremony placeholder replaced by a distinct account.
    fn finalized_json() -> String {
        let mut v: serde_json::Value = serde_json::from_str(MAINNET_GENESIS_JSON).unwrap();
        v["validator"] = serde_json::Value::String(acct(0xAA));
        for (i, a) in v["allocations"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            if a["label"] != STAKING_RESERVE_LABEL {
                a["account"] = serde_json::Value::String(acct(0x10 + i as u8));
            }
        }
        v.to_string()
    }

    #[test]
    fn committed_file_is_well_formed_but_not_finalized() {
        let err = parse_mainnet_genesis(MAINNET_GENESIS_JSON).unwrap_err();
        assert!(err.contains("not finalized"), "{err}");
        assert!(
            err.contains("validator") && err.contains("team_partner_vest_m48"),
            "{err}"
        );
    }

    #[test]
    fn committed_file_matches_locked_economics() {
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let by = |l: &str| g.allocations.iter().find(|a| a.label == l).unwrap().boing;
        assert_eq!(by("staking_reserve"), 500_000_000);
        assert_eq!(by("treasury"), 190_000_000);
        assert_eq!(
            by("operations"),
            10_000_000,
            "1% operations, carved from the treasury"
        );
        assert_eq!(
            by("community_quests") + by("community_bug_bounty") + by("community_grants"),
            150_000_000
        );
        let team: u64 = g
            .allocations
            .iter()
            .filter(|a| a.label.starts_with("team_"))
            .map(|a| a.boing)
            .sum();
        assert_eq!(team, 150_000_000);
        let nico: u64 = g
            .allocations
            .iter()
            .filter(|a| a.label.starts_with("team_nico_"))
            .map(|a| a.boing)
            .sum();
        assert_eq!(nico * 2, team, "team split is equal");
    }

    #[test]
    fn genesis_spec_is_base_units_and_carries_qa_registry() {
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let spec = mainnet_genesis_spec(&g);
        assert_eq!(spec.proposer, g.validator);
        let total: u128 = spec.allocations.iter().map(|(_, b)| *b).sum();
        assert_eq!(
            total,
            INITIAL_SUPPLY * boing_primitives::BASE_UNITS_PER_BOING
        );
        let reg = boing_qa::rule_registry_from_json(spec.qa_registry_json.as_ref().unwrap())
            .expect("registry parses");
        reg.validate().expect("registry valid");
    }

    #[test]
    fn genesis_qa_pool_config_turns_public_review_off() {
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let spec = mainnet_genesis_spec(&g);
        let cfg = boing_qa::qa_pool_config_from_json(spec.qa_pool_config_json.as_ref().unwrap())
            .expect("pool config parses");
        cfg.validate().expect("pool config valid");
        assert!(!cfg.public_membership && !cfg.dev_open_voting);
        assert!(cfg.administrators.is_empty());
        assert!(
            !cfg.accepts_new_pending(),
            "no Unsure review queue on the beta"
        );
    }

    /// QG-1 end to end: on the mainnet rules an Unsure deploy ("other" with no description) is
    /// rejected in the block, not queued for a review two sock-puppet accounts could approve.
    #[test]
    fn unsure_deploy_is_rejected_on_mainnet_rules() {
        use boing_primitives::{
            AccessList, Account, AccountState, Transaction, TransactionPayload,
            BASE_UNITS_PER_BOING,
        };
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let spec = mainnet_genesis_spec(&g);
        let mut state = boing_state::StateStore::new();
        state.qa_policy_mut().registry_json = spec.qa_registry_json.clone();
        state.qa_policy_mut().pool_config_json = spec.qa_pool_config_json.clone();
        let deployer = AccountId([0x42; 32]);
        state.insert(Account {
            id: deployer,
            state: AccountState {
                balance: 1_000 * BASE_UNITS_PER_BOING,
                ..Default::default()
            },
        });
        let mut exec = boing_execution::BlockExecutor::new();
        exec.set_fee_policy(NetworkFeePolicy::micro_fee_default());
        exec.set_execution_history(Some(mainnet_history()));
        let deploy = Transaction {
            nonce: 0,
            sender: deployer,
            payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: vec![0x00],
                purpose_category: "other".into(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        let (_, r) = exec
            .execute_block(1, 1, &[deploy], &mut state, g.validator)
            .unwrap();
        assert!(
            !r[0].success,
            "Unsure deploy must not be queued or installed"
        );
        let err = r[0].error.as_deref().unwrap_or("");
        assert!(err.contains("public QA membership off"), "{err}");
    }

    #[test]
    fn mainnet_call_budget_and_upfront_reserve() {
        let mut exec = boing_execution::BlockExecutor::new();
        exec.set_fee_policy(NetworkFeePolicy::micro_fee_default());
        exec.set_execution_history(Some(mainnet_history()));
        assert_eq!(exec.vm().call_gas_limit(), MAINNET_CONTRACT_CALL_GAS_LIMIT);
        let call = boing_primitives::TransactionPayload::ContractCall {
            contract: AccountId([1; 32]),
            calldata: vec![],
        };
        let max = exec.vm().max_vm_gas(&call).unwrap();
        // The up-front reserve for a contract call is 0.1 BOING at the micro fee.
        assert_eq!(
            exec.network_fee_at(max, &call, 1),
            boing_primitives::BASE_UNITS_PER_BOING / 10
        );
    }

    #[test]
    fn rejects_bad_files() {
        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][0]["boing"] = serde_json::json!(500_000_001u64);
        assert!(parse_mainnet_genesis(&v.to_string())
            .unwrap_err()
            .contains("expected exactly"));

        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["chain_id"] = serde_json::json!(6913);
        assert!(parse_mainnet_genesis(&v.to_string()).is_err());

        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][2]["account"] = v["allocations"][1]["account"].clone();
        assert!(parse_mainnet_genesis(&v.to_string())
            .unwrap_err()
            .contains("used twice"));

        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][1]["account"] =
            serde_json::Value::String(boing_tokenomics::PROTOCOL_TREASURY_HEX.into());
        assert!(parse_mainnet_genesis(&v.to_string())
            .unwrap_err()
            .contains("keyless"));

        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][1]["account"] = v["validator"].clone();
        assert!(parse_mainnet_genesis(&v.to_string()).is_err());

        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["surprise"] = serde_json::json!(1);
        assert!(parse_mainnet_genesis(&v.to_string()).is_err());
    }

    #[test]
    fn staking_reserve_is_the_keyless_reward_pool() {
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let pool = g
            .allocations
            .iter()
            .find(|a| a.label == STAKING_RESERVE_LABEL)
            .unwrap();
        assert_eq!(
            pool.account,
            boing_tokenomics::staking_reward_pool_account()
        );
        let preset = mainnet_preset(&g);
        let rule = preset.history.reward_pool.as_ref().expect("pool on");
        assert_eq!(rule.from, 0);
        assert_eq!(
            rule.excluded,
            vec![g.validator],
            "team validator is not paid"
        );

        // The pool reference is only valid on the staking reserve, and the reserve must use it.
        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][1]["account"] = serde_json::json!(STAKING_REWARD_POOL_REF);
        assert!(parse_mainnet_genesis(&v.to_string()).is_err());
        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][0]["account"] = serde_json::Value::String(acct(0x77));
        assert!(parse_mainnet_genesis(&v.to_string()).is_err());
        let mut v: serde_json::Value = serde_json::from_str(&finalized_json()).unwrap();
        v["allocations"][1]["account"] = serde_json::Value::String(hex::encode(
            boing_tokenomics::staking_reward_pool_account().0,
        ));
        assert!(parse_mainnet_genesis(&v.to_string())
            .unwrap_err()
            .contains("keyless"));
    }

    #[test]
    fn history_runs_current_rules_with_equivocation_slashing_off() {
        let h = mainnet_history();
        assert!(h.fee_era_at(0).is_none());
        assert!(h.security_v4_active(0) && h.vm_hardening_active(0) && h.vm_jump_strict_active(0));
        assert!(h.qa_canonical_active(0));
        assert!(h.vesting_active(0));
        assert!(!h.multisig_active(u64::MAX - 1));
        assert!(!h.equivocation_slash_active(u64::MAX - 1));
        assert_eq!(
            h.denomination_at(0),
            boing_primitives::Denomination::BaseUnits
        );
    }

    #[test]
    fn rails_accept_the_beta_config_and_list_every_violation() {
        let g = parse_mainnet_genesis(&finalized_json()).unwrap();
        let ok = BetaRailsInput {
            validators: vec![g.validator],
            ..Default::default()
        };
        check_mainnet_beta_rails(&g, &ok).unwrap();

        let bad = BetaRailsInput {
            validators: vec![g.validator, AccountId([7; 32])],
            open_validator_set: true,
            stake_validator_set: true,
            vrf_leader_election: true,
            p2p_without_sync_trusted_peers: true,
            liveness_slash_from: Some(1),
            governance_consensus_from: Some(1),
            blake3_opcode_from: Some(1),
            bridge_from: Some(1),
            media_blobs_from: Some(1),
            gate_overrides: vec!["BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT".into()],
        };
        let err = check_mainnet_beta_rails(&g, &bad).unwrap_err();
        for needle in [
            "exactly one validator",
            "open validator set",
            "stake-weighted",
            "round_robin",
            "BOING_SYNC_TRUSTED_PEERS",
            "liveness slashing",
            "governance",
            "Blake3",
            "Base bridge",
            "media blobs",
            "BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT",
        ] {
            assert!(err.contains(needle), "missing {needle}: {err}");
        }

        let wrong_validator = BetaRailsInput {
            validators: vec![AccountId([7; 32])],
            ..Default::default()
        };
        assert!(check_mainnet_beta_rails(&g, &wrong_validator).is_err());
    }
}
