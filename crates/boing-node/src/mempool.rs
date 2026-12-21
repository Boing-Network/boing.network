//! Transaction mempool — pending transactions awaiting inclusion in a block.
//! Runs protocol QA on ContractDeploy before accepting; rejects with structured reason when QA fails.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use boing_primitives::{AccountId, Hash, SignedTransaction};
use boing_qa::{check_contract_deploy_full_with_metadata, QaReject, QaResult, RuleRegistry};

/// Default max pending transactions per sender (matches SECURITY-STANDARDS / RateLimitConfig).
pub const DEFAULT_MAX_PENDING_PER_SENDER: usize = 16;
/// Admission refuses a tx whose nonce is more than this far above its sender's committed nonce:
/// it could only sit in the pool (it is never ready before the gap is filled) and use up space.
/// Keep `--pending-txs-per-sender` at or below this, or a busy sender (e.g. the faucet) hits this
/// limit before the pending cap.
pub const MAX_NONCE_AHEAD: u64 = 64;

/// Legacy pending cap for **zero-tip** txs only when execution gas is fully waived (`bps == 0`).
/// Prefer a micro base fee ([`boing_tokenomics::MICRO_FEE_EXECUTION_GAS_BPS`]) so this path stays off.
pub const DEFAULT_MAX_FREE_PENDING_PER_SENDER: usize = 4;

/// Default cap on all pending transactions (security review #7). Override with `BOING_MEMPOOL_MAX_TXS`.
pub const DEFAULT_MAX_TOTAL_PENDING: usize = 10_000;

/// Default cap on the encoded bytes of all pending transactions (GHSA-95j2-c2vw-3m83): the count
/// cap alone let 10,000 multi-megabyte txs sit in memory. Override with `BOING_MEMPOOL_MAX_BYTES`.
pub const DEFAULT_MAX_TOTAL_PENDING_BYTES: u64 = 512 * 1024 * 1024;

/// Default cap on the encoded bytes one sender may hold pending: four full-size inline media blobs.
/// A sender with nothing pending may always queue one tx, however large (other limits still apply).
pub const DEFAULT_MAX_PENDING_BYTES_PER_SENDER: u64 =
    4 * boing_primitives::MAX_MEDIA_BLOB_BYTES as u64;

/// Admission cap on access-list entries (read + write) of one tx (GHSA-95j2-c2vw-3m83). Mempool
/// policy only, not a block validity rule: a block carrying a longer list stays valid.
pub const MAX_ACCESS_LIST_ENTRIES: usize = 1024;

fn max_total_bytes_from_env() -> u64 {
    std::env::var("BOING_MEMPOOL_MAX_BYTES")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_TOTAL_PENDING_BYTES)
}

/// Bytes a pending tx is charged for (same measure the block builder uses).
fn pending_tx_bytes(s: &SignedTransaction) -> u64 {
    builder_tx_bytes(s)
}

fn max_total_from_env() -> usize {
    std::env::var("BOING_MEMPOOL_MAX_TXS")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_TOTAL_PENDING)
}

/// In-memory mempool. Tracks pending transactions by sender nonce.
pub struct Mempool {
    inner: Mutex<MempoolInner>,
    max_pending_per_sender: usize,
    /// Cap on zero-tip pending txs per sender (optional-fee anti-spam). Ignored when
    /// [`Self::optional_fees_active`] is false.
    max_free_pending_per_sender: usize,
    /// Global cap on pending txs. When full, eviction prefers lowest-tip then highest-nonce of the
    /// busiest other sender; otherwise reject with [`MempoolError::MempoolFull`].
    max_total: usize,
    /// Global cap on the encoded bytes of pending txs (same eviction as `max_total`).
    max_total_bytes: u64,
    /// Cap on the encoded bytes one sender may hold pending (see [`DEFAULT_MAX_PENDING_BYTES_PER_SENDER`]).
    max_pending_bytes_per_sender: u64,
    /// QA rule registry (blocklist, content blocklist, etc.). Replace via [Mempool::with_qa_registry] or governance.
    qa_registry: RuleRegistry,
    /// Deploy QA accepts the native-value opcodes (set by the node from the next block height).
    native_value_opcodes: std::sync::atomic::AtomicBool,
    blake3_opcodes: std::sync::atomic::AtomicBool,
    /// Deploy QA uses the QA v2 matching rules (set by the node from the next block height).
    qa_v2_rules: std::sync::atomic::AtomicBool,
    /// Deploy QA outcomes at admission since this process started (`boing_qaStats`).
    qa_stats: Mutex<QaAdmissionStats>,
    /// When true (execution gas fully waived), zero-tip txs use the legacy free-pending cap.
    /// Tip-aware drain/eviction always runs regardless of this flag.
    optional_fees_active: std::sync::atomic::AtomicBool,
}

impl Default for Mempool {
    fn default() -> Self {
        Self::new()
    }
}

/// Default rule registry for QA (max bytecode size, etc.). Can be replaced with on-chain config later.
fn default_qa_registry() -> RuleRegistry {
    RuleRegistry::new()
}

/// Deploy QA outcomes counted at mempool admission (RPC deploys and gossiped deploys this node
/// checked), since process start. Not consensus data: each node keeps its own counts.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct QaAdmissionStats {
    pub allow: u64,
    pub unsure: u64,
    pub reject: u64,
    /// Rejects by `rule_id` (e.g. `BLOCKLIST_MATCH`, `INVALID_OPCODE`).
    pub reject_by_rule: BTreeMap<String, u64>,
}

#[derive(Default)]
struct MempoolInner {
    /// Pending txs by sender, then by nonce.
    by_sender: HashMap<AccountId, BTreeMap<u64, SignedTransaction>>,
    /// All tx IDs for dedup.
    by_id: HashMap<boing_primitives::Hash, ()>,
    /// Count of pending txs.
    len: usize,
    /// Encoded bytes of pending txs ([`pending_tx_bytes`]).
    bytes: u64,
}

impl Mempool {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(MempoolInner::default()),
            max_pending_per_sender: DEFAULT_MAX_PENDING_PER_SENDER,
            max_free_pending_per_sender: DEFAULT_MAX_FREE_PENDING_PER_SENDER,
            max_total: max_total_from_env(),
            max_total_bytes: max_total_bytes_from_env(),
            max_pending_bytes_per_sender: DEFAULT_MAX_PENDING_BYTES_PER_SENDER,
            qa_registry: default_qa_registry(),
            native_value_opcodes: std::sync::atomic::AtomicBool::new(false),
            blake3_opcodes: std::sync::atomic::AtomicBool::new(false),
            qa_v2_rules: std::sync::atomic::AtomicBool::new(false),
            optional_fees_active: std::sync::atomic::AtomicBool::new(false),
            qa_stats: Mutex::new(QaAdmissionStats::default()),
        }
    }

    /// Snapshot of deploy QA outcomes at admission since this process started.
    pub fn qa_stats(&self) -> QaAdmissionStats {
        self.qa_stats
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn record_qa(&self, result: &QaResult) {
        let mut s = self.qa_stats.lock().unwrap_or_else(|p| p.into_inner());
        match result {
            QaResult::Allow => s.allow += 1,
            QaResult::Unsure => s.unsure += 1,
            QaResult::Reject(r) => {
                s.reject += 1;
                *s.reject_by_rule.entry(r.rule_id.0.clone()).or_insert(0) += 1;
            }
        }
    }

    /// Accept (`true`) the native-value opcodes in deploy QA: the node sets this when the next block
    /// is at/after the native-value activation height, so earlier deploys are checked as before.
    pub fn set_native_value_opcodes(&self, allow: bool) {
        self.native_value_opcodes
            .store(allow, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_blake3_opcodes(&self, allow: bool) {
        self.blake3_opcodes
            .store(allow, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_qa_v2_rules(&self, on: bool) {
        self.qa_v2_rules
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Enable legacy free-tx pending caps (only when execution gas is fully waived).
    /// Tip ordering does not depend on this flag.
    pub fn set_optional_fees_active(&self, active: bool) {
        self.optional_fees_active
            .store(active, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn optional_fees_active(&self) -> bool {
        self.optional_fees_active
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Lock the pool, recovering from a poisoned mutex.
    ///
    /// A panic anywhere in a lock-holding code path must not permanently brick admission (every
    /// later `lock().unwrap()` would panic, taking the node's JSON-RPC/mempool paths down with it).
    /// Caveat: invariants are **not** re-derived on recovery. A panic mid-insert/eviction can leave the
    /// cached `len` counter or `by_id`/`by_sender` maps slightly out of step; that only affects
    /// local admission limits and block-template selection (never consensus, since every block is
    /// re-validated on execution). Recovery is logged and the poison flag cleared. Same pattern as
    /// [`crate::security`].
    fn lock_inner(&self) -> MutexGuard<'_, MempoolInner> {
        self.inner.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("mempool lock poisoned by an earlier panic; recovered, poison cleared");
            self.inner.clear_poison();
            poisoned.into_inner()
        })
    }

    pub fn with_max_pending_per_sender(mut self, max: usize) -> Self {
        self.max_pending_per_sender = max.max(1);
        self
    }

    pub fn with_max_free_pending_per_sender(mut self, max: usize) -> Self {
        self.max_free_pending_per_sender = max.max(1);
        self
    }

    /// Global cap on pending encoded bytes (minimum **1**).
    pub fn with_max_total_bytes(mut self, max: u64) -> Self {
        self.max_total_bytes = max.max(1);
        self
    }

    /// Per-sender cap on pending encoded bytes (minimum **1**).
    pub fn with_max_pending_bytes_per_sender(mut self, max: u64) -> Self {
        self.max_pending_bytes_per_sender = max.max(1);
        self
    }

    /// Encoded bytes of all pending transactions.
    pub fn pending_bytes(&self) -> u64 {
        self.lock_inner().bytes
    }

    /// Global pending-tx cap (minimum **1**).
    pub fn with_max_total(mut self, max: usize) -> Self {
        self.max_total = max.max(1);
        self
    }

    pub fn max_total(&self) -> usize {
        self.max_total
    }

    /// Runtime cap on distinct pending nonces per sender (minimum **1**).
    pub fn set_max_pending_per_sender(&mut self, max: usize) {
        self.max_pending_per_sender = max.max(1);
    }

    /// Use a custom QA rule registry (e.g. loaded from file or from governance). Content blocklist and other rules are applied from this registry.
    pub fn with_qa_registry(mut self, registry: RuleRegistry) -> Self {
        self.qa_registry = registry;
        self
    }

    /// Rule registry used for deploy admission; the VM should use the same instance for execution alignment.
    pub fn qa_registry(&self) -> &RuleRegistry {
        &self.qa_registry
    }

    /// Replace QA registry (governance execution). Prefer [`crate::node::BoingNode::set_qa_policy`] to keep VM/executor in sync.
    pub fn set_qa_registry(&mut self, registry: RuleRegistry) {
        self.qa_registry = registry;
    }

    /// Ed25519 signature check under the current process-wide tx-verify policy.
    /// Prefer [`Self::verify_signature_with`] on admission paths (issue #61 item 34).
    pub fn verify_signature(signed: &SignedTransaction) -> Result<(), MempoolError> {
        Self::verify_signature_with(signed, boing_primitives::tx_verify_policy())
    }

    /// Ed25519 signature check under an explicit policy (avoids TOCTOU vs process-wide atomics).
    pub fn verify_signature_with(
        signed: &SignedTransaction,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        signed.verify_with(policy).map_err(|e| match e {
            boing_primitives::SignatureError::LegacySignatureRejected => {
                MempoolError::LegacySignature
            }
            _ => MempoolError::InvalidSignature,
        })
    }

    /// Insert a signed transaction. Rejects duplicates, invalid nonces, per-sender cap, and ContractDeploy that fail QA.
    pub fn insert(&self, signed: SignedTransaction) -> Result<(), MempoolError> {
        self.insert_with_policy(signed, boing_primitives::tx_verify_policy())
    }

    /// Like [`Self::insert`], but verifies under `policy` instead of the process-wide value.
    pub fn insert_with_policy(
        &self,
        signed: SignedTransaction,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        self.insert_inner(signed, false, policy)
    }

    /// Insert after community QA pool approved (`Unsure` path). Skips deploy-time registry QA so the tx does not loop as Unsure.
    pub fn insert_after_pool_allow(&self, signed: SignedTransaction) -> Result<(), MempoolError> {
        self.insert_after_pool_allow_with_policy(signed, boing_primitives::tx_verify_policy())
    }

    /// Like [`Self::insert_after_pool_allow`] with an explicit signature policy.
    pub fn insert_after_pool_allow_with_policy(
        &self,
        signed: SignedTransaction,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        self.insert_inner(signed, true, policy)
    }

    fn insert_inner(
        &self,
        signed: SignedTransaction,
        skip_deploy_qa: bool,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        self.insert_with_qa_mode(
            signed,
            if skip_deploy_qa {
                DeployQaMode::Skip
            } else {
                DeployQaMode::Enforce
            },
            policy,
        )
    }

    /// Admit an Unsure deploy so the producer can register it on-chain (public membership).
    pub fn insert_unsure_for_inclusion(
        &self,
        signed: SignedTransaction,
    ) -> Result<(), MempoolError> {
        self.insert_unsure_for_inclusion_with_policy(signed, boing_primitives::tx_verify_policy())
    }

    /// Like [`Self::insert_unsure_for_inclusion`] with an explicit signature policy.
    pub fn insert_unsure_for_inclusion_with_policy(
        &self,
        signed: SignedTransaction,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        self.insert_with_qa_mode(signed, DeployQaMode::AdmitUnsure, policy)
    }

    fn insert_with_qa_mode(
        &self,
        signed: SignedTransaction,
        qa_mode: DeployQaMode,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        self.insert_checked(signed, qa_mode, false, policy)
    }

    /// `restoring`: txs that were already in the pool (re-inserted after a failed block) skip the global
    /// cap, so a full pool never drops them.
    fn insert_checked(
        &self,
        signed: SignedTransaction,
        qa_mode: DeployQaMode,
        restoring: bool,
        policy: boing_primitives::TxSigPolicy,
    ) -> Result<(), MempoolError> {
        Self::verify_signature_with(&signed, policy)?;
        signed
            .tx
            .payload
            .validate_batch()
            .map_err(MempoolError::InvalidBatch)?;
        let list_entries = signed.tx.access_list.read.len() + signed.tx.access_list.write.len();
        if list_entries > MAX_ACCESS_LIST_ENTRIES {
            return Err(MempoolError::AccessListTooLarge {
                got: list_entries,
                max: MAX_ACCESS_LIST_ENTRIES,
            });
        }
        if qa_mode != DeployQaMode::Skip {
            if let Some((bytecode, purpose, desc_hash, asset_name, asset_symbol)) =
                signed.tx.payload.as_contract_deploy()
            {
                let mut reg = self.qa_registry.clone();
                if self
                    .native_value_opcodes
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    reg = reg.with_native_value_opcodes(true);
                }
                if self
                    .blake3_opcodes
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    reg = reg.with_blake3_opcodes(true);
                }
                reg = reg
                    .with_qa_v2_rules(self.qa_v2_rules.load(std::sync::atomic::Ordering::Relaxed));
                let registry = &reg;
                let result = check_contract_deploy_full_with_metadata(
                    bytecode,
                    purpose,
                    desc_hash,
                    asset_name,
                    asset_symbol,
                    registry,
                );
                // Count each deploy once: the first (Enforce) check, not the Unsure re-admit
                // or a re-insert after a failed block.
                if qa_mode == DeployQaMode::Enforce && !restoring {
                    self.record_qa(&result);
                }
                match result {
                    QaResult::Reject(reject) => return Err(MempoolError::QaRejected(reject)),
                    QaResult::Unsure => {
                        if qa_mode != DeployQaMode::AdmitUnsure {
                            return Err(MempoolError::QaPendingPool(signed.tx.id()));
                        }
                    }
                    QaResult::Allow => {}
                }
            }
        }
        let tx_id = signed.tx.id();
        let tip = signed.priority_tip;
        let size = pending_tx_bytes(&signed);
        let mut inner = self.lock_inner();
        if inner.by_id.contains_key(&tx_id) {
            return Err(MempoolError::Duplicate);
        }
        let sender = signed.tx.sender;
        let nonce = signed.tx.nonce;
        // Replacements must strictly raise the tip so nodes converge on the same pending tx
        // (previously any signed replacement could undercut the fee).
        if let Some(existing) = inner.by_sender.get(&sender).and_then(|m| m.get(&nonce)) {
            if tip <= existing.priority_tip {
                return Err(MempoolError::UnderpricedReplacement {
                    have: existing.priority_tip,
                    got: tip,
                });
            }
        }
        let replaced_bytes = inner
            .by_sender
            .get(&sender)
            .and_then(|m| m.get(&nonce))
            .map(pending_tx_bytes);
        let is_replacement = replaced_bytes.is_some();
        // Byte budgets (GHSA-95j2-c2vw-3m83). A sender with nothing else pending may always queue
        // one tx, so a single legitimately large tx (inline media blob) is never locked out.
        if !restoring {
            let (others, other_bytes) = inner
                .by_sender
                .get(&sender)
                .map(|m| {
                    m.iter()
                        .filter(|(n, _)| **n != nonce)
                        .fold((0usize, 0u64), |(c, b), (_, s)| {
                            (c + 1, b.saturating_add(pending_tx_bytes(s)))
                        })
                })
                .unwrap_or((0, 0));
            if others > 0 && other_bytes.saturating_add(size) > self.max_pending_bytes_per_sender {
                return Err(MempoolError::PendingBytesExceeded {
                    sender,
                    limit: self.max_pending_bytes_per_sender,
                });
            }
        }
        if !is_replacement {
            let sender_count = inner.by_sender.get(&sender).map(|m| m.len()).unwrap_or(0);
            if sender_count >= self.max_pending_per_sender {
                return Err(MempoolError::PendingLimitExceeded {
                    sender,
                    limit: self.max_pending_per_sender,
                });
            }
            // Free-path anti-spam: tighter pending cap when tip is zero and optional fees are on.
            if tip == 0 && self.optional_fees_active() {
                let free_count = inner
                    .by_sender
                    .get(&sender)
                    .map(|m| m.values().filter(|s| s.priority_tip == 0).count())
                    .unwrap_or(0);
                if free_count >= self.max_free_pending_per_sender {
                    return Err(MempoolError::FreePendingLimitExceeded {
                        sender,
                        limit: self.max_free_pending_per_sender,
                    });
                }
            }
            if !restoring && inner.len >= self.max_total {
                Self::evict_for(&mut inner, sender, sender_count, self.max_total)?;
            }
        }
        if !restoring {
            let freed = replaced_bytes.unwrap_or(0);
            while inner.len > 0
                && inner.bytes.saturating_sub(freed).saturating_add(size) > self.max_total_bytes
            {
                let sender_count = inner.by_sender.get(&sender).map(|m| m.len()).unwrap_or(0);
                Self::evict_for(&mut inner, sender, sender_count, self.max_total).map_err(
                    |_| MempoolError::MempoolBytesFull {
                        limit: self.max_total_bytes,
                    },
                )?;
            }
        }
        let prev = inner
            .by_sender
            .entry(sender)
            .or_default()
            .insert(nonce, signed);
        if let Some(old_signed) = prev {
            inner.by_id.remove(&old_signed.tx.id());
            inner.bytes = inner.bytes.saturating_sub(pending_tx_bytes(&old_signed));
        } else {
            inner.len += 1;
        }
        inner.bytes = inner.bytes.saturating_add(size);
        inner.by_id.insert(tx_id, ());
        Ok(())
    }

    /// Make room for one tx from `newcomer` (holding `newcomer_count` pending): evict the lowest-tip
    /// (then highest-nonce) tx of the sender with the most pending txs (ties: highest account id)
    /// when that sender would still hold more than the newcomer afterwards.
    fn evict_for(
        inner: &mut MempoolInner,
        newcomer: AccountId,
        newcomer_count: usize,
        max_total: usize,
    ) -> Result<(), MempoolError> {
        let victim = inner
            .by_sender
            .iter()
            .filter(|(id, m)| **id != newcomer && !m.is_empty())
            .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| a.0 .0.cmp(&b.0 .0)))
            .map(|(id, m)| (*id, m.len()));
        match victim {
            Some((id, count)) if count > newcomer_count + 1 => {
                let by_nonce = inner.by_sender.get_mut(&id).expect("victim exists");
                // Prefer dropping the lowest tip; among equals, highest nonce (newest).
                let evict_nonce = by_nonce
                    .iter()
                    .min_by(|a, b| {
                        a.1.priority_tip
                            .cmp(&b.1.priority_tip)
                            .then_with(|| b.0.cmp(a.0))
                    })
                    .map(|(n, _)| *n)
                    .expect("non-empty");
                let evicted = by_nonce.remove(&evict_nonce).expect("nonce present");
                if by_nonce.is_empty() {
                    inner.by_sender.remove(&id);
                }
                inner.by_id.remove(&evicted.tx.id());
                inner.len = inner.len.saturating_sub(1);
                inner.bytes = inner.bytes.saturating_sub(pending_tx_bytes(&evicted));
                Ok(())
            }
            _ => Err(MempoolError::MempoolFull { limit: max_total }),
        }
    }

    /// Remove and return signed transactions up to `max` for block inclusion.
    ///
    /// Ordering: a k-way merge over per-sender queues. Each sender's txs are always emitted in
    /// nonce order (a later nonce can never precede an earlier one, so a high tip on nonce 5 cannot
    /// make it execute before nonce 3 and fail). Among the senders' next-ready txs, higher
    /// `priority_tip` goes first, then lower nonce, then sender id (deterministic). With all tips `0`
    /// this is exactly the historical (nonce, sender) order.
    ///
    /// Cost is `O(max * log(senders))` rather than sorting every pending tx each block.
    pub fn drain_for_block(&self, max: usize) -> Vec<SignedTransaction> {
        self.drain_for_block_with_vm_budget(max, u64::MAX, boing_execution::GAS_PER_CONTRACT_CALL)
    }

    /// [`Self::drain_for_block`] with a builder-side cap on VM work: each tx weighs its
    /// [`boing_execution::max_vm_gas_with`] under `call_gas_limit` (0 for transfers and other
    /// fixed-cost txs), and once the
    /// block's total would pass `vm_gas_budget` a sender whose next tx is VM work is skipped for this
    /// block (that tx and its later nonces stay pending, so no nonce gap is created). The first VM tx
    /// is always admitted, so a block can always make progress.
    ///
    /// Builder policy only: importers do not check it, so it changes no consensus rule
    /// (internal review 2026-11, VM-3).
    pub fn drain_for_block_with_vm_budget(
        &self,
        max: usize,
        vm_gas_budget: u64,
        call_gas_limit: u64,
    ) -> Vec<SignedTransaction> {
        self.drain_ready_for_block(max, vm_gas_budget, call_gas_limit, |_| None)
    }

    /// [`Self::drain_for_block_with_vm_budget`] that only emits txs able to execute against the
    /// tip state: for every sender with a known `account_nonce`, pending txs below it are dropped
    /// (already consumed) and the sender is drained only while its nonces are contiguous from it.
    /// A tx with a nonce gap stays queued until the gap is filled, so a block only carries txs
    /// that can execute. Senders for which `account_nonce` returns `None` are drained as before.
    /// Builder policy only: block validity is unchanged.
    pub fn drain_ready_for_block<F>(
        &self,
        max: usize,
        vm_gas_budget: u64,
        call_gas_limit: u64,
        account_nonce: F,
    ) -> Vec<SignedTransaction>
    where
        F: Fn(&AccountId) -> Option<u64>,
    {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;

        let mut guard = self.lock_inner();
        let inner = &mut *guard;
        // Expected next nonce per sender (only for senders with a known account nonce).
        let mut expected: HashMap<AccountId, u64> = HashMap::new();
        let senders: Vec<AccountId> = inner.by_sender.keys().copied().collect();
        let mut stale_removed = 0usize;
        for sender in senders {
            let Some(next_nonce) = account_nonce(&sender) else {
                continue;
            };
            expected.insert(sender, next_nonce);
            let Some(by_nonce) = inner.by_sender.get_mut(&sender) else {
                continue;
            };
            let keep = by_nonce.split_off(&next_nonce);
            let stale = std::mem::replace(by_nonce, keep);
            if by_nonce.is_empty() {
                inner.by_sender.remove(&sender);
            }
            for (_, signed) in stale {
                inner.by_id.remove(&signed.tx.id());
                inner.bytes = inner.bytes.saturating_sub(pending_tx_bytes(&signed));
                stale_removed += 1;
            }
        }
        inner.len = inner.len.saturating_sub(stale_removed);
        let ready = |sender: &AccountId, nonce: u64, expected: &HashMap<AccountId, u64>| {
            expected.get(sender).is_none_or(|e| *e == nonce)
        };
        // Max-heap on (tip, Reverse(nonce), Reverse(sender)): highest tip, then lowest nonce, then lowest sender.
        let mut heap: BinaryHeap<(u128, Reverse<u64>, Reverse<[u8; 32]>)> = BinaryHeap::new();
        for (sender, by_nonce) in inner.by_sender.iter() {
            if let Some((nonce, signed)) = by_nonce.iter().next() {
                if ready(sender, *nonce, &expected) {
                    heap.push((signed.priority_tip, Reverse(*nonce), Reverse(sender.0)));
                }
            }
        }
        let mut out = Vec::with_capacity(max.min(inner.len));
        let mut vm_gas = 0u64;
        let mut tx_bytes = 0u64;
        while out.len() < max {
            let Some((_tip, Reverse(nonce), Reverse(sender_bytes))) = heap.pop() else {
                break;
            };
            let sender = AccountId(sender_bytes);
            let (signed, next) = {
                let Some(by_nonce) = inner.by_sender.get_mut(&sender) else {
                    continue;
                };
                let Some(candidate) = by_nonce.get(&nonce) else {
                    continue;
                };
                let weight = builder_vm_weight(candidate, call_gas_limit);
                let size = builder_tx_bytes(candidate);
                if weight > 0 && vm_gas > 0 && vm_gas.saturating_add(weight) > vm_gas_budget {
                    continue; // leave this sender's queue for the next block
                }
                if tx_bytes > 0 && tx_bytes.saturating_add(size) > MAX_BLOCK_TX_BYTES {
                    continue; // same: the block's encoded transactions would outgrow gossip
                }
                vm_gas = vm_gas.saturating_add(weight);
                tx_bytes = tx_bytes.saturating_add(size);
                let Some(signed) = by_nonce.remove(&nonce) else {
                    continue;
                };
                if let Some(e) = expected.get_mut(&sender) {
                    *e = nonce.saturating_add(1);
                }
                let next = by_nonce
                    .iter()
                    .next()
                    .filter(|(n, _)| ready(&sender, **n, &expected))
                    .map(|(n, s)| (s.priority_tip, Reverse(*n), Reverse(sender.0)));
                if by_nonce.is_empty() {
                    inner.by_sender.remove(&sender);
                }
                (signed, next)
            };
            inner.by_id.remove(&signed.tx.id());
            inner.len = inner.len.saturating_sub(1);
            inner.bytes = inner.bytes.saturating_sub(pending_tx_bytes(&signed));
            out.push(signed);
            if let Some(n) = next {
                heap.push(n);
            }
        }
        out
    }

    /// Re-insert signed transactions (e.g. after block production or consensus failure).
    /// Duplicates are skipped; invalid signatures are skipped. Used to restore txs when a block is not committed.
    pub fn reinsert(&self, signed_txs: Vec<SignedTransaction>) {
        let policy = boing_primitives::tx_verify_policy();
        for signed in signed_txs {
            let _ = self.insert_checked(signed, DeployQaMode::Skip, true, policy);
        }
    }

    /// Drop pending txs that a just-committed block made unexecutable.
    ///
    /// For every sender with a tx in `included`, removes all of that sender's pending txs whose nonce
    /// is below `account_nonce(sender)` (the post-commit account nonce). That covers the included txs
    /// themselves (same tx id, nonce now consumed) and any same-nonce replacement that lost the race.
    /// Future nonces stay queued.
    ///
    /// Must run on **every** commit path, including blocks proposed by other validators and
    /// catch-up imports: those txs were never drained from this node's pool (they arrived by
    /// gossip), and leaving them in made the next local proposal re-include them as
    /// `Invalid nonce` duplicates (testnet 6913, e.g. blocks 66276/66277).
    ///
    /// Returns how many pending txs were removed.
    pub fn prune_committed<F>(
        &self,
        included: &[boing_primitives::Transaction],
        account_nonce: F,
    ) -> usize
    where
        F: Fn(&AccountId) -> Option<u64>,
    {
        if included.is_empty() {
            return 0;
        }
        let mut senders: Vec<AccountId> = included.iter().map(|t| t.sender).collect();
        senders.sort_by_key(|a| a.0);
        senders.dedup();
        let mut guard = self.lock_inner();
        let inner = &mut *guard;
        let mut removed = 0usize;
        for sender in senders {
            let Some(next_nonce) = account_nonce(&sender) else {
                continue;
            };
            let Some(by_nonce) = inner.by_sender.get_mut(&sender) else {
                continue;
            };
            let keep = by_nonce.split_off(&next_nonce);
            let stale = std::mem::replace(by_nonce, keep);
            if by_nonce.is_empty() {
                inner.by_sender.remove(&sender);
            }
            for (_, signed) in stale {
                inner.by_id.remove(&signed.tx.id());
                inner.bytes = inner.bytes.saturating_sub(pending_tx_bytes(&signed));
                removed += 1;
            }
        }
        inner.len = inner.len.saturating_sub(removed);
        removed
    }

    /// Number of pending transactions.
    pub fn len(&self) -> usize {
        self.lock_inner().len
    }

    /// Whether a pending transaction with this id ([`Transaction::id`] on the signed payload) is in the pool.
    pub fn contains_tx_id(&self, tx_id: &Hash) -> bool {
        self.lock_inner().by_id.contains_key(tx_id)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Next nonce for a **new** transaction from `sender`, given the committed `chain_nonce`
    /// (`AccountState::nonce` on chain). When this sender already has pending txs in the mempool,
    /// returns one past the highest pending nonce (so callers do not rebuild the same `tx.id()` and
    /// hit [`MempoolError::Duplicate`]). Used by the testnet faucet RPC.
    pub fn suggested_next_nonce(&self, sender: AccountId, chain_nonce: u64) -> u64 {
        let inner = self.lock_inner();
        match inner.by_sender.get(&sender) {
            Some(by_nonce) if !by_nonce.is_empty() => {
                let max_pending = *by_nonce.keys().next_back().expect("non-empty");
                max_pending.saturating_add(1).max(chain_nonce)
            }
            _ => chain_nonce,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeployQaMode {
    Enforce,
    Skip,
    AdmitUnsure,
}

#[derive(Debug, thiserror::Error)]
pub enum MempoolError {
    #[error("Duplicate transaction")]
    Duplicate,
    #[error("Invalid gas_limit: {0}")]
    GasLimitInvalid(String),
    #[error("Invalid signature")]
    InvalidSignature,
    #[error("Legacy signature rejected: sign with the chain id (v2 signing domain) after the activation height")]
    LegacySignature,
    #[error("Invalid batch: {0}")]
    InvalidBatch(boing_primitives::BatchValidationError),
    #[error("Pending limit exceeded: sender has too many pending txs (max {limit})")]
    PendingLimitExceeded { sender: AccountId, limit: usize },
    #[error(
        "Free-tx pending limit exceeded: sender has too many zero-tip pending txs (max {limit}); attach a priority tip or wait"
    )]
    FreePendingLimitExceeded { sender: AccountId, limit: usize },
    #[error("Mempool full ({limit} pending txs); try again later")]
    MempoolFull { limit: usize },
    /// Pending txs already hold the global byte budget and none could be evicted.
    #[error("Mempool full ({limit} pending bytes); try again later")]
    MempoolBytesFull { limit: u64 },
    /// This sender's pending txs would exceed the per-sender byte budget.
    #[error("Pending bytes exceeded: sender's pending txs would exceed {limit} bytes; wait for inclusion")]
    PendingBytesExceeded { sender: AccountId, limit: u64 },
    /// More access-list entries than mempool policy admits.
    #[error("access list has {got} entries (max {max})")]
    AccessListTooLarge { got: usize, max: usize },
    /// Same (sender, nonce) replacement must carry a strictly higher `priority_tip`.
    #[error(
        "underpriced replacement: pending tip is {have}, replacement tip is {got} (must be higher)"
    )]
    UnderpricedReplacement { have: u128, got: u128 },
    #[error("insufficient balance for fee: have {have}, need {need}")]
    InsufficientFee { have: u128, need: u128 },
    /// The tx nonce is below the sender's committed nonce, so it can never execute.
    #[error("stale nonce: account nonce is {expected}, tx nonce is {got}")]
    StaleNonce { expected: u64, got: u64 },
    /// The tx nonce is too far above the sender's committed nonce ([`MAX_NONCE_AHEAD`]).
    #[error("nonce too far ahead: account nonce is {expected}, tx nonce is {got} (max {max_ahead} ahead)")]
    NonceTooFarAhead {
        expected: u64,
        got: u64,
        max_ahead: u64,
    },
    /// The sender has no account on chain (nothing to charge, nothing that could execute).
    #[error("unknown sender: account has no on-chain balance; fund it before sending")]
    UnknownSender,
    #[error("free tx rejected: sender balance {have} below free_tx_min_balance {need}")]
    FreeTxBalanceGate { have: u128, need: u128 },
    /// Protocol QA rejected this deployment; rule_id and message give user feedback.
    #[error("QA rejected: {0}")]
    QaRejected(QaReject),
    /// Deployment referred to community QA pool (Unsure); not accepted until pool decides.
    #[error("Deployment referred to community QA pool (tx_hash={0})")]
    QaPendingPool(Hash),
    #[error("QA pool enqueue failed: {0}")]
    QaPoolEnqueue(String),
    #[error("QA pool disabled by governance")]
    QaPoolDisabled,
    #[error("QA pool is at capacity (max_pending_items); try later")]
    QaPoolFull,
    #[error("QA pool deployer pending limit exceeded")]
    QaPoolDeployerCap,
    /// Open validator registration / deregistration / unjail would fail (or the mode is not active).
    #[error("open validator tx rejected: {0}")]
    OpenValidatorRejected(String),
    /// Name registry tx would fail (or the registry is not active yet).
    #[error("name tx rejected: {0}")]
    NameRejected(String),
    #[error("vesting rejected: {0}")]
    VestingRejected(String),
    #[error("multisig rejected: {0}")]
    MultisigRejected(String),
    /// PutBlob rejected (feature off, oversize, bad retention, …).
    #[error("media blob rejected: {0}")]
    MediaBlobRejected(String),
    /// Governance consensus tx rejected (activation / allowlist / phase).
    #[error("governance tx rejected: {0}")]
    GovernanceRejected(String),
    /// Native value on contract calls before the activation height.
    #[error("native value on contract calls is not active until height {from}")]
    NativeValueNotActive { from: u64 },
    /// Gossip path refused an expensive VM precheck under load (issue #61 item 18).
    #[error("gossip precheck throttled; try again later")]
    GossipPrecheckThrottled,
}

/// Builder-side cap on the encoded size of a block's transactions. Leaves 1 MiB of the default
/// gossip frame for the header, framing and the other per-tx vectors (GHSA-xhjc-wwj3-r63g: tiny
/// declared gas limits let ~1000 large deploys into one block, past the 17 MiB gossip limit).
pub const MAX_BLOCK_TX_BYTES: u64 =
    (boing_p2p::gossip_limits::DEFAULT_MAX_GOSSIP_MESSAGE_BYTES as u64).saturating_sub(1024 * 1024);

/// VM weight of a tx for block building: the declared-limit bound from
/// [`boing_execution::max_vm_gas_declared`], but never below the payload's fixed gas, so a
/// declared limit under the fixed cost (which can only fail out of gas) cannot weigh ~nothing.
fn builder_vm_weight(s: &SignedTransaction, call_gas_limit: u64) -> u64 {
    let declared = boing_execution::max_vm_gas_declared(&s.tx.payload, call_gas_limit, s.gas_limit)
        .unwrap_or(0);
    let fixed = boing_execution::max_vm_gas_with(&s.tx.payload, 0).unwrap_or(0);
    declared.max(fixed)
}

/// Encoded size of a tx in a block: the transaction plus its signature, tip and gas-limit entries.
fn builder_tx_bytes(s: &SignedTransaction) -> u64 {
    bincode::serialized_size(&s.tx)
        .unwrap_or(u64::MAX / 2)
        .saturating_add(64 + 16 + 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::{AccessList, Transaction, TransactionPayload};
    use boing_qa::{RuleId, RuleRegistry};
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    #[test]
    fn unsure_deploy_insert_after_pool_allow_skips_qa() {
        let reg = RuleRegistry::new().with_always_review_categories(vec!["meme".to_string()]);
        let pool = Mempool::new().with_qa_registry(reg);
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let tx = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
                bytecode: vec![0x00],
                purpose_category: "meme".to_string(),
                description_hash: None,
                asset_name: None,
                asset_symbol: None,
                create2_salt: None,
            },
            access_list: AccessList::default(),
        };
        let signed = SignedTransaction::new(tx, &key);
        assert!(matches!(
            pool.insert(signed.clone()),
            Err(MempoolError::QaPendingPool(_))
        ));
        assert!(pool.insert_after_pool_allow(signed).is_ok());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn qa_stats_count_each_deploy_once_by_outcome() {
        let reg = RuleRegistry::new().with_always_review_categories(vec!["meme".to_string()]);
        let pool = Mempool::new().with_qa_registry(reg);
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let deploy = |nonce: u64, bytecode: Vec<u8>, purpose: &str| {
            SignedTransaction::new(
                Transaction {
                    nonce,
                    sender,
                    payload: TransactionPayload::ContractDeployWithPurposeAndMetadata {
                        bytecode,
                        purpose_category: purpose.to_string(),
                        description_hash: None,
                        asset_name: None,
                        asset_symbol: None,
                        create2_salt: None,
                    },
                    access_list: AccessList::default(),
                },
                &key,
            )
        };
        pool.insert(deploy(0, vec![0x00], "dapp")).unwrap();
        let unsure = deploy(1, vec![0x00], "meme");
        assert!(pool.insert(unsure.clone()).is_err());
        // Re-admitting the Unsure deploy for on-chain review does not count it again.
        pool.insert_unsure_for_inclusion(unsure).unwrap();
        assert!(pool.insert(deploy(2, vec![0xee], "dapp")).is_err());
        assert!(pool.insert(deploy(2, vec![], "dapp")).is_err());

        let s = pool.qa_stats();
        assert_eq!((s.allow, s.unsure, s.reject), (1, 1, 2));
        assert_eq!(s.reject_by_rule.get(RuleId::INVALID_OPCODE), Some(&1));
        assert_eq!(s.reject_by_rule.get(RuleId::MALFORMED_BYTECODE), Some(&1));
    }

    #[test]
    fn pending_per_sender_limit_blocks_extra_nonces() {
        let pool = Mempool::new().with_max_pending_per_sender(2);
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        for nonce in 0u64..2 {
            let tx = Transaction {
                nonce,
                sender,
                payload: TransactionPayload::Transfer {
                    to: AccountId([2u8; 32]),
                    amount: 1,
                },
                access_list: AccessList::default(),
            };
            pool.insert(SignedTransaction::new(tx, &key)).unwrap();
        }
        let tx3 = Transaction {
            nonce: 2,
            sender,
            payload: TransactionPayload::Transfer {
                to: AccountId([2u8; 32]),
                amount: 1,
            },
            access_list: AccessList::default(),
        };
        assert!(matches!(
            pool.insert(SignedTransaction::new(tx3, &key)),
            Err(MempoolError::PendingLimitExceeded { limit: 2, .. })
        ));
    }

    #[test]
    fn suggested_next_nonce_accounts_for_pending_same_sender() {
        let pool = Mempool::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let to = AccountId([3u8; 32]);
        let tx0 = Transaction {
            nonce: 5,
            sender,
            payload: TransactionPayload::Transfer { to, amount: 1 },
            access_list: AccessList::default(),
        };
        pool.insert(SignedTransaction::new(tx0, &key)).unwrap();
        assert_eq!(pool.suggested_next_nonce(sender, 5), 6);
        assert_eq!(pool.suggested_next_nonce(sender, 4), 6);
    }

    #[test]
    fn suggested_next_nonce_empty_mempool_is_chain_nonce() {
        let pool = Mempool::new();
        let sender = AccountId([9u8; 32]);
        assert_eq!(pool.suggested_next_nonce(sender, 12), 12);
    }

    #[test]
    fn set_max_pending_per_sender_updates_limit() {
        let mut pool = Mempool::new().with_max_pending_per_sender(16);
        pool.set_max_pending_per_sender(1);
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let t0 = Transaction {
            nonce: 0,
            sender,
            payload: TransactionPayload::Transfer {
                to: AccountId([2u8; 32]),
                amount: 1,
            },
            access_list: AccessList::default(),
        };
        pool.insert(SignedTransaction::new(t0, &key)).unwrap();
        let t1 = Transaction {
            nonce: 1,
            sender,
            payload: TransactionPayload::Transfer {
                to: AccountId([2u8; 32]),
                amount: 1,
            },
            access_list: AccessList::default(),
        };
        assert!(matches!(
            pool.insert(SignedTransaction::new(t1, &key)),
            Err(MempoolError::PendingLimitExceeded { limit: 1, .. })
        ));
    }

    fn transfer(key: &SigningKey, nonce: u64) -> SignedTransaction {
        let sender = AccountId(key.verifying_key().to_bytes());
        SignedTransaction::new(
            Transaction {
                nonce,
                sender,
                payload: TransactionPayload::Transfer {
                    to: AccountId([2u8; 32]),
                    amount: 1,
                },
                access_list: AccessList::default(),
            },
            key,
        )
    }

    /// A transfer padded with `entries` repeated access-list accounts.
    fn padded_transfer(key: &SigningKey, nonce: u64, entries: usize) -> SignedTransaction {
        let mut s = transfer(key, nonce);
        s.tx.access_list = AccessList::new(vec![AccountId([3u8; 32]); entries], vec![]);
        SignedTransaction::new(s.tx, key)
    }

    #[test]
    fn oversized_access_list_is_rejected_at_admission() {
        // GHSA-95j2-c2vw-3m83: 100,000-entry lists were admitted and retained.
        let pool = Mempool::new();
        let key = SigningKey::generate(&mut OsRng);
        assert!(matches!(
            pool.insert(padded_transfer(&key, 0, MAX_ACCESS_LIST_ENTRIES + 1)),
            Err(MempoolError::AccessListTooLarge { .. })
        ));
        pool.insert(padded_transfer(&key, 0, MAX_ACCESS_LIST_ENTRIES))
            .unwrap();
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn pending_bytes_track_insert_replace_drain_and_prune() {
        let pool = Mempool::new();
        let key = SigningKey::generate(&mut OsRng);
        let a = padded_transfer(&key, 0, 10);
        let b = padded_transfer(&key, 1, 20);
        let (sa, sb) = (pending_tx_bytes(&a), pending_tx_bytes(&b));
        pool.insert(a).unwrap();
        pool.insert(b).unwrap();
        assert_eq!(pool.pending_bytes(), sa + sb);
        // replacement with a higher tip swaps the charged size
        let mut r = padded_transfer(&key, 1, 30);
        r = SignedTransaction::new_for_chain_with_tip(r.tx, &key, 6913, 5);
        let sr = pending_tx_bytes(&r);
        let policy = boing_primitives::TxSigPolicy {
            chain_id: Some(6913),
            require_v2: false,
        };
        pool.insert_with_policy(r, policy).unwrap();
        assert_eq!(pool.pending_bytes(), sa + sr);
        let drained = pool.drain_for_block(1);
        assert_eq!(drained.len(), 1);
        assert_eq!(pool.pending_bytes(), sr);
        let sender = AccountId(key.verifying_key().to_bytes());
        let included = vec![drained[0].tx.clone()];
        pool.prune_committed(&included, |id| (*id == sender).then_some(2));
        assert_eq!(pool.len(), 0);
        assert_eq!(pool.pending_bytes(), 0);
    }

    #[test]
    fn per_sender_byte_budget_allows_one_large_tx_then_refuses_more() {
        let key = SigningKey::generate(&mut OsRng);
        let one = pending_tx_bytes(&padded_transfer(&key, 0, 500));
        let pool = Mempool::new().with_max_pending_bytes_per_sender(one + one / 2);
        // A first tx is always admitted, even above the budget.
        let big = Mempool::new().with_max_pending_bytes_per_sender(1);
        big.insert(padded_transfer(&key, 0, 500)).unwrap();
        assert!(matches!(
            big.insert(padded_transfer(&key, 1, 500)),
            Err(MempoolError::PendingBytesExceeded { .. })
        ));
        pool.insert(padded_transfer(&key, 0, 500)).unwrap();
        assert!(matches!(
            pool.insert(padded_transfer(&key, 1, 500)),
            Err(MempoolError::PendingBytesExceeded { .. })
        ));
        pool.insert(transfer(&key, 1)).unwrap();
    }

    #[test]
    fn global_byte_budget_evicts_heaviest_sender_then_refuses() {
        let whale = SigningKey::generate(&mut OsRng);
        let unit = pending_tx_bytes(&padded_transfer(&whale, 0, 500));
        let pool = Mempool::new().with_max_total_bytes(unit * 4);
        for n in 0..4 {
            pool.insert(padded_transfer(&whale, n, 500)).unwrap();
        }
        // A newcomer displaces the whale's newest tx instead of growing the pool past the budget.
        let k1 = SigningKey::generate(&mut OsRng);
        pool.insert(padded_transfer(&k1, 0, 500)).unwrap();
        assert!(pool.pending_bytes() <= unit * 4);
        assert_eq!(pool.len(), 4);
        // Fill with distinct one-tx senders until nobody holds more than a newcomer: then refuse.
        for _ in 0..4 {
            let k = SigningKey::generate(&mut OsRng);
            let _ = pool.insert(padded_transfer(&k, 0, 500));
        }
        let late = SigningKey::generate(&mut OsRng);
        assert!(matches!(
            pool.insert(padded_transfer(&late, 0, 500)),
            Err(MempoolError::MempoolBytesFull { .. })
        ));
        assert!(pool.pending_bytes() <= unit * 4);
    }

    #[test]
    fn prune_committed_drops_consumed_nonces_and_keeps_future_ones() {
        let pool = Mempool::new();
        let key = SigningKey::generate(&mut OsRng);
        let sender = AccountId(key.verifying_key().to_bytes());
        let other_key = SigningKey::generate(&mut OsRng);
        let other = AccountId(other_key.verifying_key().to_bytes());
        let t0 = transfer(&key, 0);
        let t1 = transfer(&key, 1);
        let t2 = transfer(&key, 2);
        let o0 = transfer(&other_key, 0);
        for s in [t0.clone(), t1.clone(), t2.clone(), o0.clone()] {
            pool.insert(s).unwrap();
        }
        assert_eq!(pool.len(), 4);
        // Block committed t0 and t1 (sender nonce now 2); `other` was not in the block.
        let removed = pool.prune_committed(&[t0.tx.clone(), t1.tx.clone()], |id| {
            if *id == sender {
                Some(2)
            } else if *id == other {
                Some(5) // not touched by the block: must not be pruned
            } else {
                None
            }
        });
        assert_eq!(removed, 2);
        assert_eq!(pool.len(), 2);
        assert!(!pool.contains_tx_id(&t0.tx.id()));
        assert!(!pool.contains_tx_id(&t1.tx.id()));
        assert!(pool.contains_tx_id(&t2.tx.id()));
        assert!(pool.contains_tx_id(&o0.tx.id()));
        // The pruned tx id can be admitted again at the pool level (the node-level stale-nonce
        // precheck is what rejects it); drain order stays consistent with `len`.
        let drained = pool.drain_for_block(10);
        assert_eq!(drained.len(), 2);
        assert_eq!(pool.len(), 0);
    }

    #[test]
    fn poisoned_mutex_does_not_brick_pool() {
        // Regression: `inner.lock().unwrap()` panicked forever once any panic poisoned the lock,
        // permanently taking mempool admission/RPC paths down with it.
        let pool = Mempool::new();
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = pool.inner.lock().unwrap();
            panic!("simulated panic while holding the mempool lock");
        }));
        std::panic::set_hook(prev);
        assert!(poisoned.is_err());
        assert!(pool.inner.is_poisoned(), "test setup must poison the mutex");
        // Every public entry point must recover instead of panicking.
        assert_eq!(pool.len(), 0);
        let key = SigningKey::generate(&mut OsRng);
        assert!(pool.insert(transfer(&key, 0)).is_ok());
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.drain_for_block(10).len(), 1);
    }

    #[test]
    fn global_cap_evicts_from_heaviest_sender_and_rejects_when_fair() {
        // Security review #7.
        let pool = Mempool::new().with_max_total(6);
        let whale = SigningKey::generate(&mut OsRng);
        let whale_id = AccountId(whale.verifying_key().to_bytes());
        for n in 0..6 {
            pool.insert(transfer(&whale, n)).unwrap();
        }
        assert_eq!(pool.len(), 6);
        // newcomers displace the whale's newest txs
        let mut small = Vec::new();
        for _ in 0..3 {
            let k = SigningKey::generate(&mut OsRng);
            pool.insert(transfer(&k, 0)).unwrap();
            small.push(k);
        }
        assert_eq!(pool.len(), 6);
        assert_eq!(
            pool.suggested_next_nonce(whale_id, 0),
            3,
            "nonces 3..5 evicted, 0..2 kept"
        );
        // whale 3 vs a newcomer with 0: 3 > 0 + 1, so the whale loses one more
        let k4 = SigningKey::generate(&mut OsRng);
        pool.insert(transfer(&k4, 0)).unwrap();
        assert_eq!(pool.suggested_next_nonce(whale_id, 0), 2);
        // whale 2 vs newcomer 0: 2 > 0 + 1, still evicts
        let k5 = SigningKey::generate(&mut OsRng);
        pool.insert(transfer(&k5, 0)).unwrap();
        // every sender now holds 1: further newcomers are rejected, nobody is evicted
        let k6 = SigningKey::generate(&mut OsRng);
        assert!(matches!(
            pool.insert(transfer(&k6, 0)),
            Err(MempoolError::MempoolFull { limit: 6 })
        ));
        // a sender cannot evict others to grow beyond them
        assert!(matches!(
            pool.insert(transfer(&small[0], 1)),
            Err(MempoolError::MempoolFull { .. })
        ));
        assert_eq!(pool.len(), 6);
        // same-tip replacement is rejected; a higher tip still works when the pool is full
        let k4_id = AccountId(k4.verifying_key().to_bytes());
        let same_tip = SignedTransaction::new(
            Transaction {
                nonce: 0,
                sender: k4_id,
                payload: TransactionPayload::Transfer {
                    to: AccountId([7u8; 32]),
                    amount: 2,
                },
                access_list: AccessList::default(),
            },
            &k4,
        );
        assert!(matches!(
            pool.insert(same_tip),
            Err(MempoolError::UnderpricedReplacement { .. })
        ));
        const CHAIN: u64 = 6913;
        boing_primitives::set_tx_verify_policy(boing_primitives::TxSigPolicy {
            chain_id: Some(CHAIN),
            require_v2: false,
        });
        let higher = SignedTransaction::new_for_chain_with_tip(
            Transaction {
                nonce: 0,
                sender: k4_id,
                payload: TransactionPayload::Transfer {
                    to: AccountId([8u8; 32]),
                    amount: 3,
                },
                access_list: AccessList::default(),
            },
            &k4,
            CHAIN,
            1,
        );
        pool.insert(higher).unwrap();
        assert_eq!(pool.len(), 6);
    }

    #[test]
    fn replacement_rejects_lower_or_equal_tip() {
        const CHAIN: u64 = 6913;
        boing_primitives::set_tx_verify_policy(boing_primitives::TxSigPolicy {
            chain_id: Some(CHAIN),
            require_v2: false,
        });
        let pool = Mempool::new();
        let key = SigningKey::generate(&mut OsRng);
        let id = AccountId(key.verifying_key().to_bytes());
        let mk = |to: u8, tip: u128| {
            SignedTransaction::new_for_chain_with_tip(
                Transaction {
                    nonce: 0,
                    sender: id,
                    payload: TransactionPayload::Transfer {
                        to: AccountId([to; 32]),
                        amount: 1,
                    },
                    access_list: AccessList::default(),
                },
                &key,
                CHAIN,
                tip,
            )
        };
        pool.insert(mk(1, 5)).unwrap();
        assert!(matches!(
            pool.insert(mk(2, 4)),
            Err(MempoolError::UnderpricedReplacement { have: 5, got: 4 })
        ));
        assert!(matches!(
            pool.insert(mk(3, 5)),
            Err(MempoolError::UnderpricedReplacement { have: 5, got: 5 })
        ));
        pool.insert(mk(4, 6)).unwrap();
        assert_eq!(pool.len(), 1);
    }

    fn contract_call(key: &SigningKey, nonce: u64) -> SignedTransaction {
        let sender = AccountId(key.verifying_key().to_bytes());
        SignedTransaction::new(
            Transaction {
                nonce,
                sender,
                payload: TransactionPayload::ContractCall {
                    contract: AccountId([7u8; 32]),
                    calldata: vec![],
                },
                access_list: AccessList::default(),
            },
            key,
        )
    }

    /// VM-3: the builder caps VM work per block; skipped senders keep their whole queue (no nonce
    /// gap), transfers still fill the block, and the first VM tx always fits.
    #[test]
    fn drain_respects_vm_gas_budget_without_nonce_gaps() {
        let pool = Mempool::new();
        let heavy: Vec<SigningKey> = (0..4).map(|_| SigningKey::generate(&mut OsRng)).collect();
        for k in &heavy {
            pool.insert(contract_call(k, 0)).unwrap();
            pool.insert(transfer(k, 1)).unwrap();
        }
        let light = SigningKey::generate(&mut OsRng);
        for n in 0..3 {
            pool.insert(transfer(&light, n)).unwrap();
        }
        let call_gas = boing_execution::GAS_PER_CONTRACT_CALL;
        let out = pool.drain_for_block_with_vm_budget(100, 2 * call_gas, call_gas);
        let calls = out
            .iter()
            .filter(|s| matches!(s.tx.payload, TransactionPayload::ContractCall { .. }))
            .count();
        assert_eq!(calls, 2, "two 40M-gas calls fit an 80M budget");
        assert_eq!(
            out.len(),
            2 * 2 + 3,
            "2 heavy senders (call + transfer) + 3 light transfers"
        );
        // Every drained sender's nonces are contiguous from 0.
        for s in &out {
            let mine: Vec<u64> = out
                .iter()
                .filter(|o| o.tx.sender == s.tx.sender)
                .map(|o| o.tx.nonce)
                .collect();
            assert_eq!(mine, (0..mine.len() as u64).collect::<Vec<_>>());
        }
        assert_eq!(
            pool.len(),
            4,
            "the other two heavy senders wait with both txs"
        );
        // A budget below one call still lets the first call through.
        let out = pool.drain_for_block_with_vm_budget(100, 1, call_gas);
        assert_eq!(out.len(), 2);
    }

    /// GHSA-xhjc-wwj3-r63g: deploys declaring `gas_limit = 1` used to weigh 1 gas each, so 600
    /// 32 KiB deploys filled one block past the 17 MiB gossip frame. They now weigh their fixed
    /// deploy gas, and the block's encoded transactions stay under [`MAX_BLOCK_TX_BYTES`].
    #[test]
    fn tiny_declared_gas_deploys_cannot_overfill_a_block() {
        let pool = Mempool::new();
        let policy = boing_primitives::TxSigPolicy {
            chain_id: Some(6914),
            require_v2: true,
        };
        for i in 0..600u64 {
            let mut seed = [0u8; 32];
            seed[..8].copy_from_slice(&(i + 1).to_le_bytes());
            let key = SigningKey::from_bytes(&seed);
            let sender = AccountId(key.verifying_key().to_bytes());
            let tx = Transaction {
                nonce: 0,
                sender,
                payload: TransactionPayload::ContractDeploy {
                    bytecode: vec![0x00; 32 * 1024],
                    create2_salt: None,
                },
                access_list: AccessList::new(vec![sender], vec![sender]),
            };
            let signed = SignedTransaction::new_for_chain_full(tx, &key, 6914, 0, 1);
            pool.insert_with_policy(signed, policy).unwrap();
        }
        let out = pool.drain_for_block_with_vm_budget(1000, 100_000_000, 10_000_000);
        let fixed = boing_execution::max_vm_gas_with(&out[0].tx.payload, 0).unwrap();
        assert!(
            out.len() as u64 <= 100_000_000 / fixed,
            "{} deploys",
            out.len()
        );
        let bytes: u64 = out.iter().map(builder_tx_bytes).sum();
        assert!(bytes <= MAX_BLOCK_TX_BYTES, "{bytes} bytes");
        assert_eq!(
            pool.len(),
            600 - out.len(),
            "the rest wait for later blocks"
        );
    }

    /// The byte cap alone (no VM budget) also stops a block before it outgrows gossip.
    #[test]
    fn drain_caps_encoded_block_bytes() {
        let pool = Mempool::new();
        for i in 0..1000u64 {
            let mut seed = [0u8; 32];
            seed[..8].copy_from_slice(&(i + 1).to_le_bytes());
            let key = SigningKey::from_bytes(&seed);
            let sender = AccountId(key.verifying_key().to_bytes());
            let tx = Transaction {
                nonce: 0,
                sender,
                payload: TransactionPayload::ContractDeploy {
                    bytecode: vec![0x00; 32 * 1024],
                    create2_salt: None,
                },
                access_list: AccessList::new(vec![sender], vec![sender]),
            };
            pool.insert_with_policy(
                SignedTransaction::new(tx, &key),
                boing_primitives::TxSigPolicy::default(),
            )
            .unwrap();
        }
        let out = pool.drain_for_block_with_vm_budget(1000, u64::MAX, 10_000_000);
        let bytes: u64 = out.iter().map(builder_tx_bytes).sum();
        assert!(bytes <= MAX_BLOCK_TX_BYTES, "{bytes} bytes");
        assert!(out.len() < 1000 && out.len() > 400, "{} deploys", out.len());
    }

    #[test]
    fn drain_untipped_matches_nonce_then_sender_order_and_respects_max() {
        let pool = Mempool::new();
        let keys: Vec<SigningKey> = (0..5).map(|_| SigningKey::generate(&mut OsRng)).collect();
        for k in &keys {
            for n in 0..3u64 {
                pool.insert(transfer(k, n)).unwrap();
            }
        }
        let first = pool.drain_for_block(7);
        assert_eq!(first.len(), 7);
        let keyed: Vec<(u64, [u8; 32])> =
            first.iter().map(|s| (s.tx.nonce, s.tx.sender.0)).collect();
        let mut sorted = keyed.clone();
        sorted.sort();
        assert_eq!(keyed, sorted, "untipped order is (nonce, sender)");
        assert_eq!(pool.len(), 8);
        let rest = pool.drain_for_block(100);
        assert_eq!(rest.len(), 8);
        assert!(pool.is_empty());
        for k in &keys {
            let id = AccountId(k.verifying_key().to_bytes());
            let all: Vec<u64> = first
                .iter()
                .chain(rest.iter())
                .filter(|s| s.tx.sender == id)
                .map(|s| s.tx.nonce)
                .collect();
            assert_eq!(all, vec![0, 1, 2]);
        }
    }

    /// A tx ahead of its account nonce is never drained, a gap is respected, stale nonces are
    /// dropped, and the gapped tx is drained once the gap is filled.
    #[test]
    fn drain_ready_skips_nonce_gaps_and_drops_stale() {
        let pool = Mempool::new();
        let ahead = SigningKey::generate(&mut OsRng);
        let honest = SigningKey::generate(&mut OsRng);
        let ahead_id = AccountId(ahead.verifying_key().to_bytes());
        let honest_id = AccountId(honest.verifying_key().to_bytes());
        pool.insert(transfer(&ahead, 1000)).unwrap();
        pool.insert(transfer(&honest, 4)).unwrap(); // stale: account nonce is 5
        pool.insert(transfer(&honest, 5)).unwrap();
        pool.insert(transfer(&honest, 6)).unwrap();
        pool.insert(transfer(&honest, 8)).unwrap(); // gap at 7
        let nonce_of = |id: &AccountId| {
            if *id == ahead_id {
                Some(0)
            } else if *id == honest_id {
                Some(5)
            } else {
                None
            }
        };
        let out = pool.drain_ready_for_block(100, u64::MAX, 10_000_000, nonce_of);
        let got: Vec<(bool, u64)> = out
            .iter()
            .map(|s| (s.tx.sender == honest_id, s.tx.nonce))
            .collect();
        assert_eq!(got, vec![(true, 5), (true, 6)]);
        // Stale nonce 4 is gone; the gapped honest tx and the far-ahead one stay queued.
        assert_eq!(pool.len(), 2);
        let again = pool.drain_ready_for_block(100, u64::MAX, 10_000_000, nonce_of);
        assert!(again.is_empty(), "future nonces are never drained");
        pool.insert(transfer(&honest, 7)).unwrap();
        let after = |id: &AccountId| {
            if *id == honest_id {
                Some(7)
            } else {
                nonce_of(id)
            }
        };
        let filled = pool.drain_ready_for_block(100, u64::MAX, 10_000_000, after);
        let nonces: Vec<u64> = filled.iter().map(|s| s.tx.nonce).collect();
        assert_eq!(nonces, vec![7, 8]);
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn reinsert_ignores_global_cap() {
        let pool = Mempool::new().with_max_total(2);
        let a = SigningKey::generate(&mut OsRng);
        pool.insert(transfer(&a, 0)).unwrap();
        pool.insert(transfer(&a, 1)).unwrap();
        let drained = pool.drain_for_block(2);
        let b = SigningKey::generate(&mut OsRng);
        let c = SigningKey::generate(&mut OsRng);
        pool.insert(transfer(&b, 0)).unwrap();
        pool.insert(transfer(&c, 0)).unwrap();
        pool.reinsert(drained);
        assert_eq!(
            pool.len(),
            4,
            "txs of a failed block are restored even when the pool is full"
        );
    }
}
