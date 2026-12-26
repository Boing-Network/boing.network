//! Network presets: the genesis and historical execution rules a node needs to replay an existing
//! network from genesis with the current binary.
//!
//! The public testnet (chain 6913) predates some rule changes. Its blocks must keep their committed
//! hashes and state roots, so instead of rewriting history the node runs height-gated rule *eras*
//! (see [`boing_execution::ExecutionHistory`]) and uses the network's genesis allocation, whatever
//! the local validator key is. Other chains (local dev, mainnet) have no preset and use the current
//! rules from genesis.

use boing_execution::{ExecutionHistory, FeeEra};
use boing_primitives::AccountId;
use boing_tokenomics::{FeeRemainder, NetworkFeePolicy};

use crate::faucet;
use crate::node::BoingNode;

/// Public Boing testnet chain id.
pub const BOING_TESTNET_CHAIN_ID: u64 = 6913;
/// Boing mainnet chain id. Its preset comes from the pinned genesis file
/// ([`crate::mainnet_genesis`]); a node refuses to start on it until that file is finalized.
pub const BOING_MAINNET_CHAIN_ID: u64 = 6914;
/// Genesis proposer / bootstrap anchor of the public testnet.
pub const BOING_TESTNET_GENESIS_ACCOUNT: AccountId = AccountId([1u8; 32]);
/// Genesis balance of [`BOING_TESTNET_GENESIS_ACCOUNT`].
pub const BOING_TESTNET_GENESIS_BALANCE: u128 = 1_000_000;
/// First testnet height executed with treasury-first fees (heights 1..=26 used the legacy split).
pub const BOING_TESTNET_TREASURY_FEES_FROM: u64 = 27;
/// Testnet activation height of security fixes #2 (v2 chain-id signatures required for admission)
/// and #3 (failed txs pay the failed-tx fee). Below it the network runs the historical rules, so
/// replay from genesis stays exact.
pub const BOING_TESTNET_SECURITY_V2_FROM: u64 = 900;
/// Testnet activation height of security fixes #16 (blocks carry tx signatures and importers verify
/// them) and #14 (chain-bound validator registration proof). Below it history replays unchanged.
pub const BOING_TESTNET_SECURITY_V3_FROM: u64 = 920;
/// Testnet activation height of the 2026-10-17 security-review fixes #6 (sender-keyed name
/// commitments), #9 (no parallel transfer batch touching the fee recipient), #10 (open-validator
/// registry cap) and #11 (a jailed validator cannot exit before its jail ends). Chosen with a wide
/// margin above the tip at deploy time (~941; blocks are produced on demand).
pub const BOING_TESTNET_SECURITY_V4_FROM: u64 = 1_000;
/// Testnet height at which the native ledger switches from whole BOING to base units (18 decimals,
/// approved 2026-10-17): at the start of this block every balance, stake, pending unbond and validator
/// bond is multiplied by 10^18 once; from it fees use `GAS_PRICE_BASE_UNITS` and whole-BOING prices
/// (bond, name rent, faucet) are scaled. Chosen 50 blocks after the v4 gate, ~108 above the tip at
/// deploy time.
pub const BOING_TESTNET_BASE_UNITS_FROM: u64 = 1_050;
/// Testnet activation height of the native-value rules (approved 2026-10-17): contract calls may carry
/// native BOING (`ContractCallWithValue`, batch value steps) and contracts can read `CALLVALUE`,
/// `SELFBALANCE` / `BALANCE` and pay out with `NATIVE_TRANSFER`. Chosen ~80 blocks above the tip at
/// deploy time (~1067; blocks are produced on demand). Validators must run testnet-v0.1.18 before it.
pub const BOING_TESTNET_NATIVE_VALUE_FROM: u64 = 1_150;
/// Testnet height from which the reduced (micro) `execution_gas_fee_bps` is honored. Block 1188 (a
/// 20 BOING faucet transfer, 2026-10-21) is the first block executed under the micro-fee rule, so a
/// node replaying from genesis must switch exactly here and use [`BOING_TESTNET_EXECUTION_GAS_FEE_BPS`]
/// (the policy the live network runs). Setting only the height, or only the policy, replays wrong roots.
pub const BOING_TESTNET_MICRO_FEES_FROM: u64 = 1_188;
/// `execution_gas_fee_bps` of the live testnet fee policy (`NetworkFeePolicy::micro_fee_default()`;
/// 100 bps = 1% of the full gas schedule), in force from [`BOING_TESTNET_MICRO_FEES_FROM`].
pub const BOING_TESTNET_EXECUTION_GAS_FEE_BPS: u16 = 100;
/// Testnet activation height of media blobs (`PutBlob` / `BlobAnnounce`); consensus, never change.
pub const BOING_TESTNET_MEDIA_BLOBS_FROM: u64 = 1_200;
/// Testnet activation height of the Phase 7 raised blob size cap; consensus, never change.
pub const BOING_TESTNET_MEDIA_BLOBS_PHASE7_CAP_FROM: u64 = 1_306;

/// Testnet activation height of the VM hardening rules (audit #61 items 3, 22, 23: init-code
/// runtime QA, memory-expansion gas, operand-stack cap). Tip at release ~1.4k; blocks are only
/// produced on transactions, so 1500 is reachable while leaving operators time to upgrade. `BOING_VM_HARDENING_ACTIVATION_HEIGHT` / the CLI
/// flag override it; once reached it is consensus, never change.
pub const BOING_TESTNET_VM_HARDENING_FROM: u64 = 1_500;
/// Testnet storage tree v2 (deep per-contract storage commitment) from this height. ONE-WAY:
/// never lower or remove once the live chain passes it. Override: `BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT`.
pub const BOING_TESTNET_STORAGE_TREE_V2_FROM: u64 = 1_500;
/// Testnet account tree v3 (deep account commitment) from this height; same block as storage v2
/// (one full state-root rebuild covers both). ONE-WAY. Override: `BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT`.
pub const BOING_TESTNET_ACCOUNT_TREE_V3_FROM: u64 = 1_500;
/// Testnet activation of consensus-ordered equivocation slashing (#125). Tip at v0.1.22 release
/// was 1506; blocks are produced only on transactions, so 1600 is near yet leaves upgrade time.
/// ONE-WAY once reached. Override: `BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT`.
pub const BOING_TESTNET_EQUIVOCATION_SLASH_FROM: u64 = 1_600;
/// Testnet activation of the strict-jump rules (#147: taken out-of-range `JumpI` faults,
/// `NativeAmountExceedsU128`). Same block as equivocation slashing. ONE-WAY once reached.
/// Override: `BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT`.
pub const BOING_TESTNET_VM_JUMP_STRICT_FROM: u64 = 1_600;
/// Testnet activation of the canonical on-chain QA policy (v0.1.23): block execution uses the
/// committed QA policy (protocol default + executed on-chain governance) instead of each node's
/// `--qa-registry`; Unsure deploys go to the canonical public QA pool
/// (`QaPoolGovernanceConfig::canonical_default`, v0.1.24: open voting, 2-vote quorum, caps, 300-block
/// expiry); in-contract `CREATE2` uses the registry's `max_bytecode_size`. Tip at v0.1.24 build: ~1522.
/// ONE-WAY once reached. Override: `BOING_QA_CANONICAL_ACTIVATION_HEIGHT` (`off` disables).
pub const BOING_TESTNET_QA_CANONICAL_FROM: u64 = 1_700;
/// Testnet activation of native vesting (`VestingCreate` / `VestingClaim`, payloads 44/45;
/// docs/BOING-NATIVE-VESTING.md), shipped in testnet-v0.1.28. Chosen 2026-12-07 with the tip at
/// 175,390: blocks are produced only on transactions (about 330 a day that week), so 2,310 blocks
/// is roughly one week for operators to upgrade (a busy period shortens it). ONE-WAY once reached.
/// Override: `BOING_VESTING_ACTIVATION_HEIGHT` (`off` disables).
pub const BOING_TESTNET_VESTING_FROM: u64 = 177_700;
/// QA v2 default-pool reviewer stake on the public testnet (whole BOING): the open-validator bond.
pub const BOING_TESTNET_QA_V2_MIN_VOTER_STAKE: u128 = 100;
/// Testnet upgrade of 2026-12 (chosen 2026-12-12): one height turns on up-front VM gas (VM-2),
/// the Blake3 opcode with fungible template v3, and `blobs_root` in the block header. Tip on
/// 2026-12-11 was ~194.6k at roughly 4k blocks a day; consensus v2 switches at 210,000, so 260,000
/// leaves about 12 days after that for operators to upgrade. Pinned here (not env) so every node
/// that runs the release agrees. ONE-WAY once reached.
pub const BOING_TESTNET_UPGRADE_2026_12_FROM: u64 = 260_000;
/// Testnet activation of native multisig (46–48) and the Base bridge (41/42 and the attestor key
/// tx 50). testnet-v0.1.35 pinned both at [`BOING_TESTNET_UPGRADE_2026_12_FROM`]; testnet-v0.1.36
/// moves them here (chosen 2026-12-13) because its hardening changes their rules: chain-side claim
/// caps, registered attestor keys, and the action hash in `MultisigApprove`. Every validator that
/// can propose must run v0.1.36 before 260,000 (a v0.1.35 proposer would include these txs from
/// 260,000), and every node before this height. ONE-WAY once reached.
pub const BOING_TESTNET_BRIDGE_MULTISIG_FROM: u64 = 300_000;
/// Testnet height from which tx 33 (`ResolveSlashAppealBlsAggregate`) fails in execution (audit
/// 2026-12-13, H1). Its BLS keys travel in the tx, so below this a block producer could decide any
/// slash appeal; the mempool already refuses it, but block import does not run the mempool check.
/// Was 260,000; moved down to just above the tip when testnet-v0.1.35 was prepared (tip 222,345 at
/// 2026-12-13 16:53 UTC, about 225,000 when the release is tagged). Safe because no committed block
/// at or above it carries a tx 33 (check before tagging). ONE-WAY once reached.
pub const BOING_TESTNET_TX33_REFUSED_FROM: u64 = 228_000;

/// First testnet height at which a block is invalid if any tx's nonce is not its sender's next
/// nonce (strict nonce rule, `ExecutionHistory::strict_nonce_from`). Set in `testnet-v0.1.38`;
/// every node must run it before this height.
pub const BOING_TESTNET_STRICT_NONCE_FROM: u64 = 340_000;

/// First block using execution safety rules. Earlier blocks retain their original rules.
pub const BOING_TESTNET_EXECUTION_SAFETY_FROM: u64 = 420_000;

/// Genesis block proposer plus the accounts funded at height 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenesisSpec {
    pub proposer: AccountId,
    pub allocations: Vec<(AccountId, u128)>,
    /// QA rule registry JSON committed into state at height 0 (mainnet beta: v12-only pools).
    /// `None` = protocol default registry.
    pub qa_registry_json: Option<Vec<u8>>,
    /// QA pool config JSON committed into state at height 0. `None` = protocol default
    /// ([`boing_qa::QaPoolGovernanceConfig::canonical_default`], public review). Mainnet beta: review
    /// off, so an Unsure deploy is rejected instead of being approved by any two funded accounts.
    pub qa_pool_config_json: Option<Vec<u8>>,
    /// Native vesting schedules created at height 0 (mainnet beta: High / Critical bug bounty
    /// awards owed before launch). Ids are assigned in order from 1; each amount is held by the
    /// keyless vesting escrow, exactly as if `creator` had sent a `VestingCreate`.
    pub vesting: Vec<GenesisVestingSchedule>,
}

/// One vesting schedule written into genesis state (see [`GenesisSpec::vesting`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenesisVestingSchedule {
    pub creator: AccountId,
    pub beneficiary: AccountId,
    /// Base units.
    pub amount: u128,
    pub terms: boing_primitives::VestingTerms,
}

/// Everything a node needs to follow a known network from genesis.
#[derive(Clone, Debug)]
pub struct NetworkPreset {
    pub chain_id: u64,
    /// Bootstrap validators (open-mode anchors) used when no validator list is configured.
    pub anchors: Vec<AccountId>,
    pub genesis: GenesisSpec,
    pub history: ExecutionHistory,
    /// Fee policy the network runs after its fee eras, used when the node has no policy of its own
    /// (no persisted `network_fee_config.json`, no `--network-fee-config`). It is applied in memory
    /// only, never persisted, so a later release can correct it. `None` = keep the node default.
    pub fee_policy: Option<NetworkFeePolicy>,
    /// Media blobs activation height (consensus). `BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT` / the CLI flag
    /// override it.
    pub media_blobs_from: Option<u64>,
    /// Phase 7 raised-cap activation height (consensus). `BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT`
    /// / the CLI flag override it.
    pub media_blobs_phase7_cap_from: Option<u64>,
    /// Storage tree v2 activation height (env/CLI still override).
    pub storage_tree_v2_from: Option<u64>,
    /// Account tree v3 activation height (env/CLI still override).
    pub account_tree_v3_from: Option<u64>,
    /// Blake3 VM opcode (`0x20`) + fungible template v3 activation height (consensus).
    /// `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT` / the CLI flag override it.
    pub blake3_opcode_from: Option<u64>,
    /// Scheduled replacement of [`Self::anchors`] (consensus). `BOING_ANCHOR_ROTATION` may set it on a
    /// network that pins none; it may not change a pinned one.
    pub anchor_rotation: Option<boing_state::AnchorRotation>,
    /// Header `blobs_root` (media blobs Phase 3) activation height (consensus).
    /// `BOING_BLOBS_ROOT_HEADER_ACTIVATION_HEIGHT` / the CLI flag override it.
    pub blobs_root_header_from: Option<u64>,
    /// Boing ↔ Base bridge activation height (consensus: admits tx 41/42). Bound to [`Self::chain_id`].
    /// `BOING_BRIDGE_ACTIVATION_HEIGHT` / the CLI flag may only repeat it.
    pub bridge_from: Option<u64>,
}

/// Historical execution eras of the public testnet, found by replaying every committed block
/// (`tests/testnet_replay.rs`):
///
/// * heights 1..=26: legacy 70/20/10 fee split (proposer / treasury / burn sink) with the integer
///   remainder credited to the proposer;
/// * heights 27..: current rules (100% of fees to the protocol treasury).
///
/// Every other rule change since genesis (parallel-transfer safety check, batch txs, open validator
/// set at 400, names at 640) already replays identically with the current code.
pub fn boing_testnet_history() -> ExecutionHistory {
    ExecutionHistory {
        chain_id: BOING_TESTNET_CHAIN_ID,
        fee_eras: vec![FeeEra {
            from_height: 0,
            policy: NetworkFeePolicy::legacy_proposer_split(),
            remainder: FeeRemainder::Validators,
        }],
        current_from: BOING_TESTNET_TREASURY_FEES_FROM,
        failed_tx_fee_from: BOING_TESTNET_SECURITY_V2_FROM,
        tx_v2_from: BOING_TESTNET_SECURITY_V2_FROM,
        block_sigs_from: BOING_TESTNET_SECURITY_V3_FROM,
        registration_proof_v2_from: BOING_TESTNET_SECURITY_V3_FROM,
        security_v4_from: BOING_TESTNET_SECURITY_V4_FROM,
        base_units_from: BOING_TESTNET_BASE_UNITS_FROM,
        native_value_from: BOING_TESTNET_NATIVE_VALUE_FROM,
        // Reduced execution_gas_fee_bps is honored from block 1188, the first block the live testnet
        // executed with the micro fee (policy in `boing_testnet_fee_policy`). Below it full historical
        // gas applies, so replay stays exact. `BOING_MICRO_FEES_ACTIVATION_HEIGHT` / the CLI override it.
        micro_fees_from: BOING_TESTNET_MICRO_FEES_FROM,
        vm_hardening_from: BOING_TESTNET_VM_HARDENING_FROM,
        equivocation_slash_from: BOING_TESTNET_EQUIVOCATION_SLASH_FROM,
        vm_jump_strict_from: BOING_TESTNET_VM_JUMP_STRICT_FROM,
        qa_canonical_from: Some(BOING_TESTNET_QA_CANONICAL_FROM),
        // Up-front VM gas (internal review 2026-11, VM-2): on from the 2026-12 testnet upgrade.
        vm_gas_upfront_from: Some(BOING_TESTNET_UPGRADE_2026_12_FROM),
        contract_call_gas_limit: None,
        // Native vesting from testnet-v0.1.28 (`BOING_VESTING_ACTIVATION_HEIGHT` overrides).
        vesting_from: Some(BOING_TESTNET_VESTING_FROM),
        // Native multisig: 300,000 from testnet-v0.1.36 (was 260,000 in v0.1.35).
        multisig_from: Some(BOING_TESTNET_BRIDGE_MULTISIG_FROM),
        // QA v2 rules (blocklist prefix match, scam patterns at instruction boundaries, stricter
        // default review pool): off until a release after v0.1.28 sets a height
        // (`BOING_QA_V2_ACTIVATION_HEIGHT` for rehearsals).
        qa_v2_from: None,
        // Reviewers in the QA v2 default pool need the 100 BOING open-validator bond here (the
        // faucet's validator grant covers it), not the 10,000 BOING stake-set minimum.
        qa_v2_min_voter_stake: Some(BOING_TESTNET_QA_V2_MIN_VOTER_STAKE),
        bls_aggregate_resolve_refused_from: Some(BOING_TESTNET_TX33_REFUSED_FROM),
        // Strict tx nonces from 340,000 (`testnet-v0.1.38`).
        strict_nonce_from: Some(BOING_TESTNET_STRICT_NONCE_FROM),
        execution_safety_from: Some(BOING_TESTNET_EXECUTION_SAFETY_FROM),
        reward_pool: None,
    }
}

/// Chain id from `BOING_CHAIN_ID` (None when unset: local dev, legacy signatures only).
pub fn configured_chain_id() -> Option<u64> {
    std::env::var("BOING_CHAIN_ID").ok()?.trim().parse().ok()
}

/// First height at which v2 (chain-id) signatures are required: `BOING_TX_V2_FROM`, else the
/// network history (testnet: [`BOING_TESTNET_SECURITY_V2_FROM`]), else 0 (new chains / mainnet:
/// from genesis).
pub fn tx_v2_from(history: Option<&ExecutionHistory>) -> u64 {
    if let Some(h) = std::env::var("BOING_TX_V2_FROM")
        .ok()
        .and_then(|s| s.trim().parse().ok())
    {
        return h;
    }
    history.map(|h| h.tx_v2_from).unwrap_or(0)
}

/// First height whose blocks must carry verified tx signatures: `BOING_BLOCK_SIGS_FROM`, else the
/// network history (testnet: [`BOING_TESTNET_SECURITY_V3_FROM`]), else 0 (new chains: genesis).
pub fn block_sigs_from(history: Option<&ExecutionHistory>) -> u64 {
    if let Some(h) = std::env::var("BOING_BLOCK_SIGS_FROM")
        .ok()
        .and_then(|s| s.trim().parse().ok())
    {
        return h;
    }
    history.map(|h| h.block_sigs_from).unwrap_or(0)
}

/// First height decided by consensus v2 (view-based BFT with locking and commit certificates,
/// security review 2026-11): `BOING_CONSENSUS_V2_FROM` (a height, or `off`), else 0 for mainnet and
/// new chains (from genesis), else `None` for another network with history (the public testnet
/// switches at a height scheduled in a release). Mainnet refuses to run without it (and pins the
/// env var: see `mainnet_genesis::MAINNET_PINNED_GATE_ENVS`).
/// Consensus v2 activation height of the public testnet, pinned in the release that schedules it
/// (see `docs/CONSENSUS-V2-TESTNET-ACTIVATION.md`). `None` = legacy consensus. Every testnet node
/// must run a release with the same value before the chain reaches it; `BOING_CONSENSUS_V2_FROM`
/// overrides it per node.
///
/// 2026-12-12: unscheduled again. The testnet's only anchor is the placeholder
/// [`BOING_TESTNET_GENESIS_ACCOUNT`] (`0x0101…01`), which has no signing key, and v2 counts only
/// anchor signatures. At 210,000 the anchor could build blocks but never sign a proposal, vote or
/// timeout, so the chain stalled at 209,999 with no v2 block or certificate anywhere. Reschedule
/// only after the anchor set is a key-bearing validator (see
/// `docs/CONSENSUS-V2-TESTNET-ACTIVATION.md`).
///
/// 2026-12-14: rescheduled at 280,000. Since the anchor rotation at 225,000 the only anchor is the
/// key-bearing `0x55bc…cce4`, which signs v2 proposals, votes and timeouts (1 of 1 quorum), so the
/// 210,000 stall cannot recur. 280,000 sits between the 260,000 upgrade and the 300,000 bridge
/// and multisig start, so each change can be watched on its own.
pub const BOING_TESTNET_CONSENSUS_V2_FROM: Option<u64> = Some(280_000);

pub fn consensus_v2_from(history: Option<&ExecutionHistory>) -> Result<Option<u64>, String> {
    resolve_consensus_v2_from(
        history,
        std::env::var("BOING_CONSENSUS_V2_FROM").ok().as_deref(),
    )
}

/// [`consensus_v2_from`] with the env value passed in (testable without touching the process env).
///
/// On the public testnet the env value may not differ from the release pin
/// ([`BOING_TESTNET_CONSENSUS_V2_FROM`]): a node with a different height (or `off` once a height is
/// pinned) silently keeps legacy consensus, or switches early, and forks. `off` stays accepted while
/// the pin is `None`, because that is the same thing (audit 2026-12-13, L1).
pub fn resolve_consensus_v2_from(
    history: Option<&ExecutionHistory>,
    env: Option<&str>,
) -> Result<Option<u64>, String> {
    let from = match env {
        Some(raw) => {
            let v = raw.trim();
            let parsed = if v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(v.parse::<u64>().map_err(|e| {
                    format!("BOING_CONSENSUS_V2_FROM must be a block height or `off`: {e}")
                })?)
            };
            if matches!(history, Some(h) if h.chain_id == BOING_TESTNET_CHAIN_ID)
                && parsed != BOING_TESTNET_CONSENSUS_V2_FROM
            {
                let pin = BOING_TESTNET_CONSENSUS_V2_FROM
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "off (not scheduled)".into());
                return Err(format!(
                    "BOING_CONSENSUS_V2_FROM is `{v}`, but chain {BOING_TESTNET_CHAIN_ID} pins consensus v2 \
                     at {pin} in this release: a different value forks this node. Unset it."
                ));
            }
            parsed
        }
        None => match history {
            // Mainnet runs v2 from genesis; other networks with history (the public testnet)
            // switch at a height scheduled in a release.
            Some(h) if h.chain_id == BOING_MAINNET_CHAIN_ID => Some(0),
            Some(h) if h.chain_id == BOING_TESTNET_CHAIN_ID => BOING_TESTNET_CONSENSUS_V2_FROM,
            Some(_) => None,
            None => Some(0),
        },
    };
    if from.is_none() && effective_chain_id(history) == Some(BOING_MAINNET_CHAIN_ID) {
        return Err(format!(
            "refusing to start mainnet (chain id {BOING_MAINNET_CHAIN_ID}) without consensus v2: the legacy \
             single-round consensus can finalize conflicting blocks (security review 2026-11, C2)"
        ));
    }
    Ok(from)
}

/// Startup guards for mainnet mode (chain id [`BOING_MAINNET_CHAIN_ID`]).
///
/// * `BOING_OPERATOR_RPC_TOKEN` must be set (non-blank). Operator methods are already fail-closed when
///   the token is unset (`-32057`), so mainnet refuses to start without an explicit secret rather than
///   shipping a node that cannot run operator RPCs.
/// * The testnet faucet must be off: its signing key is derived from a public constant, so anyone can
///   spend the faucet account's funds.
///
/// Non-mainnet chain ids (testnet, devnets, unset) may start without the token (operator methods stay
/// rejected until it is set). Returns a human-readable error.
pub fn check_mainnet_guards(
    chain_id: Option<u64>,
    operator_token_set: bool,
    faucet_enabled: bool,
) -> Result<(), String> {
    if chain_id != Some(BOING_MAINNET_CHAIN_ID) {
        return Ok(());
    }
    if !operator_token_set {
        return Err(format!(
            "refusing to start in mainnet mode (chain id {BOING_MAINNET_CHAIN_ID}) without BOING_OPERATOR_RPC_TOKEN: \
             operator RPC methods are fail-closed when unset, so mainnet requires an explicit operator secret. \
             Set a long random token, or use a different BOING_CHAIN_ID for non-mainnet networks"
        ));
    }
    if faucet_enabled {
        return Err(format!(
            "refusing to start with --faucet-enable on mainnet (chain id {BOING_MAINNET_CHAIN_ID}): the faucet signing key is a public constant"
        ));
    }
    Ok(())
}

/// Chain id used for signature checks: the installed network history's, else `BOING_CHAIN_ID`.
pub fn effective_chain_id(history: Option<&ExecutionHistory>) -> Option<u64> {
    history
        .map(|h| h.chain_id)
        .filter(|c| *c != 0)
        .or_else(configured_chain_id)
}

/// Sign a node-originated tx (faucet): v2 for `chain_id` when known (accepted before and after the v2
/// activation), else the legacy format (local dev without a chain id).
pub fn sign_for_chain(
    tx: boing_primitives::Transaction,
    key: &ed25519_dalek::SigningKey,
    chain_id: Option<u64>,
) -> boing_primitives::SignedTransaction {
    match chain_id {
        Some(c) => boing_primitives::SignedTransaction::new_for_chain(tx, key, c),
        None => boing_primitives::SignedTransaction::new_legacy(tx, key),
    }
}

/// Signature policy for a tx that would land in block `next_height`.
pub fn tx_sig_policy(
    chain_id: Option<u64>,
    history: Option<&ExecutionHistory>,
    next_height: u64,
) -> boing_primitives::TxSigPolicy {
    match chain_id {
        None => boing_primitives::TxSigPolicy::default(),
        Some(c) => boing_primitives::TxSigPolicy {
            chain_id: Some(c),
            require_v2: next_height >= tx_v2_from(history),
        },
    }
}

/// Public testnet genesis: the bootstrap anchor (1,000,000 BOING) and the deterministic testnet
/// faucet account (10,000,000 BOING; the first blocks spend from it).
pub fn boing_testnet_genesis() -> GenesisSpec {
    GenesisSpec {
        proposer: BOING_TESTNET_GENESIS_ACCOUNT,
        allocations: vec![
            (BOING_TESTNET_GENESIS_ACCOUNT, BOING_TESTNET_GENESIS_BALANCE),
            (
                faucet::testnet_faucet_account_id(),
                faucet::FAUCET_INITIAL_BALANCE,
            ),
        ],
        qa_registry_json: None,
        qa_pool_config_json: None,
        vesting: Vec::new(),
    }
}

/// Fee policy of the live testnet after the fee eras: treasury-first split with the micro execution
/// fee ([`BOING_TESTNET_EXECUTION_GAS_FEE_BPS`]). Only takes effect from
/// [`BOING_TESTNET_MICRO_FEES_FROM`]; below that height gas is charged in full.
pub fn boing_testnet_fee_policy() -> NetworkFeePolicy {
    NetworkFeePolicy {
        execution_gas_fee_bps: BOING_TESTNET_EXECUTION_GAS_FEE_BPS,
        ..NetworkFeePolicy::treasury_default()
    }
}

pub fn boing_testnet_preset() -> NetworkPreset {
    NetworkPreset {
        chain_id: BOING_TESTNET_CHAIN_ID,
        anchors: vec![BOING_TESTNET_GENESIS_ACCOUNT],
        genesis: boing_testnet_genesis(),
        history: boing_testnet_history(),
        fee_policy: Some(boing_testnet_fee_policy()),
        media_blobs_from: Some(BOING_TESTNET_MEDIA_BLOBS_FROM),
        media_blobs_phase7_cap_from: Some(BOING_TESTNET_MEDIA_BLOBS_PHASE7_CAP_FROM),
        storage_tree_v2_from: Some(BOING_TESTNET_STORAGE_TREE_V2_FROM),
        account_tree_v3_from: Some(BOING_TESTNET_ACCOUNT_TREE_V3_FROM),
        blake3_opcode_from: Some(BOING_TESTNET_UPGRADE_2026_12_FROM),
        blobs_root_header_from: Some(BOING_TESTNET_UPGRADE_2026_12_FROM),
        // Bridge (claim quorum = consensus validator set, #349; caps and attestor keys in
        // v0.1.36): 300,000 from testnet-v0.1.36 (was 260,000 in v0.1.35).
        bridge_from: Some(BOING_TESTNET_BRIDGE_MULTISIG_FROM),
        anchor_rotation: BOING_TESTNET_ANCHOR_ROTATION.map(|(from_height, anchor)| {
            boing_state::AnchorRotation {
                from_height,
                anchors: vec![AccountId(anchor)],
            }
        }),
    }
}

/// Public testnet anchor rotation: `(first height, new anchor public key)`. The bootstrap anchor
/// [`BOING_TESTNET_GENESIS_ACCOUNT`] has no signing key, so consensus v2 can never certify a block
/// with it (the 2026-12-12 stall at 209,999). From the pinned height the hosted validator runs with
/// the new key (`BOING_VALIDATOR_KEY`) and is the only anchor. `None` = not scheduled yet. Every
/// testnet node must run a release with the same value before the chain reaches it. See
/// `docs/TESTNET-ANCHOR-ROTATION.md`.
///
/// Pinned 2026-12-12 at tip 211,309: from block 225,000 the only anchor is
/// `0x55bcadacddcb2c333d62343033e40c7e0bbec7874a9691e22b4d6e1ac1cccce4` (key generated on the
/// hosted validator's machine; the secret is never in this repository). ONE-WAY once reached.
pub const BOING_TESTNET_ANCHOR_ROTATION: Option<(u64, [u8; 32])> = Some((
    BOING_TESTNET_ANCHOR_ROTATION_FROM,
    [
        0x55, 0xbc, 0xad, 0xac, 0xdd, 0xcb, 0x2c, 0x33, 0x3d, 0x62, 0x34, 0x30, 0x33, 0xe4, 0x0c,
        0x7e, 0x0b, 0xbe, 0xc7, 0x87, 0x4a, 0x96, 0x91, 0xe2, 0x2b, 0x4d, 0x6e, 0x1a, 0xc1, 0xcc,
        0xcc, 0xe4,
    ],
));

/// First block decided by the rotated testnet anchor (see [`BOING_TESTNET_ANCHOR_ROTATION`]).
pub const BOING_TESTNET_ANCHOR_ROTATION_FROM: u64 = 225_000;

/// Parse `BOING_ANCHOR_ROTATION` (`<height>:<hex pubkey>[,<hex pubkey>...]`).
pub fn parse_anchor_rotation(raw: &str) -> Result<boing_state::AnchorRotation, String> {
    let (h, keys) = raw
        .trim()
        .split_once(':')
        .ok_or("expected <height>:<hex pubkey>[,<hex pubkey>...]")?;
    let from_height = h
        .trim()
        .parse::<u64>()
        .map_err(|e| format!("height: {e}"))?;
    let anchors = keys
        .split(',')
        .map(|k| crate::validator_config::parse_account_id_hex(k.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    if anchors.is_empty() {
        return Err("at least one anchor is required".into());
    }
    Ok(boing_state::AnchorRotation {
        from_height,
        anchors,
    })
}

/// Anchor rotation for this node: the preset's pin, or `BOING_ANCHOR_ROTATION` on a network that
/// pins none. Refuses an env value that differs from a pinned rotation (that node would fork).
pub fn resolve_anchor_rotation(
    preset: Option<&NetworkPreset>,
    env: Option<&str>,
) -> Result<Option<boing_state::AnchorRotation>, String> {
    let pinned = preset.and_then(|p| p.anchor_rotation.clone());
    let configured = env
        .filter(|s| !s.trim().is_empty())
        .map(parse_anchor_rotation)
        .transpose()
        .map_err(|e| format!("BOING_ANCHOR_ROTATION: {e}"))?;
    match (pinned, configured) {
        (Some(p), Some(c)) if p != c => Err(format!(
            "BOING_ANCHOR_ROTATION is set, but chain {} pins the anchor rotation at height {}: a \
             different rotation forks this node. Unset it.",
            preset.map(|p| p.chain_id).unwrap_or_default(),
            p.from_height
        )),
        (Some(p), _) => Ok(Some(p)),
        (None, c) => Ok(c),
    }
}

/// Preset for `chain_id`, if it is a known network. Mainnet (6914) resolves only once its genesis
/// file is finalized; `main` refuses to start on 6914 before that, with the reason.
pub fn preset_for_chain(chain_id: u64) -> Option<NetworkPreset> {
    match chain_id {
        BOING_TESTNET_CHAIN_ID => Some(boing_testnet_preset()),
        BOING_MAINNET_CHAIN_ID => crate::mainnet_genesis::load_mainnet_genesis()
            .ok()
            .map(|g| crate::mainnet_genesis::mainnet_preset(&g)),
        _ => None,
    }
}

/// Resolve from env: `BOING_CHAIN_ID` selects the preset; `BOING_NETWORK_PRESET=none` disables it
/// (e.g. a private chain that reuses chain id 6913).
pub fn preset_from_env() -> Option<NetworkPreset> {
    if matches!(
        std::env::var("BOING_NETWORK_PRESET")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("none") | Some("off") | Some("0")
    ) {
        return None;
    }
    let chain_id: u64 = std::env::var("BOING_CHAIN_ID").ok()?.trim().parse().ok()?;
    preset_for_chain(chain_id)
}

/// Resolve the VM hardening activation height: CLI, else `BOING_VM_HARDENING_ACTIVATION_HEIGHT`,
/// else keep the history preset value (testnet: [`BOING_TESTNET_VM_HARDENING_FROM`]).
pub fn resolve_vm_hardening_from(
    cli: Option<u64>,
    history: &mut boing_execution::ExecutionHistory,
) -> Result<(), String> {
    let from_env =
        match std::env::var("BOING_VM_HARDENING_ACTIVATION_HEIGHT") {
            Ok(s) => {
                let s = s.trim();
                if s.is_empty() {
                    None
                } else {
                    Some(s.parse::<u64>().map_err(|_| {
                        format!("invalid BOING_VM_HARDENING_ACTIVATION_HEIGHT: {s}")
                    })?)
                }
            }
            Err(std::env::VarError::NotPresent) => None,
            Err(e) => return Err(e.to_string()),
        };
    if let Some(h) = cli.or(from_env) {
        history.vm_hardening_from = h;
    }
    Ok(())
}

/// Consensus gate for the QA v2 deploy rules (height, or `off` / `never`). Every node of a network
/// must agree.
pub const QA_V2_ACTIVATION_ENV: &str = "BOING_QA_V2_ACTIVATION_HEIGHT";

fn env_height(name: &str) -> Result<Option<u64>, String> {
    match std::env::var(name) {
        Ok(s) => {
            let s = s.trim();
            if s.is_empty() {
                Ok(None)
            } else {
                s.parse::<u64>()
                    .map(Some)
                    .map_err(|_| format!("invalid {name}: {s}"))
            }
        }
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Apply `BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT` / `BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT`
/// over the history preset (testnet: [`BOING_TESTNET_EQUIVOCATION_SLASH_FROM`],
/// [`BOING_TESTNET_VM_JUMP_STRICT_FROM`]). Unset keeps the preset value.
pub fn resolve_consensus_fix_gates(
    history: &mut boing_execution::ExecutionHistory,
) -> Result<(), String> {
    if let Some(h) = env_height("BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT")? {
        history.equivocation_slash_from = h;
    }
    if let Some(h) = env_height("BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT")? {
        history.vm_jump_strict_from = h;
    }
    if let Some(v) = boing_primitives::parse_multisig_activation_height(
        std::env::var(boing_primitives::MULTISIG_ACTIVATION_ENV)
            .ok()
            .as_deref(),
    )? {
        history.multisig_from = v;
    }
    if let Some(v) = boing_primitives::parse_vesting_activation_height(
        std::env::var(boing_primitives::VESTING_ACTIVATION_ENV)
            .ok()
            .as_deref(),
    )? {
        history.vesting_from = v;
    }
    match std::env::var(QA_V2_ACTIVATION_ENV) {
        Ok(v) if v.trim().eq_ignore_ascii_case("off") || v.trim().eq_ignore_ascii_case("never") => {
            history.qa_v2_from = None
        }
        _ => {
            if let Some(h) = env_height(QA_V2_ACTIVATION_ENV)? {
                history.qa_v2_from = Some(h);
            }
        }
    }
    match std::env::var("BOING_QA_CANONICAL_ACTIVATION_HEIGHT") {
        Ok(v) if v.trim().eq_ignore_ascii_case("off") => history.qa_canonical_from = None,
        _ => {
            if let Some(h) = env_height("BOING_QA_CANONICAL_ACTIVATION_HEIGHT")? {
                history.qa_canonical_from = Some(h);
            }
        }
    }
    Ok(())
}

/// Resolve micro-fee activation height: CLI, else `BOING_MICRO_FEES_ACTIVATION_HEIGHT`, else keep
/// the history preset value (testnet: [`BOING_TESTNET_MICRO_FEES_FROM`]).
pub fn resolve_micro_fees_from(
    cli: Option<u64>,
    history: &mut boing_execution::ExecutionHistory,
) -> Result<(), String> {
    let from_env = match std::env::var("BOING_MICRO_FEES_ACTIVATION_HEIGHT") {
        Ok(s) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else {
                Some(
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid BOING_MICRO_FEES_ACTIVATION_HEIGHT: {s}"))?,
                )
            }
        }
        Err(std::env::VarError::NotPresent) => None,
        Err(e) => return Err(e.to_string()),
    };
    if let Some(h) = cli.or(from_env) {
        history.micro_fees_from = h;
    }
    Ok(())
}

/// Apply a preset to a freshly constructed node: installs the historical execution eras and, if the
/// node is still at height 0, the network genesis (block 0 + allocations). Never touches a node that
/// already has blocks beyond genesis except for the (replay-only) execution eras.
///
/// The preset's fee policy and media-blob activation heights are *defaults*: the fee policy is skipped
/// when the node already has its own (persisted `network_fee_config.json`; `--network-fee-config` is
/// applied after this call), and the activation heights are re-applied by the caller from
/// `BOING_MEDIA_BLOBS_*` / CLI when those are set, so explicit settings always win.
/// Returns true when the genesis was (re)written.
pub fn apply_preset(node: &mut BoingNode, preset: &NetworkPreset) -> bool {
    node.executor
        .set_execution_history(Some(preset.history.clone()));
    if let Some(policy) = &preset.fee_policy {
        node.apply_default_fee_policy(policy.clone());
    }
    if let Some(h) = preset.media_blobs_from {
        node.enable_media_blobs(h);
    }
    if let Some(h) = preset.media_blobs_phase7_cap_from {
        node.enable_media_blobs_phase7_cap(h);
    }
    // Genesis first: at height 0 it replaces the state store, which carries the tree gates.
    let rewrote = node.apply_genesis_spec(&preset.genesis);
    if let Some(h) = preset.storage_tree_v2_from {
        node.enable_storage_tree_v2(h);
    }
    if let Some(h) = preset.account_tree_v3_from {
        node.enable_account_tree_v3(h);
    }
    if let Some(h) = preset.blake3_opcode_from {
        node.enable_blake3_opcode(h);
    }
    if let Some(h) = preset.blobs_root_header_from {
        node.enable_blobs_root_header(h);
    }
    if let Some(h) = preset.bridge_from {
        node.enable_bridge_for_chain(h, preset.chain_id);
    }
    rewrote
}

/// Consensus heights a network preset pins, with the env variable that can override each one.
/// An override that differs from a pinned height forks that node at the height, so
/// [`refuse_pinned_gate_overrides`] refuses to start instead.
pub fn pinned_gates(preset: &NetworkPreset) -> [(&'static str, Option<u64>); 7] {
    [
        (
            "BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT",
            preset.media_blobs_from,
        ),
        (
            "BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT",
            preset.media_blobs_phase7_cap_from,
        ),
        (
            "BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT",
            preset.storage_tree_v2_from,
        ),
        (
            "BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT",
            preset.account_tree_v3_from,
        ),
        (
            "BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT",
            preset.blake3_opcode_from,
        ),
        (
            "BOING_BLOBS_ROOT_HEADER_ACTIVATION_HEIGHT",
            preset.blobs_root_header_from,
        ),
        (boing_primitives::BRIDGE_ACTIVATION_ENV, preset.bridge_from),
    ]
}

/// Refuse a configured height (env or CLI, `None` = not set) that differs from a height the
/// network preset pins. `configured` is in the order of [`pinned_gates`]. Gates the preset leaves
/// unpinned (`None`) are not checked.
pub fn refuse_pinned_gate_overrides(
    preset: &NetworkPreset,
    configured: [Option<u64>; 7],
) -> Result<(), String> {
    for ((name, pinned), set) in pinned_gates(preset).into_iter().zip(configured) {
        if let (Some(p), Some(s)) = (pinned, set) {
            if p != s {
                return Err(format!(
                    "{name} (or its CLI flag) is {s}, but chain {} pins it at {p}: a different \
                     height forks this node. Unset it.",
                    preset.chain_id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod sign_for_chain_tests {
    use super::*;

    #[test]
    fn anchor_rotation_pin_and_env() {
        let k = "ab".repeat(32);
        let r = parse_anchor_rotation(&format!("300000:{k}")).unwrap();
        assert_eq!(r.from_height, 300_000);
        assert_eq!(r.anchors, vec![AccountId([0xab; 32])]);
        assert!(parse_anchor_rotation("300000").is_err());
        assert!(parse_anchor_rotation("x:ab").is_err());
        // No pin: the env value applies (devnets); nothing set = no rotation.
        let mut p = boing_testnet_preset();
        p.anchor_rotation = None;
        assert_eq!(resolve_anchor_rotation(Some(&p), None), Ok(None));
        assert_eq!(
            resolve_anchor_rotation(Some(&p), Some(&format!("300000:{k}"))),
            Ok(Some(r.clone()))
        );
        // A pin wins, and a different env value is refused.
        p.anchor_rotation = Some(r.clone());
        assert_eq!(resolve_anchor_rotation(Some(&p), None), Ok(Some(r.clone())));
        assert_eq!(
            resolve_anchor_rotation(Some(&p), Some(&format!("300000:{k}"))),
            Ok(Some(r))
        );
        assert!(resolve_anchor_rotation(Some(&p), Some(&format!("300001:{k}"))).is_err());
    }

    #[test]
    fn testnet_anchor_rotation_is_pinned() {
        let p = boing_testnet_preset();
        let r = p.anchor_rotation.clone().expect("testnet rotation pinned");
        assert_eq!(r.from_height, 225_000);
        assert_eq!(
            r,
            parse_anchor_rotation(
                "225000:55bcadacddcb2c333d62343033e40c7e0bbec7874a9691e22b4d6e1ac1cccce4"
            )
            .unwrap()
        );
        // The new anchor is a real key, not the keyless bootstrap account, and it lands before the
        // December upgrade height.
        assert_ne!(r.anchors[0], BOING_TESTNET_GENESIS_ACCOUNT);
        assert!(r.from_height < BOING_TESTNET_UPGRADE_2026_12_FROM);
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&r.anchors[0].0).is_ok());
        // The env value must equal the pin.
        assert_eq!(
            resolve_anchor_rotation(
                Some(&p),
                Some("225000:55bcadacddcb2c333d62343033e40c7e0bbec7874a9691e22b4d6e1ac1cccce4")
            ),
            Ok(Some(r))
        );
    }

    #[test]
    fn consensus_v2_defaults() {
        if std::env::var("BOING_CONSENSUS_V2_FROM").is_ok() {
            return; // operator override in the test environment
        }
        assert_eq!(
            consensus_v2_from(None),
            Ok(Some(0)),
            "new chains: from genesis"
        );
        let testnet = boing_testnet_history();
        assert_eq!(
            consensus_v2_from(Some(&testnet)),
            Ok(BOING_TESTNET_CONSENSUS_V2_FROM),
            "testnet: the height pinned in the release"
        );
        let mut mainnet = boing_testnet_history();
        mainnet.chain_id = BOING_MAINNET_CHAIN_ID;
        assert_eq!(
            consensus_v2_from(Some(&mainnet)),
            Ok(Some(0)),
            "mainnet: from genesis"
        );
    }

    /// v2 counts only anchor signatures, so it must start after the keyed anchor took over (the
    /// keyless `0x0101` anchor stalled v2 at 210,000), and before the bridge/multisig height so
    /// each switch is watched alone.
    #[test]
    fn testnet_consensus_v2_follows_the_keyed_anchor() {
        let h = BOING_TESTNET_CONSENSUS_V2_FROM.expect("testnet v2 pinned");
        assert_eq!(h, 280_000);
        assert!(h > BOING_TESTNET_ANCHOR_ROTATION_FROM);
        let rotation = boing_testnet_preset()
            .anchor_rotation
            .expect("rotation pinned");
        assert!(h > rotation.from_height);
    }

    #[test]
    fn testnet_refuses_consensus_v2_env_that_differs_from_the_pin() {
        let testnet = boing_testnet_history();
        let pin = BOING_TESTNET_CONSENSUS_V2_FROM;
        // Unset: the pin.
        assert_eq!(resolve_consensus_v2_from(Some(&testnet), None), Ok(pin));
        // A height other than the pin forks the node.
        let other = pin.map(|h| h + 1).unwrap_or(260_000).to_string();
        assert!(resolve_consensus_v2_from(Some(&testnet), Some(&other)).is_err());
        match pin {
            // Unscheduled: `off` is the same as the pin and stays accepted.
            None => {
                assert_eq!(
                    resolve_consensus_v2_from(Some(&testnet), Some("off")),
                    Ok(None)
                );
                assert_eq!(
                    resolve_consensus_v2_from(Some(&testnet), Some(" NONE ")),
                    Ok(None)
                );
            }
            // Scheduled: `off` would keep legacy consensus and fork; the same height is fine.
            Some(h) => {
                assert!(resolve_consensus_v2_from(Some(&testnet), Some("off")).is_err());
                assert_eq!(
                    resolve_consensus_v2_from(Some(&testnet), Some(&h.to_string())),
                    Ok(Some(h))
                );
            }
        }
        // Devnets and new chains keep the per-node override.
        let mut devnet = boing_testnet_history();
        devnet.chain_id = 777;
        assert_eq!(
            resolve_consensus_v2_from(Some(&devnet), Some("123")),
            Ok(Some(123))
        );
        assert_eq!(resolve_consensus_v2_from(None, Some("off")), Ok(None));
        assert!(resolve_consensus_v2_from(Some(&testnet), Some("soon")).is_err());
    }

    /// Node-signed txs (faucet) must pass the node's own admission policy after the v2 activation.
    #[test]
    fn mainnet_guards() {
        // mainnet: token required, faucet forbidden
        assert!(check_mainnet_guards(Some(6914), false, false)
            .unwrap_err()
            .contains("BOING_OPERATOR_RPC_TOKEN"));
        assert!(check_mainnet_guards(Some(6914), true, true)
            .unwrap_err()
            .contains("faucet"));
        assert!(check_mainnet_guards(Some(6914), false, true).is_err());
        assert!(check_mainnet_guards(Some(6914), true, false).is_ok());
        // testnet / devnet / unset may start without a token (operator methods still fail-closed) and may enable the faucet
        for id in [Some(BOING_TESTNET_CHAIN_ID), Some(1), Some(0), None] {
            assert!(check_mainnet_guards(id, false, true).is_ok());
            assert!(check_mainnet_guards(id, false, false).is_ok());
        }
    }

    #[test]
    fn faucet_signature_passes_policy_after_activation() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[3u8; 32]);
        let me = AccountId(key.verifying_key().to_bytes());
        let tx = boing_primitives::Transaction {
            nonce: 0,
            sender: me,
            payload: boing_primitives::TransactionPayload::Transfer {
                to: AccountId([4; 32]),
                amount: 1,
            },
            access_list: boing_primitives::AccessList::default(),
        };
        let required = boing_primitives::TxSigPolicy {
            chain_id: Some(6913),
            require_v2: true,
        };
        assert!(sign_for_chain(tx.clone(), &key, Some(6913))
            .verify_with(required)
            .is_ok());
        assert!(sign_for_chain(tx.clone(), &key, None)
            .verify_with(required)
            .is_err());
        assert!(sign_for_chain(tx, &key, None)
            .verify_with(boing_primitives::TxSigPolicy::default())
            .is_ok());
    }
}

#[cfg(test)]
mod preset_scope_tests {
    use super::*;

    /// Security review #13: the testnet replay preset (historical eras + fixed genesis) applies to chain
    /// 6913 only. Mainnet (6914) has its own pinned preset, which does not resolve until the genesis
    /// file is finalized. Any other chain id (local dev) gets no preset.
    #[test]
    fn preset_only_for_known_chain_ids() {
        assert!(preset_for_chain(BOING_TESTNET_CHAIN_ID).is_some());
        assert_eq!(
            preset_for_chain(BOING_TESTNET_CHAIN_ID).unwrap().chain_id,
            BOING_TESTNET_CHAIN_ID
        );
        if std::env::var(crate::mainnet_genesis::MAINNET_GENESIS_FILE_ENV).is_err() {
            assert!(
                preset_for_chain(BOING_MAINNET_CHAIN_ID).is_none(),
                "unfinalized mainnet genesis must not yield a preset"
            );
        }
        for other in [0u64, 1, 6912, 69_130, u64::MAX] {
            assert!(
                preset_for_chain(other).is_none(),
                "chain {other} must not get the testnet preset"
            );
        }
    }

    /// Activation heights only ever move forward, and every gated rule is on from v4 at the latest.
    #[test]
    fn testnet_gates_are_ordered() {
        let h = boing_testnet_history();
        assert_eq!(h.chain_id, BOING_TESTNET_CHAIN_ID);
        const { assert!(BOING_TESTNET_TREASURY_FEES_FROM < BOING_TESTNET_SECURITY_V2_FROM) };
        const { assert!(BOING_TESTNET_SECURITY_V2_FROM < BOING_TESTNET_SECURITY_V3_FROM) };
        const { assert!(BOING_TESTNET_SECURITY_V3_FROM < BOING_TESTNET_SECURITY_V4_FROM) };
        assert_eq!(h.security_v4_from, BOING_TESTNET_SECURITY_V4_FROM);
        assert!(!h.security_v4_active(BOING_TESTNET_SECURITY_V4_FROM - 1));
        assert!(h.security_v4_active(BOING_TESTNET_SECURITY_V4_FROM));
    }
}

#[cfg(test)]
mod vm_hardening_gate_tests {
    use super::*;

    /// Vesting is gated above the tip at the v0.1.28 build (175,390 on 2026-12-07): every
    /// replayed testnet block keeps executing with vesting off.
    #[test]
    fn testnet_vesting_gate_is_above_live_tip() {
        let h = boing_testnet_history();
        assert_eq!(h.vesting_from, Some(BOING_TESTNET_VESTING_FROM));
        const { assert!(BOING_TESTNET_VESTING_FROM > 175_390) };
        assert!(!h.vesting_active(BOING_TESTNET_VESTING_FROM - 1));
        assert!(h.vesting_active(BOING_TESTNET_VESTING_FROM));
    }

    #[test]
    fn testnet_vm_hardening_gate_is_above_replayed_history() {
        let h = boing_testnet_history();
        assert_eq!(h.vm_hardening_from, BOING_TESTNET_VM_HARDENING_FROM);
        assert!(!h.vm_hardening_active(1_403));
        assert!(h.vm_hardening_active(BOING_TESTNET_VM_HARDENING_FROM));
        assert!(boing_execution::ExecutionHistory::default().vm_hardening_active(0));
        let p = boing_testnet_preset();
        assert_eq!(p.storage_tree_v2_from, Some(1_500));
        assert_eq!(p.account_tree_v3_from, Some(1_500));
        assert_eq!(BOING_TESTNET_VM_HARDENING_FROM, 1_500);
        assert_eq!(h.equivocation_slash_from, 1_600);
        assert_eq!(h.vm_jump_strict_from, 1_600);
        assert!(!h.equivocation_slash_active(1_599));
        assert!(h.equivocation_slash_active(1_600));
        assert!(!h.vm_jump_strict_active(1_599));
        assert!(h.vm_jump_strict_active(1_600));
        assert_eq!(h.qa_canonical_from, Some(1_700));
        assert!(!h.qa_canonical_active(1_699));
        assert!(h.qa_canonical_active(1_700));
        assert!(!boing_execution::ExecutionHistory::default().qa_canonical_active(u64::MAX));
        let mut h = boing_testnet_history();
        resolve_vm_hardening_from(Some(7), &mut h).unwrap();
        assert_eq!(h.vm_hardening_from, 7);
    }

    /// The 2026-12 upgrade is pinned above the live tip (~194.6k on 2026-12-11) and after the
    /// consensus v2 switch, and all three rules share one height.
    #[test]
    fn testnet_upgrade_2026_12_gates() {
        const { assert!(BOING_TESTNET_UPGRADE_2026_12_FROM > 210_000) };
        let h = boing_testnet_history();
        assert_eq!(
            h.vm_gas_upfront_from,
            Some(BOING_TESTNET_UPGRADE_2026_12_FROM)
        );
        assert!(!h.vm_gas_upfront_active(BOING_TESTNET_UPGRADE_2026_12_FROM - 1));
        assert!(h.vm_gas_upfront_active(BOING_TESTNET_UPGRADE_2026_12_FROM));
        let p = boing_testnet_preset();
        assert_eq!(
            p.blake3_opcode_from,
            Some(BOING_TESTNET_UPGRADE_2026_12_FROM)
        );
        assert_eq!(
            p.blobs_root_header_from,
            Some(BOING_TESTNET_UPGRADE_2026_12_FROM)
        );
        // Tx 33 (BLS aggregate appeal resolve) fails in execution from its own, earlier height
        // (audit H1): above the tip when testnet-v0.1.35 was prepared, below the 260,000 upgrade.
        const {
            assert!(
                BOING_TESTNET_TX33_REFUSED_FROM > 225_000
                    && BOING_TESTNET_TX33_REFUSED_FROM < BOING_TESTNET_UPGRADE_2026_12_FROM
            )
        };
        assert!(!h.bls_aggregate_resolve_refused(BOING_TESTNET_TX33_REFUSED_FROM - 1));
        assert!(h.bls_aggregate_resolve_refused(BOING_TESTNET_TX33_REFUSED_FROM));
        assert!(h.bls_aggregate_resolve_refused(BOING_TESTNET_UPGRADE_2026_12_FROM));
        // testnet-v0.1.36: multisig and the bridge switch on together at 300,000, after the
        // 2026-12 upgrade.
        const { assert!(BOING_TESTNET_BRIDGE_MULTISIG_FROM > BOING_TESTNET_UPGRADE_2026_12_FROM) };
        assert_eq!(
            h.execution_safety_from,
            Some(BOING_TESTNET_EXECUTION_SAFETY_FROM)
        );
        assert_eq!(h.multisig_from, Some(BOING_TESTNET_BRIDGE_MULTISIG_FROM));
        assert!(!h.multisig_active(BOING_TESTNET_UPGRADE_2026_12_FROM));
        assert!(!h.multisig_active(BOING_TESTNET_BRIDGE_MULTISIG_FROM - 1));
        assert!(h.multisig_active(BOING_TESTNET_BRIDGE_MULTISIG_FROM));
        assert_eq!(p.bridge_from, Some(BOING_TESTNET_BRIDGE_MULTISIG_FROM));
        // Still off until its own release.
        assert_eq!(h.qa_v2_from, None);
    }

    #[test]
    fn pinned_gate_overrides_are_refused_on_testnet() {
        let p = boing_testnet_preset();
        assert!(refuse_pinned_gate_overrides(&p, [None; 7]).is_ok());
        // Same value as the pin is allowed.
        let mut same = [None; 7];
        same[4] = Some(BOING_TESTNET_UPGRADE_2026_12_FROM);
        same[6] = Some(BOING_TESTNET_BRIDGE_MULTISIG_FROM);
        assert!(refuse_pinned_gate_overrides(&p, same).is_ok());
        // A different Blake3, blobs_root or bridge height would fork the node.
        for i in [4usize, 5] {
            let mut cfg = [None; 7];
            cfg[i] = Some(BOING_TESTNET_UPGRADE_2026_12_FROM + 1);
            let e = refuse_pinned_gate_overrides(&p, cfg).unwrap_err();
            assert!(e.contains("pins it at 260000"), "{e}");
        }
        let mut cfg = [None; 7];
        cfg[6] = Some(BOING_TESTNET_UPGRADE_2026_12_FROM);
        let e = refuse_pinned_gate_overrides(&p, cfg).unwrap_err();
        assert!(e.contains("pins it at 300000"), "{e}");
    }
}
