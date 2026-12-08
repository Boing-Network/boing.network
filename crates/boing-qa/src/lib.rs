//! Protocol Quality Assurance — deterministic checks for asset deployment.
//!
//! Modules:
//! - `pool` — Community QA pool (pending queue, voting, resolution)
//!
//! See [QUALITY-ASSURANCE-NETWORK.md](https://github.com/Boing-Network/boing.network/blob/main/docs/QUALITY-ASSURANCE-NETWORK.md) for the full design.
//!
//! This crate provides:
//! - [QaResult]: Allow | Reject | Unsure
//! - [RuleId] and [QaReject] for structured rejection
//! - [check_contract_deploy]: full implementation (bytecode size, opcode whitelist, well-formedness, blocklist)
//! - Purpose declaration is optional; when provided and invalid, Reject. Missing is allowed (§9.4).

/// Outcome of a QA check: allow deployment, reject, or send to community pool (unsure).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QaResult {
    /// Deployment passes all checks; allow inclusion.
    Allow,
    /// Deployment fails a rule; reject with reason.
    Reject(QaReject),
    /// Automation cannot firmly decide; refer to community QA pool.
    Unsure,
}

/// Structured rejection reason for diagnostics and RPC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QaReject {
    pub rule_id: RuleId,
    pub message: String,
    /// Optional link to QA docs (deployer checklist in QUALITY-ASSURANCE-NETWORK) for actionable feedback.
    pub doc_url: Option<String>,
}

/// Doc URL for QA guidance (QUALITY-ASSURANCE-NETWORK Appendix A: Deployer checklist). Override with env or config in production.
pub const QA_PASS_GUIDE_URL: &str = "https://github.com/Boing-Network/boing.network/blob/main/docs/QUALITY-ASSURANCE-NETWORK.md#appendix-a-deployer-checklist-how-to-pass-qa";

/// QA doc page without a fragment; per-rule anchors are appended to this.
pub const QA_DOC_BASE_URL: &str =
    "https://github.com/Boing-Network/boing.network/blob/main/docs/QUALITY-ASSURANCE-NETWORK.md";

/// `doc_url` is RPC/diagnostic only (not part of `VmError` / receipts), so it can change freely.
fn doc_url_for_rule(rule_id: &str) -> Option<String> {
    // Anchors must exist as headings in docs/QUALITY-ASSURANCE-NETWORK.md (GitHub slugs).
    let frag = match rule_id {
        RuleId::MAX_BYTECODE_SIZE
        | RuleId::INVALID_OPCODE
        | RuleId::MALFORMED_BYTECODE
        | RuleId::BLOCKLIST_MATCH => "#hard-rules-must-pass",
        RuleId::PURPOSE_DECLARATION_INVALID => "#valid-purpose-categories",
        RuleId::SOFT_RULE_FAILED | RuleId::ALWAYS_REVIEW_CATEGORY => "#when-you-get-unsure",
        RuleId::CONTENT_POLICY_VIOLATION => {
            "#vulgarity-offensiveness-and-content-moderation-current-scope"
        }
        _ => "#common-rejections-and-fixes",
    };
    Some(format!("{}{}", QA_DOC_BASE_URL, frag))
}

impl std::fmt::Display for QaReject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} — {}", self.rule_id.0, self.message)?;
        if let Some(ref u) = self.doc_url {
            write!(f, " See {}", u)?;
        }
        Ok(())
    }
}

impl QaReject {
    fn new(rule_id: RuleId, message: String) -> Self {
        Self {
            doc_url: doc_url_for_rule(&rule_id.0),
            rule_id,
            message,
        }
    }
}

/// Identifies a QA rule (e.g. max size, opcode whitelist, blocklist).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuleId(pub String);

impl RuleId {
    pub const MAX_BYTECODE_SIZE: &'static str = "MAX_BYTECODE_SIZE";
    pub const INVALID_OPCODE: &'static str = "INVALID_OPCODE";
    pub const MALFORMED_BYTECODE: &'static str = "MALFORMED_BYTECODE";
    pub const BLOCKLIST_MATCH: &'static str = "BLOCKLIST_MATCH";
    pub const SCAM_PATTERN_MATCH: &'static str = "SCAM_PATTERN_MATCH";
    pub const PURPOSE_DECLARATION_INVALID: &'static str = "PURPOSE_DECLARATION_INVALID";
    pub const ALWAYS_REVIEW_CATEGORY: &'static str = "ALWAYS_REVIEW_CATEGORY";
    pub const SOFT_RULE_FAILED: &'static str = "SOFT_RULE_FAILED";
    /// Asset name or symbol exceeds max length.
    pub const METADATA_TOO_LONG: &'static str = "METADATA_TOO_LONG";
    /// Asset name or symbol contains governance-forbidden content (vulgarity, offensiveness, etc.).
    pub const CONTENT_POLICY_VIOLATION: &'static str = "CONTENT_POLICY_VIOLATION";
}

/// Opcodes added by the native-value rules (testnet height 1150): `BALANCE` (0x31), `CALLVALUE`
/// (0x34), `SELFBALANCE` (0x47) and `NATIVE_TRANSFER` (0xf2). Rejected by deploy QA unless the
/// registry allows them ([`RuleRegistry::with_native_value_opcodes`]), so deploys before the
/// activation height are checked exactly as before.
pub const NATIVE_VALUE_OPCODES: [u8; 4] = [0x31, 0x34, 0x47, 0xf2];

/// `Blake3` (0x20) — allowed only when the registry opts in ([`RuleRegistry::with_blake3_opcodes`]).
pub const BLAKE3_OPCODE: u8 = 0x20;

fn is_valid_opcode_with(b: u8, native_value: bool, blake3: bool) -> bool {
    is_valid_opcode(b)
        || (native_value && NATIVE_VALUE_OPCODES.contains(&b))
        || (blake3 && b == BLAKE3_OPCODE)
}

fn is_valid_opcode(b: u8) -> bool {
    matches!(
        b,
        0x00 | 0x01
            | 0x02
            | 0x03
            | 0x04
            | 0x06
            | 0x08
            | 0x09
            | 0x10
            | 0x11
            | 0x14
            | 0x15
            | 0x16
            | 0x17
            | 0x18
            | 0x19
            | 0x1b
            | 0x1c
            | 0x1d
            | 0x30
            | 0x33
            | 0x40
            | 0x41
            | 0x80
            | 0xa0
            | 0xa1
            | 0xa2
            | 0xa3
            | 0xa4
            | 0x51
            | 0x52
            | 0x54
            | 0x55
            | 0x56
            | 0x57
            | 0xf1
            | 0xf3
            | 0xf5
    ) || (0x60..=0x7f).contains(&b)
}

fn push_immediate_size(b: u8) -> Option<u8> {
    if (0x60..=0x7f).contains(&b) {
        Some(b - 0x5f) // PUSH1=1, PUSH32=32
    } else {
        None
    }
}

/// Validation error: (offset, is_invalid_opcode, message)
fn check_well_formed(
    bytecode: &[u8],
    native_value: bool,
    blake3: bool,
) -> Result<(), (usize, bool, &'static str)> {
    let mut pc = 0;
    while pc < bytecode.len() {
        let op = bytecode[pc];
        if !is_valid_opcode_with(op, native_value, blake3) {
            return Err((pc, true, "Invalid opcode"));
        }
        if let Some(imm_size) = push_immediate_size(op) {
            let imm_size = imm_size as usize;
            pc += 1;
            if pc + imm_size > bytecode.len() {
                return Err((pc, false, "Truncated PUSH immediate"));
            }
            pc += imm_size;
        } else {
            pc += 1;
        }
    }
    if pc != bytecode.len() {
        return Err((pc, false, "Trailing bytes or malformed instruction stream"));
    }
    Ok(())
}

/// Instruction boundaries of a well-formed `code`: every offset where an opcode starts, plus
/// `code.len()`. Bytes inside PUSH immediates are never boundaries. Call only after
/// [`check_well_formed`] passed.
fn instruction_boundaries(code: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        out.push(pc);
        pc += 1 + push_immediate_size(code[pc]).map(usize::from).unwrap_or(0);
    }
    out.push(code.len());
    out
}

/// QA v2 blocklist: whether `bytecode` (or its init body) **starts with** a blocklisted contract,
/// cut at an instruction boundary. Exact-hash matching alone let a deployer slip a blocklisted
/// contract through by appending one dead byte (e.g. a trailing STOP).
fn blocklisted_prefix(bytecode: &[u8], blocklist: &[[u8; 32]]) -> bool {
    use boing_primitives::{contract_deploy_init_body, contract_deploy_uses_init_code, hasher};
    if blocklist.is_empty() {
        return false;
    }
    let body = contract_deploy_init_body(bytecode);
    let marker = usize::from(contract_deploy_uses_init_code(bytecode));
    let hit = |h: &blake3::Hasher| {
        let d: [u8; 32] = *h.finalize().as_bytes();
        blocklist.contains(&d)
    };
    // Full bytecode (marker included) and, when an init marker is present, the body alone.
    let mut full = hasher();
    full.update(&bytecode[..marker]);
    let mut bare = hasher();
    let mut prev = 0;
    for b in instruction_boundaries(body).into_iter().skip(1) {
        full.update(&body[prev..b]);
        if marker == 1 {
            bare.update(&body[prev..b]);
            if hit(&bare) {
                return true;
            }
        }
        prev = b;
        if hit(&full) {
            return true;
        }
    }
    false
}

/// QA v2 scam patterns: a pattern matches only when it starts at an instruction boundary of the
/// code, so bytes inside PUSH data (constants, addresses) cannot trigger a false match.
fn scam_pattern_at_boundary(bytecode: &[u8], pattern: &[u8]) -> bool {
    let body = boing_primitives::contract_deploy_init_body(bytecode);
    instruction_boundaries(body)
        .into_iter()
        .any(|i| body.get(i..i + pattern.len()) == Some(pattern))
}

/// Default maximum bytecode size (bytes). Governance can change via rule registry.
pub const DEFAULT_MAX_BYTECODE_SIZE: usize = 32 * 1024; // 32 KiB

/// Max length for asset_name (UTF-8 bytes). Must match boing_primitives::TransactionPayload::MAX_ASSET_NAME_LEN.
pub const MAX_ASSET_NAME_LEN: usize = 256;
/// Max length for asset_symbol (UTF-8 bytes). Must match boing_primitives::TransactionPayload::MAX_ASSET_SYMBOL_LEN.
pub const MAX_ASSET_SYMBOL_LEN: usize = 32;

/// Valid purpose categories per QUALITY-ASSURANCE-NETWORK.md §5.3, §10 (meme leniency).
pub const VALID_PURPOSE_CATEGORIES: &[&str] = &[
    "dapp",
    "dApp",
    "token",
    "nft",
    "NFT",
    "meme",
    "community",
    "entertainment",
    "tooling",
    "other",
];

fn is_valid_purpose_category(s: &str) -> bool {
    let s = s.trim().to_lowercase();
    VALID_PURPOSE_CATEGORIES
        .iter()
        .any(|c| c.to_lowercase() == s)
}

/// Soft rules: may return Unsure when automation lacks sufficient knowledge.
/// Per spec §7.4: ambiguous declaration, minimal description with "other", etc.
///
/// Note: `description_hash` is an opaque commitment. This helper only checks that a
/// non-trivial hash **length** was provided for category `"other"` — it does **not**
/// verify description text (audit #61 item 47 naming honesty).
fn check_soft_rules(
    _bytecode: &[u8],
    purpose_category: Option<&str>,
    description_hash: Option<&[u8]>,
) -> Option<QaResult> {
    // Soft rule: "other" category with empty/minimal description **hash** → Unsure (§7.4, §11.2)
    if let Some(cat) = purpose_category {
        if cat.trim().to_lowercase() == "other" {
            let desc_commitment_len = description_hash.map(|d| d.len()).unwrap_or(0);
            if desc_commitment_len < 4 {
                return Some(QaResult::Unsure);
            }
        }
    }
    None
}

/// Check ContractDeploy bytecode and optional purpose declaration.
///
/// Rules applied (in order):
/// 1. Empty bytecode → Reject
/// 2. Size over max → Reject
/// 3. Invalid opcode → Reject
/// 4. Malformed (truncated PUSH, trailing bytes) → Reject
/// 5. Blocklist match → Reject
/// 6. Purpose declaration invalid (when provided) → Reject
/// 7. All pass → Allow
///
/// Purpose is optional (§9.4): if missing, Allow when other checks pass. Meme/community/entertainment are valid.
pub fn check_contract_deploy(
    bytecode: &[u8],
    purpose_category: Option<&str>,
    _description_hash: Option<&[u8]>,
    max_bytecode_size: usize,
) -> QaResult {
    check_contract_deploy_with_blocklist(
        bytecode,
        purpose_category,
        max_bytecode_size,
        &[],
        false,
        false,
    )
}

/// Full check using the complete rule registry. Applies all rules: hard rules, blocklist,
/// scam patterns, always-review categories, content policy (vulgarity/offensiveness), and soft rules.
pub fn check_contract_deploy_full(
    bytecode: &[u8],
    purpose_category: Option<&str>,
    description_hash: Option<&[u8]>,
    registry: &RuleRegistry,
) -> QaResult {
    check_contract_deploy_full_with_metadata(
        bytecode,
        purpose_category,
        description_hash,
        None,
        None,
        registry,
    )
}

/// Full check with optional deploy-time metadata (asset_name, asset_symbol) for content policy.
/// If asset_name or asset_symbol exceed max length, or contain governance-forbidden strings, Reject.
pub fn check_contract_deploy_full_with_metadata(
    bytecode: &[u8],
    purpose_category: Option<&str>,
    description_hash: Option<&[u8]>,
    asset_name: Option<&str>,
    asset_symbol: Option<&str>,
    registry: &RuleRegistry,
) -> QaResult {
    // Metadata length (when provided)
    if let Some(name) = asset_name {
        if name.len() > MAX_ASSET_NAME_LEN {
            return QaResult::Reject(QaReject::new(
                RuleId(RuleId::METADATA_TOO_LONG.to_string()),
                format!(
                    "asset_name length {} exceeds max {}",
                    name.len(),
                    MAX_ASSET_NAME_LEN
                ),
            ));
        }
    }
    if let Some(sym) = asset_symbol {
        if sym.len() > MAX_ASSET_SYMBOL_LEN {
            return QaResult::Reject(QaReject::new(
                RuleId(RuleId::METADATA_TOO_LONG.to_string()),
                format!(
                    "asset_symbol length {} exceeds max {}",
                    sym.len(),
                    MAX_ASSET_SYMBOL_LEN
                ),
            ));
        }
    }

    let base = check_contract_deploy_with_blocklist(
        bytecode,
        purpose_category,
        registry.max_bytecode_size(),
        registry.blocklist(),
        registry.native_value_opcodes(),
        registry.blake3_opcodes(),
    );
    if let QaResult::Reject(_) = base {
        return base;
    }
    // QA v2: a blocklisted contract with extra code appended is still blocklisted.
    if registry.qa_v2_rules() && blocklisted_prefix(bytecode, registry.blocklist()) {
        return QaResult::Reject(QaReject::new(
            RuleId(RuleId::BLOCKLIST_MATCH.to_string()),
            "Bytecode starts with a blocklisted contract (known scam/malware)".to_string(),
        ));
    }

    // Scam patterns: byte sequences that if found → Reject (bounded length/count — see RuleRegistry::validate).
    for pattern in registry
        .scam_patterns()
        .iter()
        .take(RuleRegistry::MAX_SCAM_PATTERNS)
    {
        if pattern.is_empty() || pattern.len() > RuleRegistry::MAX_SCAM_PATTERN_LEN {
            continue;
        }
        let matched = if registry.qa_v2_rules() {
            scam_pattern_at_boundary(bytecode, pattern)
        } else {
            pattern.len() <= bytecode.len() && bytecode.windows(pattern.len()).any(|w| w == pattern)
        };
        if matched {
            return QaResult::Reject(QaReject::new(
                RuleId(RuleId::SCAM_PATTERN_MATCH.to_string()),
                "Bytecode contains known scam/malware pattern".to_string(),
            ));
        }
    }

    // Content policy: vulgarity / offensiveness blocklist (governance-mutable)
    if let Some(reject) =
        check_content_policy(asset_name, asset_symbol, registry.content_blocklist())
    {
        return QaResult::Reject(reject);
    }

    // Policy "always review" categories → Unsure
    if let Some(cat) = purpose_category {
        let cat_lower = cat.trim().to_lowercase();
        if registry.always_review_categories().contains(&cat_lower) {
            return QaResult::Unsure;
        }
    }

    // Soft rules: may return Unsure (e.g. ambiguous declaration)
    if let Some(unsure) = check_soft_rules(bytecode, purpose_category, description_hash) {
        return unsure;
    }

    QaResult::Allow
}

/// Check asset name/symbol against governance content blocklist (forbidden substrings).
/// Case-insensitive. Alphanumeric terms match whole tokens or embedded substrings when len ≥ 4.
/// Terms with spaces or punctuation use substring match. Returns Some(QaReject) if matched.
fn check_content_policy(
    asset_name: Option<&str>,
    asset_symbol: Option<&str>,
    forbidden_terms: &[String],
) -> Option<QaReject> {
    if forbidden_terms.is_empty() {
        return None;
    }
    let check = |s: &str| {
        // Fold common Cyrillic look-alikes so `а`/`е`/… cannot bypass Latin blocklist terms
        // (audit #61 item 47).
        let lower = fold_homoglyphs(&s.trim().to_lowercase());
        for term in forbidden_terms {
            if term.is_empty() {
                continue;
            }
            if content_term_matches(&lower, term) {
                return Some(QaReject::new(
                    RuleId(RuleId::CONTENT_POLICY_VIOLATION.to_string()),
                    "Deployment metadata contains governance-forbidden content (vulgarity/offensiveness policy)"
                        .to_string(),
                ));
            }
        }
        None
    };
    if let Some(name) = asset_name {
        if let Some(r) = check(name) {
            return Some(r);
        }
    }
    if let Some(sym) = asset_symbol {
        if let Some(r) = check(sym) {
            return Some(r);
        }
    }
    None
}

/// Map a few Cyrillic letters that visually mimic Latin ones (best-effort, not full NFKC).
fn fold_homoglyphs(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'а' | 'А' => 'a',
            'е' | 'Е' => 'e',
            'о' | 'О' => 'o',
            'р' | 'Р' => 'p',
            'с' | 'С' => 'c',
            'у' | 'У' => 'y',
            'х' | 'Х' => 'x',
            'і' | 'І' => 'i',
            'ѕ' | 'Ѕ' => 's',
            other => other,
        })
        .collect()
}

/// Whether `text` (already lowercased / homoglyph-folded) matches forbidden `term`.
fn content_term_matches(text: &str, term: &str) -> bool {
    let t = fold_homoglyphs(&term.trim().to_lowercase());
    if t.is_empty() {
        return false;
    }
    let alphanumeric_only = t.chars().all(|c| c.is_ascii_alphanumeric());
    if !alphanumeric_only {
        return text.contains(&t);
    }
    if t.len() >= 4 && text.contains(&t) {
        return true;
    }
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|word| word == t)
}

/// Same as [check_contract_deploy] but with an optional blocklist of bytecode hashes (e.g. known scams).
pub fn check_contract_deploy_with_blocklist(
    bytecode: &[u8],
    purpose_category: Option<&str>,
    max_bytecode_size: usize,
    blocklist_hashes: &[[u8; 32]],
    native_value_opcodes: bool,
    blake3_opcodes: bool,
) -> QaResult {
    use boing_primitives::{contract_deploy_init_body, contract_deploy_uses_init_code};

    if bytecode.is_empty() {
        return QaResult::Reject(QaReject::new(
            RuleId(RuleId::MALFORMED_BYTECODE.to_string()),
            "Bytecode must not be empty".to_string(),
        ));
    }
    if contract_deploy_uses_init_code(bytecode) && contract_deploy_init_body(bytecode).is_empty() {
        return QaResult::Reject(QaReject::new(
            RuleId(RuleId::MALFORMED_BYTECODE.to_string()),
            "Init-code marker present but no init bytecode after prefix".to_string(),
        ));
    }
    if bytecode.len() > max_bytecode_size {
        return QaResult::Reject(QaReject::new(
            RuleId(RuleId::MAX_BYTECODE_SIZE.to_string()),
            format!(
                "Bytecode size {} exceeds maximum {}",
                bytecode.len(),
                max_bytecode_size
            ),
        ));
    }

    let wellformed = contract_deploy_init_body(bytecode);
    if let Err((offset, invalid_opcode, reason)) =
        check_well_formed(wellformed, native_value_opcodes, blake3_opcodes)
    {
        let rule_id = if invalid_opcode {
            RuleId(RuleId::INVALID_OPCODE.to_string())
        } else {
            RuleId(RuleId::MALFORMED_BYTECODE.to_string())
        };
        return QaResult::Reject(QaReject::new(
            rule_id,
            format!("{} at offset {}", reason, offset),
        ));
    }

    // Blocklist: compare BLAKE3 hash of bytecode against known-bad hashes.
    use boing_primitives::hasher;
    let mut h = hasher();
    h.update(bytecode);
    let hash = h.finalize();
    let hash_arr: [u8; 32] = *hash.as_bytes();
    for blocked in blocklist_hashes {
        if hash_arr == *blocked {
            return QaResult::Reject(QaReject::new(
                RuleId(RuleId::BLOCKLIST_MATCH.to_string()),
                "Bytecode matches blocklist (known scam/malware)".to_string(),
            ));
        }
    }

    // Purpose: if provided, must be valid. Missing is allowed (§9.4, §11).
    if let Some(cat) = purpose_category {
        if !cat.trim().is_empty() && !is_valid_purpose_category(cat) {
            return QaResult::Reject(QaReject::new(
                RuleId(RuleId::PURPOSE_DECLARATION_INVALID.to_string()),
                format!(
                    "Invalid purpose category '{}'; valid: dApp, token, NFT, meme, community, entertainment, tooling, other",
                    cat.trim()
                ),
            ));
        }
    }

    QaResult::Allow
}

/// In-memory rule registry. Production: on-chain or governance-driven registry.
/// Governance can update blocklist, scam_patterns, always_review_categories, and content_blocklist
/// via proposals (target_key "qa_registry", value = serialized RuleRegistry).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RuleRegistry {
    max_bytecode_size: usize,
    blocklist: Vec<[u8; 32]>,
    /// Byte sequences that if found in bytecode → Reject (legitimacy heuristic).
    scam_patterns: Vec<Vec<u8>>,
    /// Purpose categories that always go to pool (policy-required review).
    always_review_categories: std::collections::HashSet<String>,
    /// Forbidden substrings in asset name/symbol (vulgarity, offensiveness). Case-insensitive match. Governance-mutable.
    content_blocklist: Vec<String>,
    /// Accept the native-value opcodes ([`NATIVE_VALUE_OPCODES`]).
    /// Defaults to `false` when absent from JSON so deserializing a registry does not
    /// silently enable them; node/VM still set this from the activation height
    /// (audit #61 item 47 — was `serde(skip)`, which always dropped the field).
    #[serde(default)]
    native_value_opcodes: bool,
    /// Accept the Blake3 opcode ([`BLAKE3_OPCODE`]). Defaults to `false`.
    #[serde(default)]
    blake3_opcodes: bool,
    /// QA v2 matching rules ([`RuleRegistry::with_qa_v2_rules`]). Never read from or written to
    /// JSON: the node and VM set it from the QA v2 activation height on every check, so a
    /// governance registry cannot switch it on early.
    #[serde(skip)]
    qa_v2_rules: bool,
}

impl Default for RuleRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleRegistry {
    pub fn new() -> Self {
        Self {
            max_bytecode_size: DEFAULT_MAX_BYTECODE_SIZE,
            blocklist: Vec::new(),
            scam_patterns: Vec::new(),
            always_review_categories: std::collections::HashSet::new(),
            content_blocklist: Vec::new(),
            native_value_opcodes: false,
            blake3_opcodes: false,
            qa_v2_rules: false,
        }
    }

    /// Same registry with the QA v2 matching rules on (`true`) or off: the blocklist also rejects
    /// code that **starts with** a blocklisted contract, and scam patterns match only at
    /// instruction boundaries. Consensus rule: set from the QA v2 activation height.
    pub fn with_qa_v2_rules(mut self, on: bool) -> Self {
        self.qa_v2_rules = on;
        self
    }

    pub fn qa_v2_rules(&self) -> bool {
        self.qa_v2_rules
    }

    /// Same registry, accepting (`true`) or rejecting the native-value opcodes.
    pub fn with_native_value_opcodes(mut self, allow: bool) -> Self {
        self.native_value_opcodes = allow;
        self
    }

    pub fn native_value_opcodes(&self) -> bool {
        self.native_value_opcodes
    }

    /// Same registry, accepting (`true`) or rejecting the Blake3 opcode.
    pub fn with_blake3_opcodes(mut self, allow: bool) -> Self {
        self.blake3_opcodes = allow;
        self
    }

    pub fn blake3_opcodes(&self) -> bool {
        self.blake3_opcodes
    }

    pub fn with_max_bytecode_size(mut self, size: usize) -> Self {
        self.max_bytecode_size = size;
        self
    }

    /// Soft caps for scam-pattern DoS (issue #61 item 43): O(patterns × bytecode) before dedupe.
    pub const MAX_SCAM_PATTERNS: usize = 256;
    pub const MAX_SCAM_PATTERN_LEN: usize = 1_024;
    /// Absolute ceiling for `max_bytecode_size` (governance cannot set unbounded).
    pub const ABSOLUTE_MAX_BYTECODE_SIZE: usize = 16 * 1024 * 1024;

    /// Reject registries that would disable deploy checks or make pattern scans unbounded.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_bytecode_size == 0 {
            return Err("max_bytecode_size must be > 0".into());
        }
        if self.max_bytecode_size > Self::ABSOLUTE_MAX_BYTECODE_SIZE {
            return Err(format!(
                "max_bytecode_size must be <= {} (got {})",
                Self::ABSOLUTE_MAX_BYTECODE_SIZE,
                self.max_bytecode_size
            ));
        }
        if self.scam_patterns.len() > Self::MAX_SCAM_PATTERNS {
            return Err(format!(
                "scam_patterns length must be <= {} (got {})",
                Self::MAX_SCAM_PATTERNS,
                self.scam_patterns.len()
            ));
        }
        for (i, p) in self.scam_patterns.iter().enumerate() {
            if p.is_empty() {
                return Err(format!("scam_patterns[{i}] must be non-empty"));
            }
            if p.len() > Self::MAX_SCAM_PATTERN_LEN {
                return Err(format!(
                    "scam_patterns[{i}] length must be <= {} (got {})",
                    Self::MAX_SCAM_PATTERN_LEN,
                    p.len()
                ));
            }
        }
        Ok(())
    }

    pub fn with_blocklist(mut self, hashes: Vec<[u8; 32]>) -> Self {
        self.blocklist = hashes;
        self
    }

    pub fn with_scam_patterns(mut self, patterns: Vec<Vec<u8>>) -> Self {
        self.scam_patterns = patterns;
        self
    }

    pub fn with_always_review_categories(
        mut self,
        categories: impl IntoIterator<Item = String>,
    ) -> Self {
        self.always_review_categories = categories.into_iter().collect();
        self
    }

    /// Set the content blocklist (forbidden terms for asset name/symbol). Replaces existing.
    pub fn with_content_blocklist(mut self, terms: impl IntoIterator<Item = String>) -> Self {
        self.content_blocklist = terms.into_iter().filter(|s| !s.is_empty()).collect();
        self
    }

    pub fn add_blocklist_entry(&mut self, hash: [u8; 32]) {
        if !self.blocklist.iter().any(|h| h == &hash) {
            self.blocklist.push(hash);
        }
    }

    pub fn add_scam_pattern(&mut self, pattern: Vec<u8>) {
        if !pattern.is_empty() && !self.scam_patterns.iter().any(|p| p == &pattern) {
            self.scam_patterns.push(pattern);
        }
    }

    pub fn add_always_review_category(&mut self, category: impl Into<String>) {
        self.always_review_categories
            .insert(category.into().to_lowercase());
    }

    /// Add a forbidden term to the content blocklist (governance-mutable). Case-insensitive.
    pub fn add_forbidden_content(&mut self, term: impl Into<String>) {
        let t = term.into().trim().to_string();
        if !t.is_empty()
            && !self
                .content_blocklist
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&t))
        {
            self.content_blocklist.push(t);
        }
    }

    /// Remove a term from the content blocklist. Returns true if removed.
    pub fn remove_forbidden_content(&mut self, term: &str) -> bool {
        let lower = term.trim().to_lowercase();
        if let Some(pos) = self
            .content_blocklist
            .iter()
            .position(|s| s.to_lowercase() == lower)
        {
            self.content_blocklist.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn max_bytecode_size(&self) -> usize {
        self.max_bytecode_size
    }

    pub fn blocklist(&self) -> &[[u8; 32]] {
        &self.blocklist
    }

    pub fn scam_patterns(&self) -> &[Vec<u8>] {
        &self.scam_patterns
    }

    pub fn always_review_categories(&self) -> &std::collections::HashSet<String> {
        &self.always_review_categories
    }

    pub fn content_blocklist(&self) -> &[String] {
        &self.content_blocklist
    }
}

pub mod pool;
pub mod pool_config;

pub use pool_config::{
    qa_pool_config_from_json, QaPoolExpiryPolicy, QaPoolGovernanceConfig, QaQuorumDecision,
    QaVoterIneligible, CANONICAL_REVIEW_WINDOW_BLOCKS, CANONICAL_V2_MIN_VOTER_STAKE,
    GOVERNANCE_QA_POOL_CONFIG_KEY,
};

/// Governance target key for updating the QA rule registry. When a governance proposal is executed
/// with this key, the node (or operator) should replace the in-memory RuleRegistry with the
/// deserialized value. Value format: JSON-serialized RuleRegistry (see [RuleRegistry] and serde).
pub const GOVERNANCE_QA_REGISTRY_KEY: &str = "qa_registry";

/// Load a [RuleRegistry] from JSON bytes (e.g. governance proposal target_value).
/// Use this when applying an executed governance proposal to update QA rules.
pub fn rule_registry_from_json(bytes: &[u8]) -> Result<RuleRegistry, serde_json::Error> {
    serde_json::from_slice(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use boing_primitives::CONTRACT_DEPLOY_INIT_CODE_MARKER;

    #[test]
    fn reject_init_marker_without_body() {
        let r = check_contract_deploy(
            &[CONTRACT_DEPLOY_INIT_CODE_MARKER],
            None,
            None,
            DEFAULT_MAX_BYTECODE_SIZE,
        );
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::MALFORMED_BYTECODE)
        );
    }

    #[test]
    fn allow_init_marker_with_valid_body() {
        let mut b = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
        b.push(0x00); // STOP-only init → empty runtime
        let r = check_contract_deploy(&b, None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn reject_empty_bytecode() {
        let r = check_contract_deploy(&[], None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Reject(_)));
    }

    #[test]
    fn reject_over_size() {
        let big = vec![0u8; DEFAULT_MAX_BYTECODE_SIZE + 1];
        let r = check_contract_deploy(&big, None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Reject(_)));
    }

    #[test]
    fn allow_small_bytecode() {
        let r = check_contract_deploy(&[0x00], None, None, DEFAULT_MAX_BYTECODE_SIZE); // STOP
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn reject_invalid_opcode() {
        let r = check_contract_deploy(&[0xff], None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::INVALID_OPCODE));
    }

    #[test]
    fn reject_truncated_push() {
        // PUSH2 needs 2 bytes of immediate; we only have 1
        let r = check_contract_deploy(&[0x61, 0x00], None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::MALFORMED_BYTECODE)
        );
    }

    #[test]
    fn allow_valid_push() {
        // PUSH1 0x00
        let r = check_contract_deploy(&[0x60, 0x00], None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn allow_valid_purpose() {
        let r = check_contract_deploy(&[0x00], Some("meme"), None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn reject_invalid_purpose() {
        let r = check_contract_deploy(&[0x00], Some("scam"), None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::PURPOSE_DECLARATION_INVALID)
        );
    }

    #[test]
    fn allow_missing_purpose() {
        let r = check_contract_deploy(&[0x00], None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn full_check_scam_pattern_reject() {
        // Pattern must be valid bytecode (opcodes or PUSH immediates)
        let pattern = vec![0x00, 0x01, 0x00]; // STOP, ADD, STOP
        let bytecode = vec![0x00, 0x00, 0x01, 0x00, 0x00]; // contains pattern
        let reg = RuleRegistry::new().with_scam_patterns(vec![pattern]);
        let r = check_contract_deploy_full(&bytecode, None, None, &reg);
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::SCAM_PATTERN_MATCH)
        );
    }

    #[test]
    fn full_check_always_review_unsure() {
        // Use a valid category that is in always-review list
        let reg = RuleRegistry::new().with_always_review_categories(vec!["token".to_string()]);
        let r = check_contract_deploy_full(&[0x00], Some("token"), None, &reg);
        assert!(matches!(r, QaResult::Unsure));
    }

    #[test]
    fn full_check_soft_rule_other_minimal_unsure() {
        let reg = RuleRegistry::new();
        let r = check_contract_deploy_full(&[0x00], Some("other"), Some(&[0u8; 2]), &reg);
        assert!(matches!(r, QaResult::Unsure));
    }

    #[test]
    fn full_check_other_with_description_allow() {
        let reg = RuleRegistry::new();
        let r = check_contract_deploy_full(&[0x00], Some("other"), Some(&[1u8; 8]), &reg);
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn full_check_metadata_too_long_reject() {
        let reg = RuleRegistry::new();
        let long_name = "a".repeat(MAX_ASSET_NAME_LEN + 1);
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            None,
            None,
            Some(&long_name),
            None,
            &reg,
        );
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::METADATA_TOO_LONG)
        );
    }

    #[test]
    fn full_check_content_policy_reject() {
        let reg = RuleRegistry::new().with_content_blocklist(vec!["forbidden_term".to_string()]);
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            Some("token"),
            None,
            Some("My forbidden_term asset"),
            None,
            &reg,
        );
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::CONTENT_POLICY_VIOLATION)
        );
    }

    #[test]
    fn full_check_content_policy_allow_when_no_match() {
        let reg = RuleRegistry::new().with_content_blocklist(vec!["forbidden".to_string()]);
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            Some("token"),
            None,
            Some("Clean Asset Name"),
            Some("SYM"),
            &reg,
        );
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn content_policy_allows_classic_without_ass_substring_false_positive() {
        let reg = RuleRegistry::new().with_content_blocklist(vec!["ass".to_string()]);
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            Some("token"),
            None,
            Some("Classic Token"),
            Some("CLASS"),
            &reg,
        );
        assert!(matches!(r, QaResult::Allow));
    }

    #[test]
    fn content_policy_rejects_shitcoin_embedded_shit() {
        let reg = RuleRegistry::new().with_content_blocklist(vec!["shit".to_string()]);
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            Some("token"),
            None,
            Some("ShitCoin"),
            None,
            &reg,
        );
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::CONTENT_POLICY_VIOLATION)
        );
    }

    #[test]
    fn rule_registry_validate_bounds() {
        RuleRegistry::new().validate().unwrap();
        assert!(RuleRegistry::new()
            .with_max_bytecode_size(0)
            .validate()
            .is_err());
        let too_many = vec![vec![0x01u8]; RuleRegistry::MAX_SCAM_PATTERNS + 1];
        assert!(RuleRegistry::new()
            .with_scam_patterns(too_many)
            .validate()
            .is_err());
        let too_long = vec![vec![0xabu8; RuleRegistry::MAX_SCAM_PATTERN_LEN + 1]];
        assert!(RuleRegistry::new()
            .with_scam_patterns(too_long)
            .validate()
            .is_err());
    }

    #[test]
    fn content_policy_rejects_cyrillic_lookalike_shit() {
        let reg = RuleRegistry::new().with_content_blocklist(vec!["shit".to_string()]);
        // Cyrillic "ѕһіт" style mix: use Cyrillic а→ but for "shit" use с/һ/і/т approximations:
        // с (U+0441), h Latin, і (U+0456), t Latin → still folds partial; use full: "ѕһіт" hard.
        // Simpler: "ѕhit" with Cyrillic ѕ (looks like s).
        let r = check_contract_deploy_full_with_metadata(
            &[0x00],
            Some("token"),
            None,
            Some("ЅhitCoin"), // Cyrillic capital Ѕ
            None,
            &reg,
        );
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::CONTENT_POLICY_VIOLATION),
            "got {r:?}"
        );
    }

    #[test]
    fn native_value_opcodes_roundtrip_in_json() {
        let reg = RuleRegistry::new().with_native_value_opcodes(true);
        let json = serde_json::to_string(&reg).unwrap();
        let back: RuleRegistry = serde_json::from_str(&json).unwrap();
        assert!(back.native_value_opcodes());
        let bare: RuleRegistry = serde_json::from_str(r#"{"max_bytecode_size":8192,"blocklist":[],"scam_patterns":[],"always_review_categories":[],"content_blocklist":[]}"#).unwrap();
        assert!(!bare.native_value_opcodes());
    }

    // --- QA gate audit (Oct 2026): bypass / boundary / determinism coverage ---

    #[test]
    fn init_marker_body_is_opcode_checked() {
        // Invalid opcode hidden behind the init-code marker must still be rejected.
        let b = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER, 0x00, 0xff];
        let r = check_contract_deploy(&b, None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::INVALID_OPCODE));
        // Truncated PUSH inside init body.
        let b = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER, 0x61, 0x01];
        let r = check_contract_deploy(&b, None, None, DEFAULT_MAX_BYTECODE_SIZE);
        assert!(
            matches!(r, QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::MALFORMED_BYTECODE)
        );
    }

    #[test]
    fn size_limit_boundary_counts_marker() {
        let max = 64;
        let exact = vec![0u8; max];
        assert_eq!(
            check_contract_deploy(&exact, None, None, max),
            QaResult::Allow
        );
        // Marker byte counts toward the limit.
        let mut with_marker = vec![CONTRACT_DEPLOY_INIT_CODE_MARKER];
        with_marker.extend(vec![0u8; max]);
        assert!(matches!(
            check_contract_deploy(&with_marker, None, None, max),
            QaResult::Reject(ref rej) if rej.rule_id.0 == RuleId::MAX_BYTECODE_SIZE
        ));
    }

    #[test]
    fn push_immediate_bytes_are_not_decoded_as_opcodes() {
        // PUSH2 0xffff then STOP: 0xff inside the immediate is data, not an opcode.
        let b = vec![0x61, 0xff, 0xff, 0x00];
        assert_eq!(
            check_contract_deploy(&b, None, None, DEFAULT_MAX_BYTECODE_SIZE),
            QaResult::Allow
        );
    }

    #[test]
    fn gated_opcodes_follow_registry_flags() {
        let reg = RuleRegistry::new();
        for op in NATIVE_VALUE_OPCODES {
            assert!(matches!(
                check_contract_deploy_full(&[op], None, None, &reg),
                QaResult::Reject(_)
            ));
            let on = reg.clone().with_native_value_opcodes(true);
            assert_eq!(
                check_contract_deploy_full(&[op], None, None, &on),
                QaResult::Allow
            );
        }
        assert!(matches!(
            check_contract_deploy_full(&[BLAKE3_OPCODE], None, None, &reg),
            QaResult::Reject(_)
        ));
        let on = reg.with_blake3_opcodes(true);
        assert_eq!(
            check_contract_deploy_full(&[BLAKE3_OPCODE], None, None, &on),
            QaResult::Allow
        );
    }

    #[test]
    fn every_byte_value_is_classified_deterministically() {
        // Each single-byte program yields the same verdict on repeated runs and from a
        // JSON-roundtripped registry (what a second node would load).
        let reg = RuleRegistry::new()
            .with_scam_patterns(vec![vec![0x55, 0x55]])
            .with_always_review_categories(vec!["meme".into()]);
        let back: RuleRegistry =
            serde_json::from_str(&serde_json::to_string(&reg).unwrap()).unwrap();
        for b in 0u8..=255 {
            for code in [
                vec![b],
                vec![b, 0x00],
                vec![CONTRACT_DEPLOY_INIT_CODE_MARKER, b],
            ] {
                let a = check_contract_deploy_full(&code, Some("meme"), None, &reg);
                let c = check_contract_deploy_full(&code, Some("meme"), None, &back);
                assert_eq!(a, c, "byte {b:#04x}");
                assert_eq!(
                    a,
                    check_contract_deploy_full(&code, Some("meme"), None, &reg)
                );
            }
        }
    }

    #[test]
    fn doc_urls_have_single_fragment() {
        for id in [
            RuleId::MAX_BYTECODE_SIZE,
            RuleId::INVALID_OPCODE,
            RuleId::MALFORMED_BYTECODE,
            RuleId::BLOCKLIST_MATCH,
            RuleId::SCAM_PATTERN_MATCH,
            RuleId::PURPOSE_DECLARATION_INVALID,
            RuleId::ALWAYS_REVIEW_CATEGORY,
            RuleId::SOFT_RULE_FAILED,
            RuleId::METADATA_TOO_LONG,
            RuleId::CONTENT_POLICY_VIOLATION,
        ] {
            let u = doc_url_for_rule(id).unwrap();
            assert_eq!(u.matches('#').count(), 1, "{u}");
            assert!(u.starts_with(QA_DOC_BASE_URL));
        }
    }

    fn blake3_of(b: &[u8]) -> [u8; 32] {
        *blake3::hash(b).as_bytes()
    }

    #[test]
    fn qa_v2_blocklist_rejects_appended_code() {
        // PUSH1 0x01, STOP: blocklisted. The same code plus a trailing STOP (or any extra
        // instructions) used to pass the exact-hash blocklist.
        let bad = vec![0x60, 0x01, 0x00];
        let reg = RuleRegistry::new().with_blocklist(vec![blake3_of(&bad)]);
        let mut padded = bad.clone();
        padded.extend_from_slice(&[0x00, 0x60, 0x02, 0x00]);
        assert_eq!(
            check_contract_deploy_full(&padded, Some("dapp"), None, &reg),
            QaResult::Allow,
            "v1 rules: exact hash only"
        );
        let v2 = reg.clone().with_qa_v2_rules(true);
        for code in [bad.clone(), padded] {
            match check_contract_deploy_full(&code, Some("dapp"), None, &v2) {
                QaResult::Reject(r) => assert_eq!(r.rule_id.0, RuleId::BLOCKLIST_MATCH),
                other => panic!("expected blocklist reject, got {other:?}"),
            }
        }
    }

    #[test]
    fn qa_v2_blocklist_checks_init_body_and_full_bytecode() {
        let marker = CONTRACT_DEPLOY_INIT_CODE_MARKER;
        let body = vec![0x60, 0x01, 0x00];
        // Blocklisted as a plain contract; deployed behind the init marker with extra code.
        let reg = RuleRegistry::new()
            .with_blocklist(vec![blake3_of(&body)])
            .with_qa_v2_rules(true);
        let mut wrapped = vec![marker];
        wrapped.extend_from_slice(&body);
        wrapped.push(0x00);
        assert!(matches!(
            check_contract_deploy_full(&wrapped, Some("dapp"), None, &reg),
            QaResult::Reject(_)
        ));
        // Blocklisted with its marker; extra code appended.
        let mut full = vec![marker];
        full.extend_from_slice(&body);
        let reg = RuleRegistry::new()
            .with_blocklist(vec![blake3_of(&full)])
            .with_qa_v2_rules(true);
        full.push(0x00);
        assert!(matches!(
            check_contract_deploy_full(&full, Some("dapp"), None, &reg),
            QaResult::Reject(_)
        ));
    }

    #[test]
    fn qa_v2_blocklist_prefix_only_at_instruction_boundaries() {
        // Blocklisted bytes "PUSH2 0xAA" are not an instruction-boundary prefix of
        // "PUSH2 0xAA 0xBB, STOP": they would cut the PUSH immediate.
        let bad = vec![0x61, 0xaa];
        let reg = RuleRegistry::new()
            .with_blocklist(vec![blake3_of(&bad)])
            .with_qa_v2_rules(true);
        let ok = vec![0x61, 0xaa, 0xbb, 0x00];
        assert_eq!(
            check_contract_deploy_full(&ok, Some("dapp"), None, &reg),
            QaResult::Allow
        );
        // Unrelated code is unaffected.
        assert_eq!(
            check_contract_deploy_full(&[0x00], Some("dapp"), None, &reg),
            QaResult::Allow
        );
    }

    #[test]
    fn qa_v2_scam_patterns_ignore_push_data() {
        // Pattern ADD, MUL (0x01 0x02) hidden inside PUSH2 data, then real code.
        let in_data = vec![0x61, 0x01, 0x02, 0x00];
        let as_code = vec![0x01, 0x02, 0x00];
        let reg = RuleRegistry::new().with_scam_patterns(vec![vec![0x01, 0x02]]);
        assert!(
            matches!(
                check_contract_deploy_full(&in_data, Some("dapp"), None, &reg),
                QaResult::Reject(_)
            ),
            "v1 rules match raw bytes, PUSH data included"
        );
        let v2 = reg.with_qa_v2_rules(true);
        assert_eq!(
            check_contract_deploy_full(&in_data, Some("dapp"), None, &v2),
            QaResult::Allow
        );
        assert!(matches!(
            check_contract_deploy_full(&as_code, Some("dapp"), None, &v2),
            QaResult::Reject(_)
        ));
    }

    #[test]
    fn qa_v2_flag_never_comes_from_json() {
        let reg = RuleRegistry::new().with_qa_v2_rules(true);
        let json = serde_json::to_string(&reg).unwrap();
        assert!(!json.contains("qa_v2"));
        let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v["qa_v2_rules"] = serde_json::Value::Bool(true);
        let back = rule_registry_from_json(v.to_string().as_bytes()).unwrap();
        assert!(!back.qa_v2_rules());
    }

    #[test]
    fn doc_url_anchors_exist_in_qa_doc() {
        let doc = include_str!("../../../docs/QUALITY-ASSURANCE-NETWORK.md");
        let slugs: Vec<String> = doc
            .lines()
            .filter(|l| l.starts_with('#'))
            .map(|l| {
                l.trim_start_matches('#')
                    .trim()
                    .to_lowercase()
                    .chars()
                    .filter_map(|c| {
                        if c.is_alphanumeric() || c == '-' || c == '_' {
                            Some(c)
                        } else if c == ' ' {
                            Some('-')
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        for id in [
            RuleId::MAX_BYTECODE_SIZE,
            RuleId::PURPOSE_DECLARATION_INVALID,
            RuleId::SOFT_RULE_FAILED,
            RuleId::CONTENT_POLICY_VIOLATION,
            RuleId::SCAM_PATTERN_MATCH,
        ] {
            let u = doc_url_for_rule(id).unwrap();
            let frag = u.split('#').nth(1).unwrap();
            assert!(slugs.iter().any(|s| s == frag), "missing anchor #{frag}");
        }
    }
}
