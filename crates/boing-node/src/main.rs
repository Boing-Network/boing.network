//! Boing Node — main entry point.
//!
//! Run a Boing blockchain validator or full node.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use boing_p2p::BlockRequest;
use clap::Parser;
use rand::seq::SliceRandom;
use tokio::sync::RwLock;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use boing_node::{faucet, logging, node, rpc, security, validator_config};
use boing_primitives::{Account, AccountState};
use boing_tokenomics::BLOCK_TIME_SECS;

const SYNC_INTERVAL_SECS: u64 = 2;

/// JSON-RPC + mempool defaults: **`mainnet`** unless **`--dev-rate-limits`** or **`BOING_RATE_PROFILE=dev`**.
/// Explicit **`BOING_RATE_PROFILE=mainnet`** keeps the mainnet profile even if **`--dev-rate-limits`** is passed.
fn rate_limit_config_from_args(dev_rate_limits: bool) -> security::RateLimitConfig {
    let raw = std::env::var("BOING_RATE_PROFILE").unwrap_or_default();
    let trimmed = raw.trim();
    let force_mainnet = trimmed.eq_ignore_ascii_case("mainnet");
    let force_dev = trimmed.eq_ignore_ascii_case("dev");
    let use_dev = !force_mainnet && (force_dev || dev_rate_limits);
    if use_dev {
        if force_dev && dev_rate_limits {
            tracing::info!(
                "Rate limits: dev profile (BOING_RATE_PROFILE=dev and --dev-rate-limits)"
            );
        } else if force_dev {
            tracing::info!("Rate limits: dev profile (BOING_RATE_PROFILE=dev)");
        } else {
            tracing::info!("Rate limits: dev profile (--dev-rate-limits)");
        }
        security::RateLimitConfig::default_devnet()
    } else {
        if force_mainnet && dev_rate_limits {
            tracing::info!(
                "Rate limits: mainnet profile (BOING_RATE_PROFILE=mainnet overrides --dev-rate-limits)"
            );
        }
        security::RateLimitConfig::default_mainnet()
    }
}

#[derive(Parser)]
#[command(
    name = "boing-node",
    about = "Boing Network full node / validator (JSON-RPC, P2P, optional faucet).",
    long_about = "Serves JSON-RPC 2.0 over HTTP POST / (see docs/RPC-API-SPEC.md) and optional WebSocket newHeads on GET /ws. Pass --chain-id (or set BOING_CHAIN_ID) to join a network; BOING_CHAIN_NAME sets the wallet-facing name. Use --dev-rate-limits or BOING_RATE_PROFILE=dev for relaxed local/testnet defaults."
)]
struct Args {
    /// Run as validator (produce blocks from the mempool on the block-time interval)
    #[arg(long)]
    validator: bool,

    /// TCP port for JSON-RPC (POST /) and WebSocket (GET /ws)
    #[arg(long, default_value = "8545")]
    rpc_port: u16,

    /// P2P listen address(es), comma-separated (e.g. /ip4/0.0.0.0/tcp/4001,/ip6/::/tcp/4001). Omit to disable P2P.
    #[arg(long)]
    p2p_listen: Option<String>,

    /// Comma-separated bootnode multiaddrs (e.g. /ip4/1.2.3.4/tcp/4001, /dns6/peer.internal/tcp/4001). Dialed on
    /// startup and redialed with backoff whenever not connected; DNS names are re-resolved per dial. Requires --p2p-listen.
    #[arg(long)]
    bootnodes: Option<String>,

    /// Enable testnet faucet (boing_faucetRequest). Do not use on mainnet.
    #[arg(long)]
    faucet_enable: bool,

    /// Data directory for chain and state persistence
    #[arg(long, default_value = "./data")]
    data_dir: String,

    /// Network chain id (e.g. 6913 for Boing Testnet). Selects the network preset (genesis, history rules)
    /// exactly like the BOING_CHAIN_ID environment variable, so a node can join a network from the
    /// command line alone. If both are given they must agree.
    #[arg(long, value_name = "ID")]
    chain_id: Option<u64>,

    /// Optional path to qa_registry.json (governance RuleRegistry). Implies --qa-pool-config or keeps current pool config.
    #[arg(long)]
    qa_registry: Option<PathBuf>,

    /// Optional path to qa_pool_config.json (governance QA pool). Implies --qa-registry or keeps current registry.
    #[arg(long)]
    qa_pool_config: Option<PathBuf>,

    /// Optional path to network_fee_config.json (treasury fee split / extra levies).
    #[arg(long)]
    network_fee_config: Option<PathBuf>,

    /// Max pending transactions per sender in the mempool (distinct nonces). Default follows the active rate-limit profile (mainnet **16**, dev **64** unless overridden here).
    #[arg(long)]
    pending_txs_per_sender: Option<u32>,

    /// Max simultaneous P2P connections per remote IP (**0** = unlimited). Default follows the active rate-limit profile (mainnet **50**, dev **100** unless overridden here). Only applies when **`--p2p-listen`** is set.
    #[arg(long)]
    max_connections_per_ip: Option<u32>,

    /// Relaxed HTTP + mempool defaults for local or busy testnet (`RateLimitConfig::default_devnet`: higher RPS, connections, **64** pending/sender). Equivalent to **`BOING_RATE_PROFILE=dev`**. **`BOING_RATE_PROFILE=mainnet`** forces the strict profile even if this flag is set.
    #[arg(long)]
    dev_rate_limits: bool,

    /// Comma-separated validator AccountIds (32-byte hex, optional `0x`). Overrides **`BOING_VALIDATORS`**. When unset with no env, uses single-validator local default.
    #[arg(long)]
    validators: Option<String>,

    /// This node's Ed25519 secret key (32-byte hex) for signing consensus votes. Overrides **`BOING_VALIDATOR_KEY`**. Public key must appear in `--validators` / **`BOING_VALIDATORS`**.
    #[arg(long)]
    validator_key: Option<String>,

    /// Validator set mode: `static` (default, CLI/env list), `stake` (refresh from top stakers each epoch)
    /// or `open` (permissionless on-chain registration; `--validators` become the permanent anchors).
    /// Overrides **`BOING_VALIDATOR_SET`**.
    #[arg(long)]
    validator_set: Option<String>,

    /// When `--validator-set stake`, how many top stakers form the set (default 21). Overrides **`BOING_STAKE_VALIDATOR_TOP_N`**.
    #[arg(long)]
    stake_validator_top_n: Option<usize>,

    /// When `--validator-set stake`, refresh every N committed blocks (default 100). Overrides **`BOING_STAKE_VALIDATOR_EPOCH_LEN`**.
    #[arg(long)]
    stake_validator_epoch_len: Option<u64>,

    /// When `--validator-set stake`, minimum active stake to enter the set (default 10000). Overrides **`BOING_STAKE_VALIDATOR_MIN_STAKE`**.
    #[arg(long)]
    stake_validator_min_stake: Option<u128>,

    /// When `--validator-set stake`, the first height whose epoch boundary may switch from the static
    /// `--validators` list to the stake-derived set (default 0). Overrides **`BOING_STAKE_VALIDATOR_ACTIVATION_HEIGHT`**.
    #[arg(long)]
    stake_validator_activation_height: Option<u64>,

    /// When `--validator-set open`: height from which registrations are accepted; the on-chain set takes
    /// over at the first epoch boundary at/after it. Required in open mode. Overrides
    /// **`BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT`** (other knobs: `BOING_OPEN_VALIDATOR_*`, see docs).
    #[arg(long)]
    open_validator_activation_height: Option<u64>,

    /// Enable the on-chain name registry from this height (all nodes must agree). Overrides
    /// **`BOING_NAME_REGISTRY_ACTIVATION_HEIGHT`**. Unset = registry off.
    #[arg(long)]
    name_registry_activation_height: Option<u64>,

    /// Enable L1 media blobs (PutBlob) from this height (all nodes must agree). Overrides
    /// **`BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT`**. Unset = media blobs off, except on a chain with a
    /// network preset (testnet 6913: 1200). Default live cap **16 MiB**.
    #[arg(long)]
    media_blobs_activation_height: Option<u64>,

    /// Phase 3: pin `blobs_root` into block headers from this height (all nodes must agree).
    /// Overrides **`BOING_BLOBS_ROOT_HEADER_ACTIVATION_HEIGHT`**. Unset = omit field (default).
    #[arg(long)]
    blobs_root_header_activation_height: Option<u64>,

    /// Phase 7: raise Put/Announce max toward 256 MiB from this height (all nodes must agree).
    /// Overrides **`BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT`**. Unset = keep **16 MiB** (Fly-safe), except on a
    /// chain with a network preset (testnet 6913: 1306).
    #[arg(long)]
    media_blobs_phase7_cap_activation_height: Option<u64>,

    /// Phase 32: flip multi-pin committee verify from Ed25519 tx 32 → BLS aggregate tx 33 from this
    /// height (all nodes must agree). Overrides **`BOING_MEDIA_BLOBS_BLS_COMMITTEE_FLIP_HEIGHT`**.
    /// Unset = keep Phase 31 policy (multi-pin default Ed25519 **32**).
    #[arg(long)]
    media_blobs_bls_committee_flip_height: Option<u64>,

    /// Honor reduced `execution_gas_fee_bps` (micro fee / waive) from this height. Overrides
    /// **`BOING_MICRO_FEES_ACTIVATION_HEIGHT`**. Below it, gas is always the full historical schedule.
    /// Testnet 6913 preset default: 1188 (with the 100 bps fee policy).
    #[arg(long)]
    micro_fees_activation_height: Option<u64>,

    /// VM hardening (init-code runtime QA, memory gas, stack cap) from this height (all nodes must
    /// agree). Overrides **`BOING_VM_HARDENING_ACTIVATION_HEIGHT`**. Testnet 6913 preset default:
    /// 5000. Chains without a preset apply it from genesis.
    #[arg(long)]
    vm_hardening_activation_height: Option<u64>,

    /// Storage-tree v2: route per-contract storage trees on all 256 key bits from this block height
    /// (all nodes must agree; set only in the future on a live chain). Overrides
    /// **`BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT`**. Unset = off (default; roots unchanged).
    #[arg(long)]
    storage_tree_v2_activation_height: Option<u64>,

    /// Account-tree v3: route the global account tree on all 256 key bits from this block height
    /// (all nodes must agree; set only in the future on a live chain). Overrides
    /// **`BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT`**. Unset = off (default; roots unchanged).
    #[arg(long)]
    account_tree_v3_activation_height: Option<u64>,

    /// Enable governance consensus txs (indices 37–39) from this height (all nodes must agree).
    /// Overrides **`BOING_GOVERNANCE_CONSENSUS_TX_ACTIVATION_HEIGHT`**. Unset / `never` = off.
    #[arg(long)]
    governance_consensus_tx_activation_height: Option<u64>,

    /// Enable VM Blake3 opcode from this height (all nodes must agree). Overrides
    /// **`BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT`**. Unset / `never` = off.
    #[arg(long)]
    blake3_opcode_activation_height: Option<u64>,

    /// Enable consensus-ordered liveness slash (`ReportLiveness`, index 40) from this height
    /// (all nodes must agree). Overrides **`BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT`**.
    /// Unset / `never` = off (safe default for testnet soak).
    #[arg(long)]
    liveness_slash_activation_height: Option<u64>,

    /// Enable inventory-free Boing ↔ Base bridge (`BridgeLockToBase` / `BridgeClaimFromBase`,
    /// indices 41–42) from this height (all nodes must agree). Overrides
    /// **`BOING_BRIDGE_ACTIVATION_HEIGHT`**. Unset / `never` = off.
    #[arg(long)]
    bridge_activation_height: Option<u64>,

    /// Leader election: `round_robin` (default) or `vrf` (ECVRF proofs via `boing/vrf-proofs`, BLAKE3 stub fallback). Overrides **`BOING_LEADER_ELECTION`**.
    #[arg(long)]
    leader_election: Option<String>,
}

fn leader_election_is_vrf(cli: Option<&str>) -> bool {
    matches!(
        validator_config::resolve_leader_election(cli),
        Ok(boing_consensus::LeaderElection::Vrf)
    )
}

/// What `--chain-id` means for the `BOING_CHAIN_ID` environment variable, which is where the rest of
/// the node reads the chain id from. `Ok(Some(v))`: export `v`. `Ok(None)`: leave the environment alone.
fn chain_id_env_from_flag(flag: Option<u64>, env: Option<&str>) -> Result<Option<String>, String> {
    let Some(flag) = flag else {
        return Ok(None);
    };
    match env.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(Some(flag.to_string())),
        Some(raw) => match raw.parse::<u64>() {
            Ok(v) if v == flag => Ok(None),
            Ok(v) => Err(format!(
                "--chain-id {flag} conflicts with BOING_CHAIN_ID={v}; pass one, or make them agree"
            )),
            Err(_) => Err(format!(
                "--chain-id {flag} was given but BOING_CHAIN_ID={raw:?} is not a number; unset it or fix it"
            )),
        },
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    // Apply --chain-id before the async runtime starts: no other thread exists yet, so changing the
    // process environment here is safe, and every later BOING_CHAIN_ID reader sees the flag's value.
    let env_chain_id = std::env::var("BOING_CHAIN_ID").ok();
    if let Some(v) = chain_id_env_from_flag(args.chain_id, env_chain_id.as_deref())
        .map_err(|e| anyhow::anyhow!(e))?
    {
        std::env::set_var("BOING_CHAIN_ID", v);
    }
    // Keep the exclusive guard through runtime teardown so no writer can start
    // another commit after the shutdown barrier.
    let mut shutdown_guard = None;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run(args, &mut shutdown_guard));
    runtime.shutdown_timeout(Duration::from_secs(5));
    drop(shutdown_guard);
    result
}

async fn run(
    args: Args,
    shutdown_guard: &mut Option<tokio::sync::OwnedRwLockWriteGuard<node::BoingNode>>,
) -> anyhow::Result<()> {
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    {
        // Fail fast, before opening any data dir or socket.
        let operator_token_set = std::env::var("BOING_OPERATOR_RPC_TOKEN")
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let chain_id = boing_node::network_preset::configured_chain_id();
        boing_node::network_preset::check_mainnet_guards(
            chain_id,
            operator_token_set,
            args.faucet_enable,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        if chain_id == Some(boing_node::network_preset::BOING_MAINNET_CHAIN_ID) {
            boing_node::mainnet_genesis::load_mainnet_genesis().map_err(|e| anyhow::anyhow!(e))?;
        }
    }
    let name_params =
        boing_node::name_config::resolve_name_registry_params(args.name_registry_activation_height)
            .map_err(|e| anyhow::anyhow!("name registry config: {e}"))?;
    if let Some(p) = &name_params {
        tracing::info!(
            "Name registry: activation_height={} blocks_per_year={} grace={} commit_age={}..={}",
            p.activation_height,
            p.blocks_per_year,
            p.grace_blocks,
            p.commit_min_age,
            p.commit_max_age
        );
    }
    let media_blobs_from = boing_node::media_blob_config::resolve_media_blobs_activation(
        args.media_blobs_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("media blobs config: {e}"))?;
    if let Some(h) = media_blobs_from {
        tracing::info!(
            "Media blobs (PutBlob/BlobAnnounce): activation_height={} max_bytes={} (prefer announce above {} inline)",
            h,
            boing_primitives::MAX_MEDIA_BLOB_BYTES,
            boing_primitives::MAX_MEDIA_BLOB_INLINE_PREFER_BYTES
        );
    }
    let storage_tree_v2_from = boing_node::media_blob_config::resolve_storage_tree_v2_activation(
        args.storage_tree_v2_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("storage tree v2 config: {e}"))?;
    let account_tree_v3_from = boing_node::media_blob_config::resolve_account_tree_v3_activation(
        args.account_tree_v3_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("account tree v3 config: {e}"))?;
    let governance_consensus_from =
        boing_node::media_blob_config::resolve_governance_consensus_tx_activation(
            args.governance_consensus_tx_activation_height,
        )
        .map_err(|e| anyhow::anyhow!("governance consensus tx config: {e}"))?;
    if let Some(h) = governance_consensus_from {
        tracing::warn!(
            "Governance consensus txs (37–39): activation_height={h}. Every node must agree; see docs/GOVERNANCE-CONSENSUS-TX-ACTIVATION.md"
        );
    }
    let blake3_from = boing_node::media_blob_config::resolve_blake3_opcode_activation(
        args.blake3_opcode_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("blake3 opcode config: {e}"))?;
    if let Some(h) = blake3_from {
        tracing::warn!(
            "VM Blake3 opcode (0x20): activation_height={h}. Every node must agree; see docs/AUDIT-61-PROTOCOL-SEMANTICS.md"
        );
    }
    let liveness_slash_from = boing_node::media_blob_config::resolve_liveness_slash_activation(
        args.liveness_slash_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("liveness slash config: {e}"))?;
    if let Some(h) = liveness_slash_from {
        tracing::warn!(
            "Liveness slash (ReportLiveness): activation_height={h}. Every node must agree; see docs/LIVENESS-SLASH-ACTIVATION.md"
        );
    }
    let bridge_from =
        boing_node::media_blob_config::resolve_bridge_activation(args.bridge_activation_height)
            .map_err(|e| anyhow::anyhow!("bridge config: {e}"))?;
    if let Some(h) = bridge_from {
        tracing::warn!(
            "Boing↔Base bridge (BridgeLockToBase/BridgeClaimFromBase): activation_height={h}. Every node must agree; see docs/BOING-BASE-BRIDGE.md"
        );
    }
    if let Some(h) = account_tree_v3_from {
        tracing::warn!(
            "Account tree v3 (consensus): the account tree uses full-key routing from height={h}. \
             Every node must run the same value; see docs/ACCOUNT-TREE-V3-ACTIVATION.md"
        );
    }
    if let Some(h) = storage_tree_v2_from {
        tracing::warn!(
            "Storage tree v2 (consensus): per-contract storage trees use full-key routing from height={h}. \
             Every node must run the same value; see docs/STORAGE-TREE-V2-ACTIVATION.md"
        );
    }
    let blobs_root_header_from =
        boing_node::media_blob_config::resolve_blobs_root_header_activation(
            args.blobs_root_header_activation_height,
        )
        .map_err(|e| anyhow::anyhow!("blobs_root header config: {e}"))?;
    if let Some(h) = blobs_root_header_from {
        tracing::info!(
            "Media blobs Phase 3: blobs_root in BlockHeader from height={}",
            h
        );
    }
    let phase7_cap_from = boing_node::media_blob_config::resolve_media_blobs_phase7_cap_activation(
        args.media_blobs_phase7_cap_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("media blobs phase7 cap config: {e}"))?;
    if let Some(h) = phase7_cap_from {
        tracing::info!(
            "Media blobs Phase 7: raised Put/Announce cap ({} bytes) from height={} — all validators must agree",
            boing_primitives::PHASE7_ACTIVATED_MAX_MEDIA_BLOB_BYTES,
            h
        );
    }
    let bls_committee_flip_from =
        boing_node::media_blob_config::resolve_media_blobs_bls_committee_flip_activation(
            args.media_blobs_bls_committee_flip_height,
        )
        .map_err(|e| anyhow::anyhow!("media blobs BLS committee flip config: {e}"))?;
    if let Some(h) = bls_committee_flip_from {
        tracing::info!(
            "Media blobs Phase 32: BLS multi-pin committee flip (tx 32→33) from height={} — all validators must agree",
            h
        );
    }
    // A known network pins these heights in its preset; a different env/CLI value forks the node
    // at that height (audit 2026-12-12), so refuse to start instead.
    if let Some(p) = boing_node::network_preset::preset_from_env() {
        boing_node::network_preset::refuse_pinned_gate_overrides(
            &p,
            [
                media_blobs_from,
                phase7_cap_from,
                storage_tree_v2_from,
                account_tree_v3_from,
                blake3_from,
                blobs_root_header_from,
                bridge_from,
            ],
        )
        .map_err(|e| anyhow::anyhow!(e))?;
    }
    let open_set = validator_config::resolve_open_validator_set_config(
        args.validator_set.as_deref(),
        args.open_validator_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("open validator-set config: {e}"))?;
    // Known network (e.g. public testnet): default the validator list to its bootstrap anchors, so a
    // node started with only its own key still follows the real chain.
    let preset_validators = boing_node::network_preset::preset_from_env()
        .filter(|_| args.validators.is_none() && std::env::var("BOING_VALIDATORS").is_err())
        .map(|p| {
            p.anchors
                .iter()
                .map(|a| hex::encode(a.0))
                .collect::<Vec<_>>()
                .join(",")
        });
    let (validators, local_validator, validator_key) =
        validator_config::resolve_validator_config_with(
            args.validators.as_deref().or(preset_validators.as_deref()),
            args.validator_key.as_deref(),
            open_set.is_some(),
        )
        .map_err(|e| anyhow::anyhow!("validator config: {e}"))?;
    if open_set.is_some() && leader_election_is_vrf(args.leader_election.as_deref()) {
        anyhow::bail!("open validator-set mode requires round_robin leader election");
    }
    let anchor_rotation = boing_node::network_preset::resolve_anchor_rotation(
        boing_node::network_preset::preset_from_env().as_ref(),
        std::env::var("BOING_ANCHOR_ROTATION").ok().as_deref(),
    )
    .map_err(|e| anyhow::anyhow!("anchor rotation: {e}"))?;
    let open_params = open_set.as_ref().map(|c| {
        let mut p = c.params.clone();
        p.anchors = validators.clone();
        p.anchor_rotation = anchor_rotation.clone();
        (p, Duration::from_millis(c.fallback_timeout_ms))
    });
    if let Some(r) = open_params
        .as_ref()
        .and_then(|(p, _)| p.anchor_rotation.as_ref())
    {
        tracing::info!(
            "Anchor rotation: from height {} the anchors are {:?} (local {})",
            r.from_height,
            r.anchors
                .iter()
                .map(|a| hex::encode(a.0))
                .collect::<Vec<_>>(),
            hex::encode(local_validator.0)
        );
    }
    if let Some((p, t)) = &open_params {
        tracing::info!(
            "Open validator set: activation_height={} anchors={} bond={} epoch_len={} max_open={} window={} threshold_bps={} jail_cooldown={} fallback={:?}",
            p.activation_height, p.anchors.len(), p.bond, p.epoch_len, p.max_open_validators,
            p.liveness_window, p.miss_threshold_bps, p.jail_cooldown, t
        );
    }
    let stake_set = validator_config::resolve_stake_validator_set_config(
        args.validator_set.as_deref(),
        args.stake_validator_top_n,
        args.stake_validator_epoch_len,
        args.stake_validator_min_stake,
        args.stake_validator_activation_height,
    )
    .map_err(|e| anyhow::anyhow!("validator-set config: {e}"))?;
    let leader_election =
        validator_config::resolve_leader_election(args.leader_election.as_deref())
            .map_err(|e| anyhow::anyhow!("leader-election config: {e}"))?;
    tracing::info!(
        "Consensus validators={} local={} stake_set={} leader_election={:?}",
        validators.len(),
        hex::encode(local_validator.0),
        stake_set
            .as_ref()
            .map(|c| format!(
                "top_n={} epoch_len={} min_stake={} activation_height={}",
                c.top_n, c.epoch_len, c.min_stake, c.activation_height
            ))
            .unwrap_or_else(|| "off".into()),
        leader_election
    );

    if boing_node::network_preset::configured_chain_id()
        == Some(boing_node::network_preset::BOING_MAINNET_CHAIN_ID)
    {
        // Mainnet beta rails (security review 2026-11): refuse to start outside them.
        let genesis =
            boing_node::mainnet_genesis::load_mainnet_genesis().map_err(|e| anyhow::anyhow!(e))?;
        let mut gate_overrides = boing_node::mainnet_genesis::set_pinned_gate_envs();
        for (flag, set) in [
            (
                "--micro-fees-activation-height",
                args.micro_fees_activation_height.is_some(),
            ),
            (
                "--vm-hardening-activation-height",
                args.vm_hardening_activation_height.is_some(),
            ),
            (
                "--storage-tree-v2-activation-height",
                args.storage_tree_v2_activation_height.is_some(),
            ),
            (
                "--account-tree-v3-activation-height",
                args.account_tree_v3_activation_height.is_some(),
            ),
            (
                "--blake3-opcode-activation-height",
                args.blake3_opcode_activation_height.is_some(),
            ),
        ] {
            if set {
                gate_overrides.push(flag.to_string());
            }
        }
        let sync_trusted_set = std::env::var("BOING_SYNC_TRUSTED_PEERS")
            .is_ok_and(|v| v.split(',').any(|p| !p.trim().is_empty()));
        boing_node::mainnet_genesis::check_mainnet_beta_rails(
            &genesis,
            &boing_node::mainnet_genesis::BetaRailsInput {
                validators: validators.clone(),
                open_validator_set: open_set.is_some(),
                stake_validator_set: stake_set.is_some(),
                vrf_leader_election: matches!(
                    leader_election,
                    boing_consensus::LeaderElection::Vrf
                ),
                p2p_without_sync_trusted_peers: args.p2p_listen.is_some() && !sync_trusted_set,
                liveness_slash_from,
                governance_consensus_from,
                bridge_from,
                media_blobs_from,
                gate_overrides,
            },
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        tracing::info!(
            "Mainnet beta: genesis file blake3=0x{} validator={} allocations={} (rails: single validator, v12-only DEX QA registry, slashing/bridge/blobs/governance off, Blake3 from genesis)",
            hex::encode(genesis.file_hash),
            hex::encode(genesis.validator.0),
            genesis.allocations.len()
        );
    }

    let mut rate_limit = rate_limit_config_from_args(args.dev_rate_limits);
    if let Some(n) = args.pending_txs_per_sender {
        rate_limit.pending_txs_per_sender = n.max(1);
    }
    if let Some(n) = args.max_connections_per_ip {
        rate_limit.connections_per_ip = n;
    }

    // One process per data directory: a second node on the same directory corrupts it. Held until
    // the process exits.
    let _data_dir_lock =
        boing_node::data_dir_lock::acquire(&args.data_dir).map_err(|e| anyhow::anyhow!(e))?;

    let node = match &args.p2p_listen {
        Some(addr) => {
            let (mut n, mut p2p_rx) = node::BoingNode::with_p2p_and_validators(
                addr,
                Some(&args.data_dir),
                rate_limit.connections_per_ip,
                validators.clone(),
                local_validator,
                validator_key.clone(),
            )
            .map_err(|e| anyhow::anyhow!("P2P init: {}", e))?;
            if let Some(mut preset) = boing_node::network_preset::preset_from_env() {
                boing_node::network_preset::resolve_micro_fees_from(
                    args.micro_fees_activation_height,
                    &mut preset.history,
                )
                .map_err(|e| anyhow::anyhow!("micro fees config: {e}"))?;
                boing_node::network_preset::resolve_vm_hardening_from(
                    args.vm_hardening_activation_height,
                    &mut preset.history,
                )
                .map_err(|e| anyhow::anyhow!("VM hardening config: {e}"))?;
                boing_node::network_preset::resolve_consensus_fix_gates(&mut preset.history)
                    .map_err(|e| anyhow::anyhow!("consensus fix gates config: {e}"))?;
                let rewrote = boing_node::network_preset::apply_preset(&mut n, &preset);
                tracing::info!(
                    "Network preset: chain {} (historical execution eras until height {}; micro_fees_from={}; vm_hardening_from={}; equivocation_slash_from={}; vm_jump_strict_from={}; qa_canonical_from={:?}; genesis {})",
                    preset.chain_id,
                    preset.history.current_from,
                    preset.history.micro_fees_from,
                    preset.history.vm_hardening_from,
                    preset.history.equivocation_slash_from,
                    preset.history.vm_jump_strict_from,
                    preset.history.qa_canonical_from,
                    if rewrote { "set from preset" } else { "unchanged" }
                );
            }
            if let Some(cfg) = &stake_set {
                n.stake_validator_set = Some(node::StakeValidatorSetConfig {
                    top_n: cfg.top_n,
                    epoch_len: cfg.epoch_len,
                    min_stake: cfg.min_stake,
                    activation_height: cfg.activation_height,
                    bootstrap: validators.clone(),
                });
                n.restore_stake_validator_set();
                // Consensus v2 liveness reports need execution to re-derive view leaders: only
                // for a stake set without anchors (open mode keeps its own jail rule).
                if open_params.is_none() {
                    n.enable_liveness_v2_schedule(
                        cfg.epoch_len,
                        matches!(leader_election, boing_consensus::LeaderElection::Vrf),
                    );
                }
            }
            if let Some((p, t)) = &open_params {
                n.anchor_fallback_timeout = *t;
                n.enable_open_validator_set(p.clone());
            }
            if let Some(p) = &name_params {
                n.enable_name_registry(p.clone());
            }
            if let Some(h) = media_blobs_from {
                n.enable_media_blobs(h);
            }
            if let Some(h) = storage_tree_v2_from {
                n.enable_storage_tree_v2(h);
            }
            if let Some(h) = account_tree_v3_from {
                n.enable_account_tree_v3(h);
            }
            if let Some(h) = blobs_root_header_from {
                n.enable_blobs_root_header(h);
            }
            if let Some(h) = phase7_cap_from {
                n.enable_media_blobs_phase7_cap(h);
            }
            if let Some(h) = bls_committee_flip_from {
                n.enable_bls_committee_flip(h);
            }
            if let Some(h) = governance_consensus_from {
                n.enable_governance_consensus_txs(h);
            }
            if let Some(h) = blake3_from {
                n.enable_blake3_opcode(h);
            }
            if let Some(h) = liveness_slash_from {
                n.enable_liveness_slash(h);
            }
            if let Some(h) = bridge_from {
                n.enable_bridge(h).map_err(anyhow::Error::msg)?;
            }
            apply_consensus_v2(&mut n)?;
            check_liveness_v2_schedule(&n, open_params.is_some())?;
            // The stake set was restored above, before the liveness and v2 gates were set, so a
            // set recomputed then (none persisted for the boundary) ignored the v2 jail. Restore
            // again now that the jail height is known, so it matches the validators' set.
            if stake_set.is_some() {
                n.restore_stake_validator_set();
            }
            n.verify_saved_state_matches_chain_tip()
                .map_err(|e| anyhow::anyhow!(e))?;
            n.consensus.set_leader_election(leader_election);
            n.maybe_publish_vrf_proof_for_current_round();
            if rate_limit.connections_per_ip > 0 {
                tracing::info!(
                    "P2P: max simultaneous connections per remote IP = {}",
                    rate_limit.connections_per_ip
                );
            }
            let p2p = n.p2p.clone();
            // Catch-up blocks carry no commit certificate: pin block-sync to trusted peers when
            // configured (security review 2026-11). Invalid ids abort startup rather than silently
            // falling back to "sync from anyone".
            let sync_trusted: Vec<boing_p2p::PeerId> =
                match std::env::var("BOING_SYNC_TRUSTED_PEERS") {
                    Ok(raw) => {
                        let ids: Vec<&str> = raw.split(',').collect();
                        match boing_p2p::parse_peer_ids(&ids) {
                            Ok(v) => v,
                            Err(e) => {
                                eprintln!("BOING_SYNC_TRUSTED_PEERS: {e}");
                                std::process::exit(2);
                            }
                        }
                    }
                    Err(_) => Vec::new(),
                };
            if sync_trusted.is_empty() {
                if boing_node::network_preset::configured_chain_id()
                    == Some(boing_node::network_preset::BOING_MAINNET_CHAIN_ID)
                {
                    tracing::warn!(
                        "BOING_SYNC_TRUSTED_PEERS is unset on mainnet: catch-up blocks are accepted from any \
                         peer without a commit certificate. Set it to the validator / bootnode peer ids."
                    );
                }
            } else {
                let as_str: Vec<String> = sync_trusted.iter().map(|p| p.to_string()).collect();
                if let Err(e) = p2p.set_sync_trusted_peers(&as_str) {
                    logging::log_p2p_event_warn("sync_trusted_peers", &e);
                }
            }
            let sync_trusted = std::sync::Arc::new(sync_trusted);
            let node = Arc::new(RwLock::new(n));
            let node_clone = node.clone();
            let p2p_clone = p2p.clone();

            // Bootnodes are kept connected by the P2P layer: dialed now and redialed with backoff
            // whenever they drop (a one-shot dial left the node at zero peers after any disconnect).
            if let Some(ref bootnodes_str) = args.bootnodes {
                let addrs: Vec<&str> = bootnodes_str
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !addrs.is_empty() {
                    match p2p.set_bootnodes(&addrs) {
                        Ok(n) => tracing::info!(
                            "Bootnode: keeping {} of {} configured bootnode address(es) connected",
                            n,
                            addrs.len()
                        ),
                        Err(e) => logging::log_p2p_event_warn("bootnode_config", &e),
                    }
                }
            }

            let p2p_fetch = p2p.clone();
            let sync_trusted_fetch = sync_trusted.clone();
            let sync_window = std::sync::Arc::new(tokio::sync::Mutex::new(
                boing_node::sync_window::CatchupWindow::new(
                    boing_node::sync_window::pipeline_max_from_env(),
                ),
            ));
            let sync_window_fetch = sync_window.clone();
            let gossip_expensive_limiter =
                std::sync::Arc::new(boing_node::security::GossipPrecheckLimiter::new(
                    boing_node::security::DEFAULT_GOSSIP_EXPENSIVE_PRECHECK_PER_SEC,
                ));
            tokio::spawn(async move {
                while let Some(ev) = p2p_rx.recv().await {
                    match ev {
                        boing_p2p::P2pEvent::BlockReceived(block) => {
                            let mut n = node_clone.write().await;
                            match n.handle_network_block(&block) {
                                Ok(Some(h)) => tracing::info!(
                                    "P2P: committed gossip block height={} hash={:?}",
                                    block.header.height,
                                    h
                                ),
                                Ok(None) => tracing::debug!(
                                    "P2P: accepted proposal height={} (awaiting quorum)",
                                    block.header.height
                                ),
                                Err(e) => logging::log_p2p_event_warn("block_import", &e),
                            }
                        }
                        boing_p2p::P2pEvent::ConsensusV2Received(msg) => {
                            let mut n = node_clone.write().await;
                            if let Some(h) = n.on_consensus_v2_message(msg) {
                                tracing::info!("P2P: consensus v2 committed {:?}", h);
                            }
                        }
                        boing_p2p::P2pEvent::EquivocationV2Received(ev) => {
                            let mut n = node_clone.write().await;
                            if n.queue_equivocation_v2_report(ev) {
                                tracing::warn!(
                                    "P2P: queued gossiped consensus v2 equivocation report"
                                );
                            }
                        }
                        boing_p2p::P2pEvent::CommitCertFetched(cert) => {
                            let mut n = node_clone.write().await;
                            match n.on_synced_commit_cert(cert) {
                                Ok(Some(h)) => {
                                    tracing::info!("P2P: certified catch-up to height {h}")
                                }
                                Ok(None) => {}
                                Err(e) => logging::log_p2p_event_warn("commit_cert_import", &e),
                            }
                        }
                        boing_p2p::P2pEvent::BlockFetched(block) => {
                            let v2 = node_clone
                                .read()
                                .await
                                .consensus_v2_active_for(block.header.height);
                            if v2 {
                                let mut n = node_clone.write().await;
                                match n.on_synced_block_v2(block) {
                                    Ok(Some(h)) => {
                                        tracing::info!("P2P: certified catch-up to height {h}")
                                    }
                                    Ok(None) => {}
                                    Err(e) => logging::log_p2p_event_warn("block_catchup_v2", &e),
                                }
                                continue;
                            }
                            // Catch-up pipelining (see `sync_window`): import in order, buffer replies
                            // that arrived ahead of the tip, and keep several requests in flight.
                            let mut win = sync_window_fetch.lock().await;
                            win.note_block_bytes(bincode::serialized_size(&block).unwrap_or(0));
                            let mut next_block = {
                                let tip = node_clone.read().await.chain.height();
                                match win.on_fetched(tip, block) {
                                    boing_node::sync_window::Fetched::Import(b) => Some(*b),
                                    boing_node::sync_window::Fetched::Buffered
                                    | boing_node::sync_window::Fetched::Dropped => None,
                                }
                            };
                            let mut imported_any = false;
                            while let Some(b) = next_block.take() {
                                let mut n = node_clone.write().await;
                                if n.consensus_v2_active_for(b.header.height) {
                                    // Reached the v2 era mid-window: certified sync takes over.
                                    win.on_import_failed();
                                    break;
                                }
                                match n.import_network_block_catchup(&b) {
                                    Err(e) => {
                                        logging::log_p2p_event_warn("block_catchup", &e);
                                        win.on_import_failed();
                                    }
                                    Ok(()) => {
                                        tracing::info!(
                                            "P2P: catch-up imported block height={}",
                                            b.header.height
                                        );
                                        imported_any = true;
                                        let tip = n.chain.height();
                                        win.on_imported(tip);
                                        next_block = win.take_next(tip);
                                    }
                                }
                            }
                            // Keep catching up without waiting for the next sync tick.
                            if imported_any {
                                let tip = node_clone.read().await.chain.height();
                                let wanted = win.next_requests(tip);
                                drop(win);
                                let peers = sync_peers(&p2p_fetch, &sync_trusted_fetch).await;
                                for next in wanted {
                                    let Some(peer) = peers.choose(&mut rand::rngs::OsRng) else {
                                        break;
                                    };
                                    if let Err(e) =
                                        p2p_fetch.request_block(*peer, BlockRequest::ByHeight(next))
                                    {
                                        logging::log_p2p_event_warn("sync_block_request", &e);
                                    }
                                }
                            }
                        }
                        boing_p2p::P2pEvent::VoteReceived(vote) => {
                            let mut n = node_clone.write().await;
                            if let Some(h) = n.on_consensus_vote(vote) {
                                tracing::info!("P2P: quorum reached via vote, committed {:?}", h);
                            }
                        }
                        boing_p2p::P2pEvent::EquivocationReceived(ev) => {
                            let mut n = node_clone.write().await;
                            if n.on_equivocation_evidence(ev) {
                                tracing::warn!("P2P: applied gossiped equivocation slash");
                            }
                        }
                        boing_p2p::P2pEvent::VrfProofReceived(proof) => {
                            let mut n = node_clone.write().await;
                            if n.on_vrf_proof(proof) {
                                tracing::debug!("P2P: accepted gossiped VRF proof");
                            }
                        }
                        boing_p2p::P2pEvent::TransactionReceived(signed) => {
                            // `submit_transaction_from_gossip` verifies the signature first (cheapest
                            // reject) and takes `&self`, so a shared read lock is enough. Expensive
                            // VM fee prechecks are token-bucketed (issue #61 item 18).
                            let n = node_clone.read().await;
                            n.refresh_tx_sig_policy();
                            match n
                                .submit_transaction_from_gossip(signed, &gossip_expensive_limiter)
                            {
                                Ok(()) => tracing::debug!("P2P: gossip tx admitted to mempool"),
                                Err(boing_node::mempool::MempoolError::InvalidSignature)
                                | Err(boing_node::mempool::MempoolError::LegacySignature) => {
                                    logging::log_p2p_event_warn(
                                        "gossip_tx_bad_signature",
                                        &"invalid or legacy-rejected signature",
                                    )
                                }
                                Err(boing_node::mempool::MempoolError::GossipPrecheckThrottled) => {
                                    logging::log_p2p_event_warn(
                                        "gossip_tx_precheck_throttled",
                                        &"expensive gossip precheck budget exhausted",
                                    )
                                }
                                Err(e) => {
                                    logging::log_p2p_event_warn("gossip_tx_mempool_reject", &e)
                                }
                            }
                        }
                        boing_p2p::P2pEvent::MediaBlobReceived(blob) => {
                            // Only fill bytes for blobs already registered by a consensus PutBlob.
                            // Unauthenticated gossip must not create new sidecar entries (disk-fill).
                            let n = node_clone.read().await;
                            if let Some(store) = n.media_blob_store() {
                                match store.put_gossip_bytes_if_known(&blob.blob_id, &blob.data) {
                                    Ok(true) => tracing::debug!(
                                        "P2P: filled gossiped media blob bytes ({} bytes)",
                                        blob.data.len()
                                    ),
                                    Ok(false) => tracing::debug!(
                                        "P2P: ignored gossip media blob (unknown or already present)"
                                    ),
                                    Err(e) => {
                                        logging::log_p2p_event_warn("gossip_media_blob_store", &e)
                                    }
                                }
                            }
                        }
                    }
                }
            });

            let node_sync = node.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(SYNC_INTERVAL_SECS));
                loop {
                    interval.tick().await;
                    let peers = sync_peers(&p2p_clone, &sync_trusted).await;
                    let peer = match peers.choose(&mut rand::rngs::OsRng) {
                        Some(p) => *p,
                        None => continue,
                    };
                    let (height, v2, wanted) = {
                        let n = node_sync.read().await;
                        let h = n.chain.height();
                        (
                            h,
                            n.consensus_v2_active_for(h + 1),
                            n.consensus_v2_wanted_bodies(),
                        )
                    };
                    sync_window.lock().await.on_tick(height);
                    let next_height = height + 1;
                    if let Err(e) =
                        p2p_clone.request_block(peer, BlockRequest::ByHeight(next_height))
                    {
                        logging::log_p2p_event_warn("sync_block_request", &e);
                    }
                    if v2 {
                        // Consensus v2: a synced block is imported only with its commit certificate.
                        if let Err(e) = p2p_clone.request_commit_cert(peer, next_height) {
                            logging::log_p2p_event_warn("sync_cert_request", &e);
                        }
                        for h in wanted {
                            if let Err(e) = p2p_clone.request_block(peer, BlockRequest::by_hash(&h))
                            {
                                logging::log_p2p_event_warn("sync_body_request", &e);
                            }
                        }
                    }
                }
            });
            node
        }
        None => {
            let mut n = node::BoingNode::with_data_dir_and_validators(
                Some(&args.data_dir),
                validators.clone(),
                local_validator,
                validator_key,
            )
            .expect("node init");
            if let Some(mut preset) = boing_node::network_preset::preset_from_env() {
                boing_node::network_preset::resolve_micro_fees_from(
                    args.micro_fees_activation_height,
                    &mut preset.history,
                )
                .map_err(|e| anyhow::anyhow!("micro fees config: {e}"))?;
                boing_node::network_preset::resolve_vm_hardening_from(
                    args.vm_hardening_activation_height,
                    &mut preset.history,
                )
                .map_err(|e| anyhow::anyhow!("VM hardening config: {e}"))?;
                boing_node::network_preset::resolve_consensus_fix_gates(&mut preset.history)
                    .map_err(|e| anyhow::anyhow!("consensus fix gates config: {e}"))?;
                let rewrote = boing_node::network_preset::apply_preset(&mut n, &preset);
                tracing::info!(
                    "Network preset: chain {} (historical execution eras until height {}; micro_fees_from={}; vm_hardening_from={}; equivocation_slash_from={}; vm_jump_strict_from={}; qa_canonical_from={:?}; genesis {})",
                    preset.chain_id,
                    preset.history.current_from,
                    preset.history.micro_fees_from,
                    preset.history.vm_hardening_from,
                    preset.history.equivocation_slash_from,
                    preset.history.vm_jump_strict_from,
                    preset.history.qa_canonical_from,
                    if rewrote { "set from preset" } else { "unchanged" }
                );
            }
            if let Some(cfg) = &stake_set {
                n.stake_validator_set = Some(node::StakeValidatorSetConfig {
                    top_n: cfg.top_n,
                    epoch_len: cfg.epoch_len,
                    min_stake: cfg.min_stake,
                    activation_height: cfg.activation_height,
                    bootstrap: validators.clone(),
                });
                n.restore_stake_validator_set();
                // Consensus v2 liveness reports need execution to re-derive view leaders: only
                // for a stake set without anchors (open mode keeps its own jail rule).
                if open_params.is_none() {
                    n.enable_liveness_v2_schedule(
                        cfg.epoch_len,
                        matches!(leader_election, boing_consensus::LeaderElection::Vrf),
                    );
                }
            }
            if let Some((p, t)) = &open_params {
                n.anchor_fallback_timeout = *t;
                n.enable_open_validator_set(p.clone());
            }
            if let Some(p) = &name_params {
                n.enable_name_registry(p.clone());
            }
            if let Some(h) = media_blobs_from {
                n.enable_media_blobs(h);
            }
            if let Some(h) = storage_tree_v2_from {
                n.enable_storage_tree_v2(h);
            }
            if let Some(h) = account_tree_v3_from {
                n.enable_account_tree_v3(h);
            }
            if let Some(h) = blobs_root_header_from {
                n.enable_blobs_root_header(h);
            }
            if let Some(h) = phase7_cap_from {
                n.enable_media_blobs_phase7_cap(h);
            }
            if let Some(h) = bls_committee_flip_from {
                n.enable_bls_committee_flip(h);
            }
            if let Some(h) = governance_consensus_from {
                n.enable_governance_consensus_txs(h);
            }
            if let Some(h) = blake3_from {
                n.enable_blake3_opcode(h);
            }
            if let Some(h) = liveness_slash_from {
                n.enable_liveness_slash(h);
            }
            if let Some(h) = bridge_from {
                n.enable_bridge(h).map_err(anyhow::Error::msg)?;
            }
            apply_consensus_v2(&mut n)?;
            check_liveness_v2_schedule(&n, open_params.is_some())?;
            // The stake set was restored above, before the liveness and v2 gates were set, so a
            // set recomputed then (none persisted for the boundary) ignored the v2 jail. Restore
            // again now that the jail height is known, so it matches the validators' set.
            if stake_set.is_some() {
                n.restore_stake_validator_set();
            }
            n.verify_saved_state_matches_chain_tip()
                .map_err(|e| anyhow::anyhow!(e))?;
            n.consensus.set_leader_election(leader_election);
            n.maybe_publish_vrf_proof_for_current_round();
            Arc::new(RwLock::new(n))
        }
    };

    {
        let mut n = node.write().await;
        n.mempool
            .set_max_pending_per_sender(rate_limit.pending_txs_per_sender.max(1) as usize);
    }
    tracing::info!(
        "Mempool: max pending txs per sender = {}",
        rate_limit.pending_txs_per_sender.max(1)
    );

    if args.qa_registry.is_some() || args.qa_pool_config.is_some() {
        let mut n = node.write().await;
        let registry = if let Some(ref path) = args.qa_registry {
            let bytes =
                std::fs::read(path).map_err(|e| anyhow::anyhow!("read --qa-registry: {}", e))?;
            let r = boing_qa::rule_registry_from_json(&bytes)
                .map_err(|e| anyhow::anyhow!("qa_registry JSON: {}", e))?;
            r.validate()
                .map_err(|e| anyhow::anyhow!("qa_registry: {}", e))?;
            r
        } else {
            n.mempool.qa_registry().clone()
        };
        let pool_cfg = if let Some(ref path) = args.qa_pool_config {
            let bytes =
                std::fs::read(path).map_err(|e| anyhow::anyhow!("read --qa-pool-config: {}", e))?;
            let c = boing_qa::qa_pool_config_from_json(&bytes)
                .map_err(|e| anyhow::anyhow!("qa_pool_config JSON: {}", e))?;
            c.validate()
                .map_err(|e| anyhow::anyhow!("qa_pool_config: {}", e))?;
            c
        } else {
            n.qa_pool.governance_config()
        };
        n.set_qa_policy(registry, pool_cfg);
        tracing::info!("Applied QA policy from CLI (--qa-registry / --qa-pool-config)");
    }
    if args.qa_registry.is_none()
        && boing_node::network_preset::configured_chain_id()
            == Some(boing_node::network_preset::BOING_MAINNET_CHAIN_ID)
    {
        // Mainnet beta: admit exactly what blocks will execute (the committed v12-only registry),
        // so a v1–v10 pool deploy is refused at the mempool instead of failing in a block.
        let mut n = node.write().await;
        let (registry, _) = boing_execution::canonical_qa_policy(&n.state);
        n.mempool.set_qa_registry(registry);
    }

    if let Some(ref path) = args.network_fee_config {
        let bytes =
            std::fs::read(path).map_err(|e| anyhow::anyhow!("read --network-fee-config: {}", e))?;
        let policy = boing_tokenomics::network_fee_policy_from_json(&bytes)
            .map_err(|e| anyhow::anyhow!("network_fee_config JSON: {}", e))?;
        policy
            .validate()
            .map_err(|e| anyhow::anyhow!("network_fee_config: {}", e))?;
        let mut n = node.write().await;
        n.set_fee_policy(policy);
        tracing::info!("Applied network fee policy from CLI (--network-fee-config)");
    }

    // Testnet faucet: ensure faucet account exists and pass signer to RPC
    let faucet_signer = if args.faucet_enable {
        let (key, public_seed) =
            faucet::resolve_faucet_signing_key(boing_node::network_preset::configured_chain_id())
                .map_err(|e| anyhow::anyhow!(e))?;
        let faucet_id = faucet::faucet_account_of(&key);
        if public_seed {
            tracing::warn!(
                "Faucet signs with the public-seed genesis key (account {}): anyone can spend from it. \
                 Set {} for a shared network.",
                hex::encode(faucet_id.0),
                faucet::FAUCET_SECRET_KEY_FILE_ENV
            );
        } else {
            tracing::info!("Faucet account {}", hex::encode(faucet_id.0));
        }
        let mut n = node.write().await;
        // Second check against the chain id of the installed network history (not only BOING_CHAIN_ID).
        boing_node::network_preset::check_mainnet_guards(
            boing_node::network_preset::effective_chain_id(n.executor.execution_history()),
            true,
            true,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        if n.state.get(&faucet_id).is_none() && !public_seed && n.chain.height() != 0 {
            tracing::warn!(
                "Faucet account {} has no balance yet: fund it with a transfer before serving requests",
                hex::encode(faucet_id.0)
            );
        } else if n.state.get(&faucet_id).is_none() {
            // Only fund at genesis. Mid-chain inserts change the committed state root and diverge
            // from peers that already share the tip (issue #61 item 1).
            if n.chain.height() != 0 {
                tracing::error!(
                    "Faucet enabled but account {} is missing at height {}; refusing to mint outside genesis (set genesis allocations / restart from matching state)",
                    hex::encode(faucet_id.0),
                    n.chain.height()
                );
            } else {
                let initial = n
                    .executor
                    .denomination_at(0)
                    .scale(faucet::FAUCET_INITIAL_BALANCE);
                n.state.insert(Account {
                    id: faucet_id,
                    state: AccountState {
                        balance: initial,
                        nonce: 0,
                        stake: 0,
                        ..Default::default()
                    },
                });
                n.refresh_native_aggregates();
                tracing::info!(
                    "Faucet account initialized at genesis with {} BOING",
                    faucet::FAUCET_INITIAL_BALANCE
                );
            }
        }
        drop(n);
        Some(Arc::new(key))
    } else {
        None
    };

    let operator_rpc_token = std::env::var("BOING_OPERATOR_RPC_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| -> Arc<str> { s.into() });
    if operator_rpc_token.is_some() {
        tracing::info!(
            "BOING_OPERATOR_RPC_TOKEN is set: boing_operatorApplyQaPolicy / boing_operatorApplyFeePolicy require X-Boing-Operator; boing_qaPoolVote requires it only when public_membership is false; GET /v1/media/blob?id=… also accepts this token"
        );
    } else {
        tracing::warn!(
            "BOING_OPERATOR_RPC_TOKEN is not set: operator RPC methods (fee/QA policy, slash appeals, admin-only boing_qaPoolVote, blob sample offers) are disabled"
        );
    }
    if std::env::var("BOING_BLOB_DOWNLOAD_TOKENS")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .is_some()
    {
        tracing::info!(
            "BOING_BLOB_DOWNLOAD_TOKENS is set: dedicated media-blob download credentials accepted on GET /v1/media/blob?id=…"
        );
    }

    let (head_broadcast_tx, _) = tokio::sync::broadcast::channel::<serde_json::Value>(256);
    {
        let mut n = node.write().await;
        n.head_broadcast = Some(std::sync::Arc::new(head_broadcast_tx.clone()));
        n.emit_head_subscriber_event();
    }

    let rpc_addr = format!("0.0.0.0:{}", args.rpc_port);
    rpc::log_rpc_config_banner(&rpc_addr, rate_limit.requests_per_sec);
    tracing::info!(
        "Boing node initialized. validator={} rpc={} data_dir={} faucet={} (WebSocket newHeads: ws://{}/ws)",
        args.validator,
        rpc_addr,
        args.data_dir,
        args.faucet_enable,
        rpc_addr
    );
    let listener = tokio::net::TcpListener::bind(&rpc_addr).await?;
    if args.faucet_enable {
        rpc::set_faucet_grant_ledger_dir(std::path::Path::new(&args.data_dir));
    }
    // Prepare genesis and restored state before serving read-only proofs.
    {
        let mut n = node.write().await;
        let height = n.chain.height();
        n.state.state_root_at_height(height);
    }
    let app = rpc::rpc_router(
        node.clone(),
        &rate_limit,
        faucet_signer,
        operator_rpc_token,
        Some(head_broadcast_tx),
    );
    // ConnectInfo is required for per-IP HTTP JSON-RPC rate limiting (issue #61 item 16).
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    );

    if args.validator {
        let node_clone = node.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(BLOCK_TIME_SECS));
            loop {
                interval.tick().await;
                let mut n = node_clone.write().await;
                n.tick_liveness();
                n.tick_proposal_timeout();
                if let Some(h) = n.produce_block_if_ready() {
                    tracing::info!("Produced block: {:?}", h);
                }
            }
        });
    }

    let shutdown = async {
        #[cfg(unix)]
        tokio::select! {
            _ = terminate.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    };
    // Stop accepting RPC work, then wait for in-flight state writes to finish.
    tokio::select! {
        result = std::future::IntoFuture::into_future(server) => result?,
        _ = shutdown => {},
    }
    *shutdown_guard = Some(node.write_owned().await);
    tracing::info!("Shutdown barrier reached: node writes drained");
    Ok(())
}

/// Turn on consensus v2 at the configured activation height (see
/// [`boing_node::network_preset::consensus_v2_from`]).
fn apply_consensus_v2(n: &mut node::BoingNode) -> anyhow::Result<()> {
    let history = n.executor.execution_history().cloned();
    let from = boing_node::network_preset::consensus_v2_from(history.as_ref())
        .map_err(|e| anyhow::anyhow!("consensus v2 config: {e}"))?;
    let chain_id = boing_node::network_preset::effective_chain_id(history.as_ref()).unwrap_or(0);
    match from {
        Some(h) => {
            // Consensus v2 signs every proposal, vote and timeout. A validator whose signatures
            // count toward v2 quorums but that has no key can never sign one, so the chain stalls
            // at `h` (testnet, 2026-12-12: keyless anchor 0x0101…01 at 210,000).
            if n.validator_signing_key.is_none() {
                let me = n.producer.proposer();
                if n.consensus.v2_membership().counting_set().contains(&me) {
                    tracing::error!(
                        "consensus v2 starts at height {h}, but this validator ({}) counts toward v2 \
                         quorums and has no signing key (--validator-key / BOING_VALIDATOR_KEY): it \
                         cannot sign proposals, votes or timeouts, so the chain will stall at {h}",
                        hex::encode(me.0)
                    );
                }
            }
            n.enable_consensus_v2(h, chain_id);
            tracing::info!(
                "Consensus v2 (locked two-phase BFT, commit certificates) from height {h}, chain id {chain_id}"
            );
        }
        None => tracing::warn!(
            "Consensus v2 is not scheduled (BOING_CONSENSUS_V2_FROM unset on a network with history): \
             the legacy single-round consensus is in use"
        ),
    }
    Ok(())
}

/// Audit 2026-12-12: whether a `ReportLivenessV2` succeeds depends on the leader schedule, which
/// comes from the stake-set flags. A node with liveness slashing and consensus v2 on but no
/// schedule (e.g. a follower started without the stake-set config) would fail reports that
/// validators execute, and fork. Refuse to start instead. Open-mode chains have no v2 schedule on
/// any node, so every node fails those reports alike.
fn check_liveness_v2_schedule(n: &node::BoingNode, open_mode: bool) -> anyhow::Result<()> {
    let vm = n.executor.vm();
    if !open_mode
        && vm.liveness_slash_from().is_some()
        && vm.consensus_v2_from().is_some()
        && vm.liveness_v2_schedule().is_none()
    {
        anyhow::bail!(
            "liveness slashing and consensus v2 are both on, but this node has no stake validator \
             set config, so it can't check ReportLivenessV2 the way validators do. Start it with \
             the network's stake-set flags (same epoch length and --leader-election), or unset \
             BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT if the network doesn't use it."
        );
    }
    Ok(())
}

/// Connected peers eligible for block-sync: all of them, or only `trusted` when non-empty.
async fn sync_peers(
    p2p: &boing_p2p::P2pNode,
    trusted: &[boing_p2p::PeerId],
) -> Vec<boing_p2p::PeerId> {
    let peers = p2p.connected_peers().await;
    if trusted.is_empty() {
        peers
    } else {
        peers.into_iter().filter(|p| trusted.contains(p)).collect()
    }
}

#[cfg(test)]
mod chain_id_flag_tests {
    use super::{chain_id_env_from_flag, Args};
    use clap::Parser;

    #[test]
    fn flag_parses_and_is_optional() {
        let a = Args::try_parse_from(["boing-node", "--chain-id", "6913"]).unwrap();
        assert_eq!(a.chain_id, Some(6913));
        assert_eq!(Args::try_parse_from(["boing-node"]).unwrap().chain_id, None);
        assert!(Args::try_parse_from(["boing-node", "--chain-id", "testnet"]).is_err());
    }

    #[test]
    fn flag_exports_env_only_when_needed() {
        assert_eq!(chain_id_env_from_flag(None, None), Ok(None));
        assert_eq!(chain_id_env_from_flag(None, Some("6913")), Ok(None));
        assert_eq!(
            chain_id_env_from_flag(Some(6913), None),
            Ok(Some("6913".into()))
        );
        assert_eq!(
            chain_id_env_from_flag(Some(6913), Some("  ")),
            Ok(Some("6913".into()))
        );
        assert_eq!(chain_id_env_from_flag(Some(6913), Some(" 6913 ")), Ok(None));
    }

    #[test]
    fn flag_rejects_a_conflicting_env() {
        assert!(chain_id_env_from_flag(Some(6913), Some("6914"))
            .unwrap_err()
            .contains("conflicts"));
        assert!(chain_id_env_from_flag(Some(6913), Some("nope"))
            .unwrap_err()
            .contains("not a number"));
    }
}
