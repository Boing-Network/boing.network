//! Disk persistence for chain and state.
//!
//! Persists blocks and state to the data directory so the node can resume
//! after restart without losing data.

use std::path::{Path, PathBuf};

use boing_governance::{Governance, SlashRegistry};
use boing_primitives::{
    decode_bls_dual_key_registry, encode_bls_dual_key_registry, AccountId, AccountState, Block,
    BlsDualKeyRegistry, ConsensusVote, ExecutionReceipt, Hash, PHASE27_BLS_DUAL_KEY_REGISTRY_FILE,
};
use boing_qa::pool_config::QaPoolGovernanceConfig;
use boing_qa::RuleRegistry;
use boing_state::{ContractStorageEntry, LegacyQaPendingRecord, QaPendingRecord, StateStore};
use boing_tokenomics::NetworkFeePolicy;

use crate::chain::ChainState;

// --- Bounded deserialization of local persistence -------------------------------------------------
// A corrupt, truncated or tampered data dir must not make the node allocate unbounded memory at
// startup. Files are size-checked *before* being read, and bincode decoding runs with a byte limit
// (same fixint / trailing-bytes semantics as `bincode::serialize`/`deserialize`, so existing files
// load unchanged).

/// Cap for small per-height / metadata files (`receipts_<h>.bin`, `meta.bin`, `qa_pending.bin`).
pub const MAX_PERSIST_SMALL_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Cap for one persisted block file.
pub const MAX_PERSIST_BLOCK_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Cap for registry sidecars (names, open validators, sample offers, slash appeals, ...).
pub const MAX_PERSIST_REGISTRY_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Default cap for the full state snapshot `accounts.bin` (override: `BOING_PERSIST_MAX_STATE_BYTES`).
pub const DEFAULT_MAX_PERSIST_STATE_BYTES: u64 = 32 * 1024 * 1024 * 1024;

pub type ObservedVotesMap = std::collections::HashMap<(u64, AccountId), ConsensusVote>;

fn max_state_file_bytes() -> u64 {
    std::env::var("BOING_PERSIST_MAX_STATE_BYTES")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_PERSIST_STATE_BYTES)
}

/// Read `path`, refusing files larger than `max` bytes (checked via metadata before reading).
pub fn read_file_limited(path: &Path, max: u64) -> Result<Vec<u8>, PersistenceError> {
    let len = std::fs::metadata(path)?.len();
    if len > max {
        return Err(PersistenceError::Serialization(format!(
            "{} is {len} bytes, over the {max}-byte persistence limit",
            path.display()
        )));
    }
    Ok(std::fs::read(path)?)
}

/// Decode bincode with a hard byte limit (see module note above).
pub fn decode_bincode_limited<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    max: u64,
) -> Result<T, PersistenceError> {
    use bincode::Options;
    if bytes.len() as u64 > max {
        return Err(PersistenceError::Serialization(format!(
            "payload is {} bytes, over the {max}-byte persistence limit",
            bytes.len()
        )));
    }
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .allow_trailing_bytes()
        .with_limit(max)
        .deserialize(bytes)
        .map_err(|e| PersistenceError::Serialization(e.to_string()))
}

/// Write `bytes` to `path` via a same-directory temp file + rename (crash-safe).
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), PersistenceError> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    // A rename alone can expose a zero-length file after abrupt VM shutdown.
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

const CHAIN_DIR: &str = "chain";
const BLOCKS_DIR: &str = "blocks";
const CHAIN_META_FILE: &str = "meta.bin";
/// Last round this validator signed a local consensus vote (anti-equivocation across restarts).
const LAST_LOCAL_VOTE_ROUND_FILE: &str = "last_local_vote_round.bin";
/// Consensus v2 safety state (what this validator signed at the current height, and its lock).
const BFT_SAFETY_FILE: &str = "bft_safety.bin";
/// Consensus v2 commit certificates, one file per height.
const COMMIT_CERTS_DIR: &str = "commit_certs";
/// Bounded peer `(round, validator) → vote` window for equivocation evidence across restarts (M3).
const OBSERVED_VOTES_FILE: &str = "observed_votes.bin";
const STATE_DIR: &str = "state";
const STATE_FILE: &str = "accounts.bin";
const QA_REGISTRY_FILE: &str = "qa_registry.json";
const QA_POOL_CONFIG_FILE: &str = "qa_pool_config.json";
const NETWORK_FEE_CONFIG_FILE: &str = "network_fee_config.json";
const QA_PENDING_FILE: &str = "qa_pending.bin";
/// On-chain QA pending items once any carries an entry timestamp (QA v2). Records without one stay
/// in [`QA_PENDING_FILE`] in the pre-v2 layout, so an older binary still reads them.
const QA_PENDING_V2_FILE: &str = "qa_pending.v2.bin";
const OPEN_VALIDATORS_FILE: &str = "open_validators.bin";
const NAMES_FILE: &str = "names.bin";
const SAMPLE_OFFERS_FILE: &str = "sample_offers_registry.bin";
const SAMPLE_SERVE_FILE: &str = "sample_serve_challenges.bin";
const SLASH_APPEALS_FILE: &str = "slash_appeals_registry.bin";
const GOVERNANCE_REGISTRY_FILE: &str = "governance_registry.bin";
const GOVERNANCE_REGISTRY_MAGIC: &[u8; 4] = b"BGR1";
const GOVERNANCE_REGISTRY_VERSION_V1: u32 = 1;
const QA_POLICY_FILE: &str = "qa_policy_registry.bin";
const QA_POLICY_MAGIC: &[u8; 4] = b"BQP1";
/// Phase 17+ on-disk envelope magic for `slash_appeals_registry.bin`.
const SLASH_APPEALS_MAGIC: &[u8; 4] = b"BSAR";
/// Phase 17 payload version (weighted ResolveVote, no ballot).
const SLASH_APPEALS_VERSION_V2: u32 = 2;
/// Phase 18 payload version (weighted ResolveVote + optional ballot).
const SLASH_APPEALS_VERSION_V3: u32 = 3;
/// Phase 20 payload version (electorate W snapshot + pin-set commitment).
const SLASH_APPEALS_VERSION_V4: u32 = 4;
/// Phase 21 payload version (resolve_deadline + Expired status).
const SLASH_APPEALS_VERSION_V5: u32 = 5;
/// Node-local jailing snapshots (not committed to the state root).
const OPEN_VALIDATOR_JAIL_STATS_FILE: &str = "open_validator_jail_stats.bin";
const SLASH_REGISTRY_FILE: &str = "slash_registry.json";
/// Phased governance proposals (operator-driven MVP; audit #61 item 41).
const GOVERNANCE_FILE: &str = "governance.json";
/// Phase 27 host-local BLS dual-key registry (not slash V5 / not state-root).
const BLS_DUAL_KEY_REGISTRY_FILE: &str = PHASE27_BLS_DUAL_KEY_REGISTRY_FILE;

/// Encode `SlashAppealRegistry` as Phase 21 V5 envelope: magic + u32 version + bincode.
pub fn encode_slash_appeals_v5(
    reg: &boing_state::SlashAppealRegistry,
) -> Result<Vec<u8>, PersistenceError> {
    let payload =
        bincode::serialize(reg).map_err(|e| PersistenceError::Serialization(e.to_string()))?;
    let mut out = Vec::with_capacity(4 + 4 + payload.len());
    out.extend_from_slice(SLASH_APPEALS_MAGIC);
    out.extend_from_slice(&SLASH_APPEALS_VERSION_V5.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Encode a raw V4-shaped payload as Phase 20 V4 envelope (tests / migration fixtures).
pub fn encode_slash_appeals_v4_fixture(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 + payload.len());
    out.extend_from_slice(SLASH_APPEALS_MAGIC);
    out.extend_from_slice(&SLASH_APPEALS_VERSION_V4.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Encode a raw V3-shaped payload as Phase 18 V3 envelope (tests / migration fixtures).
pub fn encode_slash_appeals_v3_fixture(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 + payload.len());
    out.extend_from_slice(SLASH_APPEALS_MAGIC);
    out.extend_from_slice(&SLASH_APPEALS_VERSION_V3.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Encode as Phase 17 V2 envelope (tests / migration fixtures). Prefer [`encode_slash_appeals_v5`].
pub fn encode_slash_appeals_v2_fixture(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 + payload.len());
    out.extend_from_slice(SLASH_APPEALS_MAGIC);
    out.extend_from_slice(&SLASH_APPEALS_VERSION_V2.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// Decode slash-appeals registry: V5 envelope, else V4 (derive resolve_deadline), else V3
/// (legacy snapshot sentinel), else V2 (ballot=None), else legacy Phase 16 bool votes
/// (weight=0), else Phase 14/15 (empty votes). Corrupt → hard error (no wipe).
pub fn decode_slash_appeals(
    bytes: &[u8],
) -> Result<boing_state::SlashAppealRegistry, PersistenceError> {
    if bytes.len() >= 8 && &bytes[..4] == SLASH_APPEALS_MAGIC {
        let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if ver == SLASH_APPEALS_VERSION_V5 {
            return bincode::deserialize(&bytes[8..])
                .map_err(|e| PersistenceError::Serialization(e.to_string()));
        }
        if ver == SLASH_APPEALS_VERSION_V4 {
            return boing_state::SlashAppealRegistry::from_legacy_phase20_v4(&bytes[8..])
                .map_err(PersistenceError::Serialization);
        }
        if ver == SLASH_APPEALS_VERSION_V3 {
            return boing_state::SlashAppealRegistry::from_legacy_phase18_v3(&bytes[8..])
                .map_err(PersistenceError::Serialization);
        }
        if ver == SLASH_APPEALS_VERSION_V2 {
            return boing_state::SlashAppealRegistry::from_legacy_phase17_v2(&bytes[8..])
                .map_err(PersistenceError::Serialization);
        }
        return Err(PersistenceError::Serialization(format!(
            "unsupported slash_appeals_registry.bin version {ver}"
        )));
    }
    // Legacy bare bincode: try Phase 16 (bool votes) then Phase 14/15 (no votes).
    if let Ok(reg) = boing_state::SlashAppealRegistry::from_legacy_phase16(bytes) {
        return Ok(reg);
    }
    if let Ok(reg) = boing_state::SlashAppealRegistry::from_legacy_phase14(bytes) {
        return Ok(reg);
    }
    Err(PersistenceError::Serialization(
        "corrupt or unsupported slash_appeals_registry.bin (not V5, V4, V3, V2, Phase 16, or Phase 14/15)"
            .into(),
    ))
}

/// Encode committed governance registry: magic + u32 version + bincode.
pub fn encode_governance_registry_v1(
    reg: &boing_state::GovernanceRegistry,
) -> Result<Vec<u8>, PersistenceError> {
    let payload =
        bincode::serialize(reg).map_err(|e| PersistenceError::Serialization(e.to_string()))?;
    let mut out = Vec::with_capacity(4 + 4 + payload.len());
    out.extend_from_slice(GOVERNANCE_REGISTRY_MAGIC);
    out.extend_from_slice(&GOVERNANCE_REGISTRY_VERSION_V1.to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

pub fn decode_governance_registry(
    bytes: &[u8],
) -> Result<boing_state::GovernanceRegistry, PersistenceError> {
    if bytes.len() >= 8 && &bytes[..4] == GOVERNANCE_REGISTRY_MAGIC {
        let ver = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if ver == GOVERNANCE_REGISTRY_VERSION_V1 {
            return bincode::deserialize(&bytes[8..])
                .map_err(|e| PersistenceError::Serialization(e.to_string()));
        }
        return Err(PersistenceError::Serialization(format!(
            "unsupported governance_registry.bin version {ver}"
        )));
    }
    Err(PersistenceError::Serialization(
        "corrupt or unsupported governance_registry.bin".into(),
    ))
}

/// Encode committed QA policy: magic + bincode.
pub fn encode_qa_policy_v1(
    p: &boing_state::CommittedQaPolicy,
) -> Result<Vec<u8>, PersistenceError> {
    let payload =
        bincode::serialize(p).map_err(|e| PersistenceError::Serialization(e.to_string()))?;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(QA_POLICY_MAGIC);
    out.extend_from_slice(&payload);
    Ok(out)
}

pub fn decode_qa_policy(bytes: &[u8]) -> Result<boing_state::CommittedQaPolicy, PersistenceError> {
    if bytes.len() >= 4 && &bytes[..4] == QA_POLICY_MAGIC {
        return bincode::deserialize(&bytes[4..])
            .map_err(|e| PersistenceError::Serialization(e.to_string()));
    }
    Err(PersistenceError::Serialization(
        "corrupt or unsupported qa_policy_registry.bin".into(),
    ))
}

/// Chain metadata stored on disk.
#[derive(serde::Serialize, serde::Deserialize)]
struct ChainMeta {
    height: u64,
    latest_hash: Hash,
}

/// Persisted state: accounts and contract data.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct PersistedState {
    accounts: Vec<(AccountId, AccountState)>,
    contract_code: Vec<(AccountId, Vec<u8>)>,
    contract_storage: Vec<ContractStorageEntry>,
}

#[derive(Debug, thiserror::Error)]
pub enum PersistenceError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Serialization(String),
}

/// Heights read per round by [`load_heights_parallel`] (bounds memory held before the sink runs).
const LOAD_BATCH_HEIGHTS: u64 = 2048;
/// Upper bound for reader threads at startup.
const LOAD_MAX_THREADS: usize = 16;

/// Reader threads for the startup load: `BOING_PERSIST_LOAD_THREADS` (1 = sequential), else the
/// machine's parallelism, capped at [`LOAD_MAX_THREADS`].
fn load_threads() -> usize {
    parse_load_threads(
        std::env::var("BOING_PERSIST_LOAD_THREADS").ok().as_deref(),
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    )
}

fn parse_load_threads(raw: Option<&str>, available: usize) -> usize {
    raw.and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(available)
        .clamp(1, LOAD_MAX_THREADS)
}

/// Run `load` for every height in `first..=last` on several threads and pass the results to `sink`
/// strictly in ascending height order. Stops at the first error (the lowest failing height).
fn load_heights_parallel<T: Send>(
    first: u64,
    last: u64,
    load: impl Fn(u64) -> Result<T, PersistenceError> + Sync,
    sink: impl FnMut(u64, T) -> Result<(), PersistenceError>,
) -> Result<(), PersistenceError> {
    load_heights_with_threads(first, last, load_threads(), load, sink)
}

fn load_heights_with_threads<T: Send>(
    first: u64,
    last: u64,
    threads: usize,
    load: impl Fn(u64) -> Result<T, PersistenceError> + Sync,
    mut sink: impl FnMut(u64, T) -> Result<(), PersistenceError>,
) -> Result<(), PersistenceError> {
    if first > last {
        return Ok(());
    }
    let threads = threads.max(1);
    let load = &load;
    let mut lo = first;
    loop {
        let hi = lo.saturating_add(LOAD_BATCH_HEIGHTS - 1).min(last);
        let n = (hi - lo + 1) as usize;
        let mut slots: Vec<Option<Result<T, PersistenceError>>> = Vec::with_capacity(n);
        slots.resize_with(n, || None);
        if threads == 1 || n < threads * 4 {
            for (i, slot) in slots.iter_mut().enumerate() {
                *slot = Some(load(lo + i as u64));
            }
        } else {
            let per = n.div_ceil(threads);
            std::thread::scope(|scope| {
                for (c, chunk) in slots.chunks_mut(per).enumerate() {
                    let base = lo + (c * per) as u64;
                    scope.spawn(move || {
                        for (i, slot) in chunk.iter_mut().enumerate() {
                            *slot = Some(load(base + i as u64));
                        }
                    });
                }
            });
        }
        for (i, slot) in slots.into_iter().enumerate() {
            let value = slot.expect("every height in the batch was loaded")?;
            sink(lo + i as u64, value)?;
        }
        if hi == last {
            return Ok(());
        }
        lo = hi + 1;
    }
}

/// Progress lines for a long startup load, at most one every few seconds, so a node reading a large
/// data dir does not look hung.
struct LoadProgress {
    what: &'static str,
    total: u64,
    done: u64,
    started: std::time::Instant,
    last_log: std::time::Instant,
}

impl LoadProgress {
    fn new(what: &'static str, total: u64) -> Self {
        let now = std::time::Instant::now();
        Self {
            what,
            total,
            done: 0,
            started: now,
            last_log: now,
        }
    }

    fn tick(&mut self) {
        self.done += 1;
        let finished = self.done == self.total;
        if self.last_log.elapsed() >= std::time::Duration::from_secs(5)
            || (finished && self.started.elapsed() >= std::time::Duration::from_secs(5))
        {
            self.last_log = std::time::Instant::now();
            tracing::info!(
                "Loading saved chain: {} {} of {} ({}%)",
                self.what,
                self.done,
                self.total,
                self.done.saturating_mul(100) / self.total.max(1)
            );
        }
    }
}

/// Disk-backed persistence for chain and state.
#[derive(Clone, Debug)]
pub struct Persistence {
    base: PathBuf,
}

impl Persistence {
    pub fn new(base: impl AsRef<Path>) -> Self {
        Self {
            base: base.as_ref().to_path_buf(),
        }
    }

    /// Data directory this persistence reads and writes.
    pub fn base(&self) -> &Path {
        &self.base
    }

    fn chain_dir(&self) -> PathBuf {
        self.base.join(CHAIN_DIR)
    }

    fn blocks_dir(&self) -> PathBuf {
        self.chain_dir().join(BLOCKS_DIR)
    }

    fn state_dir(&self) -> PathBuf {
        self.base.join(STATE_DIR)
    }

    /// Ensure required directories exist.
    pub fn ensure_dirs(&self) -> Result<(), PersistenceError> {
        std::fs::create_dir_all(self.blocks_dir())?;
        std::fs::create_dir_all(self.state_dir())?;
        Ok(())
    }

    /// Write height-0 genesis if `chain/blocks/0.bin` is missing.
    ///
    /// Production nodes used to persist only produced/imported blocks (height ≥ 1).
    /// [`Self::load_chain`] requires `0.bin`; without this backfill a restart silently
    /// starts a new chain while later blocks remain on disk.
    pub fn save_genesis_if_missing(&self, genesis: &Block) -> Result<bool, PersistenceError> {
        if genesis.header.height != 0 {
            return Err(PersistenceError::Serialization(
                "save_genesis_if_missing requires a height-0 block".into(),
            ));
        }
        self.ensure_dirs()?;
        let path = self.blocks_dir().join("0.bin");
        if path.exists() {
            return Ok(false);
        }
        self.save_block(genesis)?;
        Ok(true)
    }

    /// Save a single block to disk (append).
    pub fn save_block(&self, block: &Block) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let path = self
            .blocks_dir()
            .join(format!("{}.bin", block.header.height));
        let bytes = bincode::serialize(block)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    /// Load one block by height from disk (for heights pruned from the in-memory window).
    pub fn load_block(&self, height: u64) -> Result<Option<Block>, PersistenceError> {
        let path = self.blocks_dir().join(format!("{height}.bin"));
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_BLOCK_FILE_BYTES)?;
        let block = Block::from_bincode(&bytes)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        Ok(Some(block))
    }

    /// Persist consensus v2 safety state (votes / timeouts / proposals signed at the current
    /// height, and the lock). Durable (`fsync` before rename): it is written **before** the node
    /// broadcasts what it signed, so a crash can never make it sign a conflicting message.
    pub fn save_bft_safety_state(
        &self,
        st: &boing_consensus::BftSafetyState,
    ) -> Result<(), PersistenceError> {
        use std::io::Write;
        self.ensure_dirs()?;
        let path = self.chain_dir().join(BFT_SAFETY_FILE);
        let bytes =
            bincode::serialize(st).map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        let tmp = path.with_extension("bin.tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        if let Ok(dir) = std::fs::File::open(self.chain_dir()) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    pub fn load_bft_safety_state(
        &self,
    ) -> Result<Option<boing_consensus::BftSafetyState>, PersistenceError> {
        let path = self.chain_dir().join(BFT_SAFETY_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        Ok(Some(decode_bincode_limited(
            &bytes,
            MAX_PERSIST_SMALL_FILE_BYTES,
        )?))
    }

    /// Persist the consensus v2 commit certificate of the block at `height` (served to syncing
    /// peers, security review C1).
    pub fn save_commit_cert(
        &self,
        height: u64,
        cert: &boing_primitives::QuorumCert,
    ) -> Result<(), PersistenceError> {
        let dir = self.chain_dir().join(COMMIT_CERTS_DIR);
        std::fs::create_dir_all(&dir)?;
        let bytes =
            bincode::serialize(cert).map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&dir.join(format!("{height}.bin")), &bytes)
    }

    pub fn load_commit_cert(
        &self,
        height: u64,
    ) -> Result<Option<boing_primitives::QuorumCert>, PersistenceError> {
        let path = self
            .chain_dir()
            .join(COMMIT_CERTS_DIR)
            .join(format!("{height}.bin"));
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        Ok(Some(decode_bincode_limited(
            &bytes,
            MAX_PERSIST_SMALL_FILE_BYTES,
        )?))
    }

    /// Persist the last round this node cast a local consensus vote.
    pub fn save_last_local_vote_round(&self, round: u64) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let path = self.chain_dir().join(LAST_LOCAL_VOTE_ROUND_FILE);
        let bytes = bincode::serialize(&round)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    pub fn load_last_local_vote_round(&self) -> Result<Option<u64>, PersistenceError> {
        let path = self.chain_dir().join(LAST_LOCAL_VOTE_ROUND_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let round: u64 = decode_bincode_limited(&bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;
        Ok(Some(round))
    }

    /// Persist the bounded peer vote window (`Vec<(round, validator, vote)>`).
    pub fn save_observed_votes(
        &self,
        votes: &std::collections::HashMap<(u64, AccountId), ConsensusVote>,
    ) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let path = self.chain_dir().join(OBSERVED_VOTES_FILE);
        let rows: Vec<(u64, AccountId, ConsensusVote)> = votes
            .iter()
            .map(|((r, v), vote)| (*r, *v, vote.clone()))
            .collect();
        let bytes = bincode::serialize(&rows)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    pub fn load_observed_votes(&self) -> Result<Option<ObservedVotesMap>, PersistenceError> {
        let path = self.chain_dir().join(OBSERVED_VOTES_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let rows: Vec<(u64, AccountId, ConsensusVote)> =
            decode_bincode_limited(&bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let mut out = std::collections::HashMap::with_capacity(rows.len());
        for (round, validator, vote) in rows {
            out.insert((round, validator), vote);
        }
        Ok(Some(out))
    }

    /// Save execution receipts for a block height (`chain/blocks/receipts_{height}.bin`).
    pub fn save_receipts(
        &self,
        height: u64,
        receipts: &[ExecutionReceipt],
    ) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let path = self.blocks_dir().join(format!("receipts_{}.bin", height));
        let bytes = bincode::serialize(receipts)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    /// Load receipts for a height if present (older nodes may have no file).
    pub fn load_receipts_for_height(
        &self,
        height: u64,
    ) -> Result<Option<Vec<ExecutionReceipt>>, PersistenceError> {
        let path = self.blocks_dir().join(format!("receipts_{}.bin", height));
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let receipts: Vec<ExecutionReceipt> =
            decode_bincode_limited(&bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;
        Ok(Some(receipts))
    }

    /// Save chain metadata (height, latest_hash).
    pub fn save_chain_meta(&self, height: u64, latest_hash: Hash) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let meta = ChainMeta {
            height,
            latest_hash,
        };
        let path = self.chain_dir().join(CHAIN_META_FILE);
        let bytes = bincode::serialize(&meta)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    /// Save full state to disk.
    pub fn save_state(&self, state: &StateStore) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let (accounts, contract_code, contract_storage) = state.export_for_persistence();
        let persisted = PersistedState {
            accounts,
            contract_code,
            contract_storage,
        };
        let path = self.state_dir().join(STATE_FILE);
        let bytes = bincode::serialize(&persisted)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &bytes)?;
        let pending = state.export_qa_pending();
        let pending_path = self.state_dir().join(QA_PENDING_FILE);
        let pending_v2_path = self.state_dir().join(QA_PENDING_V2_FILE);
        if pending.iter().any(|(_, r)| r.entered_timestamp.is_some()) {
            let pending_bytes = bincode::serialize(&pending)
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&pending_v2_path, &pending_bytes)?;
            if pending_path.exists() {
                std::fs::remove_file(&pending_path)?;
            }
        } else {
            let legacy: Vec<(Hash, LegacyQaPendingRecord)> = pending
                .into_iter()
                .map(|(k, r)| (k, LegacyQaPendingRecord::from(&r)))
                .collect();
            let pending_bytes = bincode::serialize(&legacy)
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&pending_path, &pending_bytes)?;
            if pending_v2_path.exists() {
                std::fs::remove_file(&pending_v2_path)?;
            }
        }
        let ov_path = self.state_dir().join(OPEN_VALIDATORS_FILE);
        if state.open_validators().is_empty() {
            if ov_path.exists() {
                std::fs::remove_file(&ov_path)?;
            }
        } else {
            let ov_bytes = bincode::serialize(state.open_validators())
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&ov_path, &ov_bytes)?;
        }
        let names_path = self.state_dir().join(NAMES_FILE);
        if state.names().is_empty() {
            if names_path.exists() {
                std::fs::remove_file(&names_path)?;
            }
        } else {
            let bytes = bincode::serialize(state.names())
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&names_path, &bytes)?;
        }
        let sample_offers_path = self.state_dir().join(SAMPLE_OFFERS_FILE);
        if state.sample_offers().is_empty() {
            if sample_offers_path.exists() {
                std::fs::remove_file(&sample_offers_path)?;
            }
        } else {
            let bytes = bincode::serialize(state.sample_offers())
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&sample_offers_path, &bytes)?;
        }
        let sample_serve_path = self.state_dir().join(SAMPLE_SERVE_FILE);
        if state.sample_serve().is_empty() {
            if sample_serve_path.exists() {
                std::fs::remove_file(&sample_serve_path)?;
            }
        } else {
            let bytes = bincode::serialize(state.sample_serve())
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&sample_serve_path, &bytes)?;
        }
        let slash_appeals_path = self.state_dir().join(SLASH_APPEALS_FILE);
        if state.slash_appeals().is_empty() {
            if slash_appeals_path.exists() {
                std::fs::remove_file(&slash_appeals_path)?;
            }
        } else {
            let bytes = encode_slash_appeals_v5(state.slash_appeals())?;
            write_atomic(&slash_appeals_path, &bytes)?;
        }
        let governance_path = self.state_dir().join(GOVERNANCE_REGISTRY_FILE);
        if state.governance().is_empty() {
            if governance_path.exists() {
                std::fs::remove_file(&governance_path)?;
            }
        } else {
            let bytes = encode_governance_registry_v1(state.governance())?;
            write_atomic(&governance_path, &bytes)?;
        }
        let qa_policy_path = self.state_dir().join(QA_POLICY_FILE);
        if state.qa_policy().is_empty() {
            if qa_policy_path.exists() {
                std::fs::remove_file(&qa_policy_path)?;
            }
        } else {
            let bytes = encode_qa_policy_v1(state.qa_policy())?;
            write_atomic(&qa_policy_path, &bytes)?;
        }
        let js_path = self.state_dir().join(OPEN_VALIDATOR_JAIL_STATS_FILE);
        if state.open_validators().last_jail.is_empty() {
            if js_path.exists() {
                std::fs::remove_file(&js_path)?;
            }
        } else {
            let bytes = bincode::serialize(&state.open_validators().last_jail)
                .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
            write_atomic(&js_path, &bytes)?;
        }
        Ok(())
    }

    /// Load the chain from disk and build ChainState.
    ///
    /// Only the newest in-memory window of blocks is read (older heights are never kept resident and
    /// are served from disk on demand), and the files are read on several threads: a data dir is one
    /// small file per block, and reading hundreds of thousands of them one at a time took about
    /// twenty minutes on Windows.
    pub fn load_chain(&self) -> Result<Option<ChainState>, PersistenceError> {
        self.load_chain_with_window(crate::chain::DEFAULT_IN_MEMORY_BLOCK_WINDOW)
    }

    /// [`Self::load_chain`] with an explicit in-memory window (0 = keep every block resident).
    pub fn load_chain_with_window(
        &self,
        window: u64,
    ) -> Result<Option<ChainState>, PersistenceError> {
        let meta_path = self.chain_dir().join(CHAIN_META_FILE);
        if !meta_path.exists() {
            return Ok(None);
        }
        let meta_bytes = read_file_limited(&meta_path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let meta: ChainMeta = decode_bincode_limited(&meta_bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;

        let blocks_dir = self.blocks_dir();
        if !blocks_dir.exists() {
            return Ok(None);
        }

        let genesis_path = blocks_dir.join("0.bin");
        if !genesis_path.exists() {
            return Ok(None);
        }

        let genesis_bytes = read_file_limited(&genesis_path, MAX_PERSIST_BLOCK_FILE_BYTES)?;
        let genesis: Block = Block::from_bincode(&genesis_bytes)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;

        // First height that stays resident once the tip is `meta.height` (see `ChainState` pruning).
        let first_keep = if window == 0 {
            1
        } else {
            meta.height.saturating_sub(window.saturating_sub(1)).max(1)
        };
        let chain = if first_keep > 1 {
            let anchor = self.load_block_required(first_keep - 1)?;
            ChainState::resume_from_with_window(genesis, anchor, window)
        } else {
            ChainState::from_genesis_with_window(genesis, window)
        };

        let total = meta.height.saturating_sub(first_keep).saturating_add(1);
        let mut progress = LoadProgress::new("blocks", total);
        load_heights_parallel(
            first_keep,
            meta.height,
            |h| self.load_block_required(h),
            |_, block| {
                chain
                    .append(block)
                    .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
                progress.tick();
                Ok(())
            },
        )?;

        if chain.height() != meta.height || chain.latest_hash() != meta.latest_hash {
            return Err(PersistenceError::Serialization(format!(
                "Chain tip differs from saved metadata at height {}",
                meta.height
            )));
        }
        Ok(Some(chain))
    }

    fn load_block_required(&self, height: u64) -> Result<Block, PersistenceError> {
        let block_path = self.blocks_dir().join(format!("{}.bin", height));
        if !block_path.exists() {
            return Err(PersistenceError::Serialization(format!(
                "Missing block {height}"
            )));
        }
        let block_bytes = read_file_limited(&block_path, MAX_PERSIST_BLOCK_FILE_BYTES)?;
        if block_bytes.is_empty() {
            return Err(PersistenceError::Serialization(format!(
                "Empty block at height {height}"
            )));
        }
        Block::from_bincode(&block_bytes)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    /// Load the receipts of every height in `first..=last` (heights without a receipts file are
    /// skipped), reading the files on several threads and handing them to `sink` in height order.
    pub fn load_receipts_range(
        &self,
        first: u64,
        last: u64,
        mut sink: impl FnMut(Vec<ExecutionReceipt>),
    ) -> Result<(), PersistenceError> {
        if first > last {
            return Ok(());
        }
        let mut progress = LoadProgress::new("receipts", last - first + 1);
        load_heights_parallel(
            first,
            last,
            |h| self.load_receipts_for_height(h),
            |_, list| {
                if let Some(list) = list {
                    sink(list);
                }
                progress.tick();
                Ok(())
            },
        )
    }

    /// Load state from disk.
    pub fn load_state(&self) -> Result<Option<StateStore>, PersistenceError> {
        let path = self.state_dir().join(STATE_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let max_state = max_state_file_bytes();
        let bytes = read_file_limited(&path, max_state)?;
        let persisted: PersistedState = decode_bincode_limited(&bytes, max_state)?;

        let mut state = StateStore::load_from_persistence(
            persisted.accounts,
            persisted.contract_code,
            persisted.contract_storage,
        );
        let ov_path = self.state_dir().join(OPEN_VALIDATORS_FILE);
        if ov_path.exists() {
            let ov_bytes = read_file_limited(&ov_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let mut reg: boing_state::OpenValidatorRegistry =
                decode_bincode_limited(&ov_bytes, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let js_path = self.state_dir().join(OPEN_VALIDATOR_JAIL_STATS_FILE);
            if js_path.exists() {
                // Optional, node-local: a missing/corrupt file only loses the display snapshot.
                if let Ok(b) = read_file_limited(&js_path, MAX_PERSIST_SMALL_FILE_BYTES) {
                    reg.last_jail = decode_bincode_limited(&b, MAX_PERSIST_SMALL_FILE_BYTES)
                        .unwrap_or_default();
                }
            }
            state.load_open_validators(reg);
        }
        let names_path = self.state_dir().join(NAMES_FILE);
        if names_path.exists() {
            let bytes = read_file_limited(&names_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let reg: boing_state::NameRegistry =
                decode_bincode_limited(&bytes, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            state.load_names(reg);
        }
        let sample_offers_path = self.state_dir().join(SAMPLE_OFFERS_FILE);
        if sample_offers_path.exists() {
            let bytes = read_file_limited(&sample_offers_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let reg: boing_state::SampleOfferRegistry =
                decode_bincode_limited(&bytes, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            state.load_sample_offers(reg);
        }
        let sample_serve_path = self.state_dir().join(SAMPLE_SERVE_FILE);
        if sample_serve_path.exists() {
            let bytes = read_file_limited(&sample_serve_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let reg: boing_state::SampleServeChallengeRegistry =
                decode_bincode_limited(&bytes, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            state.load_sample_serve(reg);
        }
        let slash_appeals_path = self.state_dir().join(SLASH_APPEALS_FILE);
        if slash_appeals_path.exists() {
            let bytes = read_file_limited(&slash_appeals_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let reg = decode_slash_appeals(&bytes)?;
            state.load_slash_appeals(reg);
        }
        let governance_path = self.state_dir().join(GOVERNANCE_REGISTRY_FILE);
        if governance_path.exists() {
            let bytes = read_file_limited(&governance_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            let reg = decode_governance_registry(&bytes)?;
            state.load_governance(reg);
        }
        let qa_policy_path = self.state_dir().join(QA_POLICY_FILE);
        if qa_policy_path.exists() {
            let bytes = read_file_limited(&qa_policy_path, MAX_PERSIST_REGISTRY_FILE_BYTES)?;
            state.load_qa_policy(decode_qa_policy(&bytes)?);
        }
        Ok(Some(state))
    }

    fn stake_validator_set_path(&self) -> PathBuf {
        self.chain_dir().join("stake_validator_set.json")
    }

    /// Persist the stake-derived validator set chosen at epoch boundary `height`.
    pub fn save_stake_validator_set(
        &self,
        height: u64,
        set: &[AccountId],
    ) -> Result<(), PersistenceError> {
        self.ensure_dirs()?;
        let v = serde_json::json!({
            "height": height,
            "validators": set.iter().map(|a| hex::encode(a.0)).collect::<Vec<_>>(),
        });
        let bytes = serde_json::to_vec_pretty(&v)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&self.stake_validator_set_path(), &bytes)?;
        Ok(())
    }

    /// Load `(boundary_height, validators)` saved by [`Self::save_stake_validator_set`].
    pub fn load_stake_validator_set(
        &self,
    ) -> Result<Option<(u64, Vec<AccountId>)>, PersistenceError> {
        let path = self.stake_validator_set_path();
        if !path.exists() {
            return Ok(None);
        }
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        let bad = || PersistenceError::Serialization("bad stake_validator_set.json".into());
        let height = v
            .get("height")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(bad)?;
        let mut out = Vec::new();
        for s in v
            .get("validators")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(bad)?
        {
            let b = hex::decode(s.as_str().ok_or_else(bad)?).map_err(|_| bad())?;
            let arr: [u8; 32] = b.try_into().map_err(|_| bad())?;
            out.push(AccountId(arr));
        }
        Ok(Some((height, out)))
    }

    /// Check if persisted data exists (we can resume).
    pub fn has_persisted_data(&self) -> bool {
        self.chain_dir().join(CHAIN_META_FILE).exists()
    }

    fn qa_registry_path(&self) -> std::path::PathBuf {
        self.base.join(QA_REGISTRY_FILE)
    }

    fn qa_pool_config_path(&self) -> std::path::PathBuf {
        self.base.join(QA_POOL_CONFIG_FILE)
    }

    /// Save QA rule registry (JSON, governance shape). Same format as `qa_registry` proposal value.
    pub fn save_qa_registry(&self, registry: &RuleRegistry) -> Result<(), PersistenceError> {
        let path = self.qa_registry_path();
        let json = serde_json::to_vec_pretty(registry)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &json)?;
        Ok(())
    }

    pub fn load_qa_registry(&self) -> Result<Option<RuleRegistry>, PersistenceError> {
        let path = self.qa_registry_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    /// Save QA pool governance config (JSON). Same format as `qa_pool_config` proposal value.
    pub fn save_qa_pool_config(
        &self,
        config: &QaPoolGovernanceConfig,
    ) -> Result<(), PersistenceError> {
        let path = self.qa_pool_config_path();
        let json = serde_json::to_vec_pretty(config)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &json)?;
        Ok(())
    }

    pub fn load_qa_pool_config(&self) -> Result<Option<QaPoolGovernanceConfig>, PersistenceError> {
        let path = self.qa_pool_config_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    fn network_fee_config_path(&self) -> std::path::PathBuf {
        self.base.join(NETWORK_FEE_CONFIG_FILE)
    }

    pub fn save_network_fee_config(
        &self,
        policy: &NetworkFeePolicy,
    ) -> Result<(), PersistenceError> {
        let json = serde_json::to_vec_pretty(policy)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&self.network_fee_config_path(), &json)?;
        Ok(())
    }

    pub fn load_network_fee_config(&self) -> Result<Option<NetworkFeePolicy>, PersistenceError> {
        let path = self.network_fee_config_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    pub fn load_qa_pending(
        &self,
    ) -> Result<Option<Vec<(Hash, QaPendingRecord)>>, PersistenceError> {
        let v2 = self.state_dir().join(QA_PENDING_V2_FILE);
        if v2.exists() {
            let bytes = read_file_limited(&v2, MAX_PERSIST_SMALL_FILE_BYTES)?;
            let items: Vec<(Hash, QaPendingRecord)> =
                decode_bincode_limited(&bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;
            return Ok(Some(items));
        }
        let path = self.state_dir().join(QA_PENDING_FILE);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = read_file_limited(&path, MAX_PERSIST_SMALL_FILE_BYTES)?;
        let items: Vec<(Hash, LegacyQaPendingRecord)> =
            decode_bincode_limited(&bytes, MAX_PERSIST_SMALL_FILE_BYTES)?;
        Ok(Some(
            items.into_iter().map(|(k, r)| (k, r.into())).collect(),
        ))
    }

    fn slash_registry_path(&self) -> std::path::PathBuf {
        self.base.join(SLASH_REGISTRY_FILE)
    }

    /// Save slash / appeal registry (JSON).
    pub fn save_slash_registry(&self, registry: &SlashRegistry) -> Result<(), PersistenceError> {
        let path = self.slash_registry_path();
        let json = serde_json::to_vec_pretty(registry)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &json)?;
        Ok(())
    }

    pub fn load_slash_registry(&self) -> Result<Option<SlashRegistry>, PersistenceError> {
        let path = self.slash_registry_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    fn governance_path(&self) -> std::path::PathBuf {
        self.base.join(GOVERNANCE_FILE)
    }

    /// Save phased governance engine (JSON).
    pub fn save_governance(&self, governance: &Governance) -> Result<(), PersistenceError> {
        let path = self.governance_path();
        let json = serde_json::to_vec_pretty(governance)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?;
        write_atomic(&path, &json)?;
        Ok(())
    }

    pub fn load_governance(&self) -> Result<Option<Governance>, PersistenceError> {
        let path = self.governance_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| PersistenceError::Serialization(e.to_string()))
    }

    fn bls_dual_key_registry_path(&self) -> std::path::PathBuf {
        self.base.join(BLS_DUAL_KEY_REGISTRY_FILE)
    }

    /// Save Phase 27 host-local BLS dual-key registry (magic + version + bincode).
    pub fn save_bls_dual_key_registry(
        &self,
        registry: &BlsDualKeyRegistry,
    ) -> Result<(), PersistenceError> {
        let path = self.bls_dual_key_registry_path();
        let bytes =
            encode_bls_dual_key_registry(registry).map_err(PersistenceError::Serialization)?;
        write_atomic(&path, &bytes)?;
        Ok(())
    }

    pub fn load_bls_dual_key_registry(
        &self,
    ) -> Result<Option<BlsDualKeyRegistry>, PersistenceError> {
        let path = self.bls_dual_key_registry_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path)?;
        decode_bls_dual_key_registry(&bytes)
            .map(Some)
            .map_err(PersistenceError::Serialization)
    }
}

#[cfg(test)]
mod slash_appeals_envelope_tests {
    use super::*;
    use boing_primitives::{AccountId, PHASE14_MAX_APPEAL_EVIDENCE_BYTES};
    use boing_state::{ConsensusAppealStatus, ConsensusSlashReason, SlashAppealRegistry};
    use serde::Serialize;
    use std::collections::BTreeMap;

    fn acct(b: u8) -> AccountId {
        AccountId([b; 32])
    }

    #[test]
    fn v5_roundtrip() {
        let mut reg = SlashAppealRegistry::new();
        reg.record_slash_with_id(
            1,
            acct(1),
            100,
            ConsensusSlashReason::BlobFailedServe,
            1,
            100,
        )
        .unwrap();
        let aid = reg
            .submit_appeal(
                1,
                b"ev".to_vec(),
                1,
                PHASE14_MAX_APPEAL_EVIDENCE_BYTES,
                300,
                [0xABu8; 32],
            )
            .unwrap();
        let sig = boing_primitives::SlashAppealBallotSignature([0x42u8; 64]);
        reg.cast_resolve_vote(aid, acct(2), true, 50, 100, Some(sig))
            .unwrap();
        let bytes = encode_slash_appeals_v5(&reg).unwrap();
        assert_eq!(&bytes[..4], b"BSAR");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 5);
        let back = decode_slash_appeals(&bytes).unwrap();
        assert_eq!(back.get_appeal(aid).unwrap().votes.len(), 1);
        let v = back.get_appeal(aid).unwrap().votes.get(&acct(2)).unwrap();
        assert_eq!(v.weight, 50);
        assert_eq!(v.ballot_signature, Some(sig));
        assert_eq!(back.get_appeal(aid).unwrap().electorate_w_snapshot, 300);
        assert_eq!(
            back.get_appeal(aid).unwrap().pin_set_commitment,
            [0xABu8; 32]
        );
        assert_eq!(
            back.get_appeal(aid).unwrap().resolve_deadline,
            boing_primitives::phase21_resolve_deadline(1)
        );
    }

    #[test]
    fn load_v4_migrates_resolve_deadline_from_slash() {
        #[derive(Serialize)]
        struct V4Vote {
            approved: bool,
            weight: u128,
            ballot_signature: Option<boing_primitives::SlashAppealBallotSignature>,
        }
        #[derive(Serialize)]
        struct V4Appeal {
            id: u64,
            slash_id: u64,
            evidence: Vec<u8>,
            status: ConsensusAppealStatus,
            votes: BTreeMap<AccountId, V4Vote>,
            electorate_w_snapshot: u128,
            pin_set_commitment: [u8; 32],
        }
        #[derive(Serialize)]
        struct V4Reg {
            slashes: BTreeMap<u64, boing_state::ConsensusSlashRecord>,
            appeals: BTreeMap<u64, V4Appeal>,
            next_appeal_id: u64,
        }
        let mut slashes = BTreeMap::new();
        slashes.insert(
            1,
            boing_state::ConsensusSlashRecord {
                id: 1,
                account: acct(1),
                amount: 100,
                reason: ConsensusSlashReason::BlobFailedServe,
                block_height: 1,
                appeal_deadline: 555,
                reversed: false,
            },
        );
        let mut votes = BTreeMap::new();
        votes.insert(
            acct(2),
            V4Vote {
                approved: true,
                weight: 50,
                ballot_signature: None,
            },
        );
        let mut appeals = BTreeMap::new();
        appeals.insert(
            1,
            V4Appeal {
                id: 1,
                slash_id: 1,
                evidence: b"ev".to_vec(),
                status: ConsensusAppealStatus::Pending,
                votes,
                electorate_w_snapshot: 300,
                pin_set_commitment: [0xCDu8; 32],
            },
        );
        let payload = bincode::serialize(&V4Reg {
            slashes,
            appeals,
            next_appeal_id: 2,
        })
        .unwrap();
        let bytes = encode_slash_appeals_v4_fixture(&payload);
        let reg = decode_slash_appeals(&bytes).unwrap();
        let a = reg.get_appeal(1).unwrap();
        assert_eq!(a.resolve_deadline, 555);
        assert_eq!(a.electorate_w_snapshot, 300);
        assert_eq!(a.pin_set_commitment, [0xCDu8; 32]);
        // Next save is V5.
        let saved = encode_slash_appeals_v5(&reg).unwrap();
        assert_eq!(u32::from_le_bytes(saved[4..8].try_into().unwrap()), 5);
    }

    #[test]
    fn load_v3_migrates_legacy_snapshot_sentinel() {
        #[derive(Serialize)]
        struct V3Vote {
            approved: bool,
            weight: u128,
            ballot_signature: Option<boing_primitives::SlashAppealBallotSignature>,
        }
        #[derive(Serialize)]
        struct V3Appeal {
            id: u64,
            slash_id: u64,
            evidence: Vec<u8>,
            status: ConsensusAppealStatus,
            votes: BTreeMap<AccountId, V3Vote>,
        }
        #[derive(Serialize)]
        struct V3Reg {
            slashes: BTreeMap<u64, boing_state::ConsensusSlashRecord>,
            appeals: BTreeMap<u64, V3Appeal>,
            next_appeal_id: u64,
        }
        let mut slashes = BTreeMap::new();
        slashes.insert(
            1,
            boing_state::ConsensusSlashRecord {
                id: 1,
                account: acct(1),
                amount: 100,
                reason: ConsensusSlashReason::BlobFailedServe,
                block_height: 1,
                appeal_deadline: 100,
                reversed: false,
            },
        );
        let mut votes = BTreeMap::new();
        votes.insert(
            acct(2),
            V3Vote {
                approved: true,
                weight: 50,
                ballot_signature: None,
            },
        );
        let mut appeals = BTreeMap::new();
        appeals.insert(
            1,
            V3Appeal {
                id: 1,
                slash_id: 1,
                evidence: b"ev".to_vec(),
                status: ConsensusAppealStatus::Pending,
                votes,
            },
        );
        let payload = bincode::serialize(&V3Reg {
            slashes,
            appeals,
            next_appeal_id: 2,
        })
        .unwrap();
        let bytes = encode_slash_appeals_v3_fixture(&payload);
        let reg = decode_slash_appeals(&bytes).unwrap();
        let a = reg.get_appeal(1).unwrap();
        assert_eq!(
            a.electorate_w_snapshot,
            boing_primitives::PHASE20_LEGACY_ELECTORATE_W_SENTINEL
        );
        assert_eq!(
            a.pin_set_commitment,
            boing_primitives::PHASE20_LEGACY_PIN_SET_COMMITMENT
        );
        assert_eq!(a.votes.get(&acct(2)).unwrap().weight, 50);
        assert_eq!(a.resolve_deadline, 100);
        // Next save is V5.
        let saved = encode_slash_appeals_v5(&reg).unwrap();
        assert_eq!(u32::from_le_bytes(saved[4..8].try_into().unwrap()), 5);
    }

    #[test]
    fn load_v2_migrates_ballot_none() {
        #[derive(Serialize)]
        struct V2Vote {
            approved: bool,
            weight: u128,
        }
        #[derive(Serialize)]
        struct V2Appeal {
            id: u64,
            slash_id: u64,
            evidence: Vec<u8>,
            status: ConsensusAppealStatus,
            votes: BTreeMap<AccountId, V2Vote>,
        }
        #[derive(Serialize)]
        struct V2Reg {
            slashes: BTreeMap<u64, boing_state::ConsensusSlashRecord>,
            appeals: BTreeMap<u64, V2Appeal>,
            next_appeal_id: u64,
        }
        let mut slashes = BTreeMap::new();
        slashes.insert(
            1,
            boing_state::ConsensusSlashRecord {
                id: 1,
                account: acct(1),
                amount: 100,
                reason: ConsensusSlashReason::BlobFailedServe,
                block_height: 1,
                appeal_deadline: 100,
                reversed: false,
            },
        );
        let mut votes = BTreeMap::new();
        votes.insert(
            acct(2),
            V2Vote {
                approved: true,
                weight: 50,
            },
        );
        let mut appeals = BTreeMap::new();
        appeals.insert(
            1,
            V2Appeal {
                id: 1,
                slash_id: 1,
                evidence: b"ev".to_vec(),
                status: ConsensusAppealStatus::Pending,
                votes,
            },
        );
        let payload = bincode::serialize(&V2Reg {
            slashes,
            appeals,
            next_appeal_id: 2,
        })
        .unwrap();
        let bytes = encode_slash_appeals_v2_fixture(&payload);
        let reg = decode_slash_appeals(&bytes).unwrap();
        let v = reg.get_appeal(1).unwrap().votes.get(&acct(2)).unwrap();
        assert!(v.approved);
        assert_eq!(v.weight, 50);
        assert!(v.ballot_signature.is_none());
    }

    #[test]
    fn load_legacy_phase16_bool_votes() {
        #[derive(Serialize)]
        struct P16Appeal {
            id: u64,
            slash_id: u64,
            evidence: Vec<u8>,
            status: ConsensusAppealStatus,
            votes: BTreeMap<AccountId, bool>,
        }
        #[derive(Serialize)]
        struct P16Reg {
            slashes: BTreeMap<u64, boing_state::ConsensusSlashRecord>,
            appeals: BTreeMap<u64, P16Appeal>,
            next_appeal_id: u64,
        }
        let mut slashes = BTreeMap::new();
        slashes.insert(
            1,
            boing_state::ConsensusSlashRecord {
                id: 1,
                account: acct(1),
                amount: 10,
                reason: ConsensusSlashReason::BlobFailedServe,
                block_height: 1,
                appeal_deadline: 100,
                reversed: false,
            },
        );
        let mut votes = BTreeMap::new();
        votes.insert(acct(9), true);
        let mut appeals = BTreeMap::new();
        appeals.insert(
            1,
            P16Appeal {
                id: 1,
                slash_id: 1,
                evidence: vec![],
                status: ConsensusAppealStatus::Pending,
                votes,
            },
        );
        let legacy = bincode::serialize(&P16Reg {
            slashes,
            appeals,
            next_appeal_id: 2,
        })
        .unwrap();
        let reg = decode_slash_appeals(&legacy).unwrap();
        let v = reg.get_appeal(1).unwrap().votes.get(&acct(9)).unwrap();
        assert!(v.approved);
        assert_eq!(v.weight, 0);
    }

    #[test]
    fn load_legacy_phase14_no_votes() {
        #[derive(Serialize)]
        struct P14Appeal {
            id: u64,
            slash_id: u64,
            evidence: Vec<u8>,
            status: ConsensusAppealStatus,
        }
        #[derive(Serialize)]
        struct P14Reg {
            slashes: BTreeMap<u64, boing_state::ConsensusSlashRecord>,
            appeals: BTreeMap<u64, P14Appeal>,
            next_appeal_id: u64,
        }
        let mut slashes = BTreeMap::new();
        slashes.insert(
            2,
            boing_state::ConsensusSlashRecord {
                id: 2,
                account: acct(2),
                amount: 5,
                reason: ConsensusSlashReason::Equivocation,
                block_height: 1,
                appeal_deadline: 50,
                reversed: false,
            },
        );
        let mut appeals = BTreeMap::new();
        appeals.insert(
            1,
            P14Appeal {
                id: 1,
                slash_id: 2,
                evidence: b"x".to_vec(),
                status: ConsensusAppealStatus::Pending,
            },
        );
        let legacy = bincode::serialize(&P14Reg {
            slashes,
            appeals,
            next_appeal_id: 2,
        })
        .unwrap();
        let reg = decode_slash_appeals(&legacy).unwrap();
        assert!(reg.get_appeal(1).unwrap().votes.is_empty());
    }

    #[test]
    fn corrupt_file_errors_no_wipe() {
        let err = decode_slash_appeals(b"not-a-registry").unwrap_err();
        assert!(matches!(err, PersistenceError::Serialization(_)));
    }
}

#[cfg(test)]
mod bounded_decode_tests {
    use super::*;

    #[test]
    fn limited_decode_matches_plain_bincode_and_rejects_oversize() {
        let v: Vec<(u64, String)> = vec![(1, "a".into()), (2, "bb".into())];
        let bytes = bincode::serialize(&v).unwrap();
        let plain: Vec<(u64, String)> = bincode::deserialize(&bytes).unwrap();
        let lim: Vec<(u64, String)> = decode_bincode_limited(&bytes, 1024).unwrap();
        assert_eq!(plain, lim);
        // trailing bytes still tolerated like plain bincode
        let mut with_tail = bytes.clone();
        with_tail.extend_from_slice(&[0, 1, 2]);
        assert!(decode_bincode_limited::<Vec<(u64, String)>>(&with_tail, 1024).is_ok());
        // over the cap
        assert!(decode_bincode_limited::<Vec<(u64, String)>>(&bytes, 4).is_err());
    }

    #[test]
    fn lying_length_prefix_is_rejected_without_huge_allocation() {
        // Vec<u8> claiming 4 GiB of payload but only a few bytes present.
        let mut bytes = (4u64 * 1024 * 1024 * 1024).to_le_bytes().to_vec();
        bytes.extend_from_slice(&[1, 2, 3]);
        assert!(decode_bincode_limited::<Vec<u8>>(&bytes, 1024 * 1024).is_err());
    }

    #[test]
    fn read_file_limited_checks_size_first() {
        let p =
            std::env::temp_dir().join(format!("boing-persist-limit-{}.bin", std::process::id()));
        std::fs::write(&p, vec![7u8; 2048]).unwrap();
        assert_eq!(read_file_limited(&p, 4096).unwrap().len(), 2048);
        let err = read_file_limited(&p, 1024).unwrap_err();
        assert!(err.to_string().contains("persistence limit"), "{err}");
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod qa_pending_file_tests {
    use super::*;
    use boing_primitives::{AccessList, AccountId, Transaction, TransactionPayload};

    fn rec(n: u8) -> QaPendingRecord {
        QaPendingRecord::new(
            Transaction {
                nonce: n as u64,
                sender: AccountId([n; 32]),
                payload: TransactionPayload::Transfer {
                    to: AccountId([2; 32]),
                    amount: 1,
                },
                access_list: AccessList::default(),
            },
            n as u64,
        )
    }

    fn tmp() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "boing-qa-pending-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    /// Without timestamps the pre-v2 file is written (an older binary still reads it); with one,
    /// the v2 file replaces it. Both round-trip to the same state root.
    #[test]
    fn legacy_file_until_a_record_has_a_timestamp() {
        let dir = tmp();
        let p = Persistence::new(&dir);
        let mut st = StateStore::new();
        st.insert_qa_pending(Hash([1; 32]), rec(1));
        p.save_state(&st).unwrap();
        let state_dir = p.state_dir();
        assert!(state_dir.join(QA_PENDING_FILE).exists());
        assert!(!state_dir.join(QA_PENDING_V2_FILE).exists());
        let bytes = std::fs::read(state_dir.join(QA_PENDING_FILE)).unwrap();
        let old: Vec<(Hash, LegacyQaPendingRecord)> = bincode::deserialize(&bytes).unwrap();
        assert_eq!(old.len(), 1);

        st.insert_qa_pending(Hash([2; 32]), rec(2).with_entered_timestamp(99));
        p.save_state(&st).unwrap();
        assert!(!state_dir.join(QA_PENDING_FILE).exists());
        assert!(state_dir.join(QA_PENDING_V2_FILE).exists());
        let mut back = StateStore::new();
        back.load_qa_pending(p.load_qa_pending().unwrap().unwrap());
        assert_eq!(
            back.qa_pending(&Hash([2; 32])).unwrap().entered_timestamp,
            Some(99)
        );
        assert_eq!(back.state_root_full_rebuild(), st.state_root_full_rebuild());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod durable_tests {
    use super::*;

    #[test]
    fn durable_replace_and_failed_write_preserve_last_commit() {
        let dir = std::env::temp_dir().join(format!("boing-atomic-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("meta.bin");
        write_atomic(&file, b"old").unwrap();
        write_atomic(&file, b"new").unwrap();
        let tmp = dir.join("meta.bin.tmp");
        assert!(!tmp.exists());
        std::fs::create_dir(&tmp).unwrap();
        assert!(write_atomic(&file, b"broken").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        std::fs::remove_dir(tmp).unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn empty_block_reports_height() {
        let dir = std::env::temp_dir().join(format!("boing-empty-{}", std::process::id()));
        let store = Persistence::new(&dir);
        store.ensure_dirs().unwrap();
        let file = store.blocks_dir().join("123.bin");
        std::fs::write(&file, []).unwrap();
        assert!(store
            .load_block_required(123)
            .err()
            .unwrap()
            .to_string()
            .contains("123"));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
