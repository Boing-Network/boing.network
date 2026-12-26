//! Simple JSON-RPC over HTTP for Boing node.
//!
//! Supports boing_submitTransaction for submitting signed transactions.
//! Optional per-IP rate limiting when RateLimitConfig.requests_per_sec > 0.
//! Optional testnet faucet (boing_faucetRequest) when --faucet-enable.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::body::Bytes;
use axum::extract::Request as IncomingRequest;
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::Method;
use axum::http::Uri;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Request as HttpRequest, StatusCode};
use axum::{
    extract::connect_info::ConnectInfo,
    extract::DefaultBodyLimit,
    extract::Query,
    extract::State,
    middleware::{self, Next},
    response::IntoResponse,
    response::Response,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use tokio::sync::{broadcast, Mutex as TokioMutex, RwLock};
use tower::ServiceBuilder;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{
    MakeRequestUuid, PropagateRequestIdLayer, RequestId, SetRequestIdLayer,
};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::{DefaultOnFailure, DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tower_http::LatencyUnit;
use tracing::info;
use tracing::Level;

use crate::faucet;
use crate::mempool::MempoolError;
use crate::node::{BoingNode, QaPoolVoteResult};
use crate::security::{IpRateLimiter, RateLimitConfig};
use boing_primitives::{
    create2_contract_address, nonce_derived_contract_address, AccessList, Account, AccountId,
    AccountState, ExecutionLog, ExecutionReceipt, Hash, QaPoolVoteKind, SignedIntent,
    SignedTransaction, Transaction, TransactionPayload, MAX_EXECUTION_LOG_TOPICS,
};
use boing_qa::pool::{PoolError, QaPoolVote};
use boing_qa::{
    check_contract_deploy_full_with_metadata, qa_pool_config_from_json, rule_registry_from_json,
    QaPoolExpiryPolicy, QaResult,
};
use boing_tokenomics::{
    network_fee_policy_from_json, NetworkFeePolicy, BLOCK_TIME_SECS, PROTOCOL_TREASURY,
    PROTOCOL_TREASURY_HEX,
};

/// Shared node state for RPC and validator loop.
pub type NodeState = Arc<RwLock<BoingNode>>;

/// Per-account cooldown for faucet (testnet only).
pub type FaucetCooldown = Arc<std::sync::Mutex<HashMap<AccountId, Instant>>>;

/// Serializes `boing_faucetRequest` build+submit so concurrent RPCs do not read the same nonce
/// and collide (duplicate tx id or accidental replacement at the same nonce).
/// Tokio mutex so the guard is not held across `.await` with a `std::sync` guard (would make the handler `!Send`).
pub type FaucetSubmitLock = Arc<TokioMutex<()>>;

/// RPC handler state: node + optional global rate limiter + optional testnet faucet.
#[derive(Clone)]
pub struct RpcState {
    pub node: NodeState,
    /// Per-peer-IP HTTP JSON-RPC rate limiter (issue #61 item 16).
    pub rate_limiter: Option<Arc<IpRateLimiter>>,
    /// When set, enables boing_faucetRequest (testnet only).
    pub faucet_signer: Option<Arc<ed25519_dalek::SigningKey>>,
    pub faucet_cooldown: Option<FaucetCooldown>,
    pub faucet_submit_lock: Option<FaucetSubmitLock>,
    /// Operator methods (`boing_operatorApplyQaPolicy`, `boing_operatorApplyFeePolicy`,
    /// `boing_governancePropose` / `Vote` / `AdvanceCooling` / `AdvanceExecution` / `Execute`,
    /// `boing_resolveSlashAppeal`, **admin-only** `boing_qaPoolVote`) require header
    /// `X-Boing-Operator: <token>`. When `None`, those methods are rejected.
    /// `boing_submitSlashAppeal` accepts the operator token **or** a slashed-validator
    /// Ed25519 signature; without either it is rejected. Public-membership QA votes do
    /// not use this header. Read-only `boing_governanceGetProposal` /
    /// `boing_governanceListProposals` do not require the operator header.
    pub operator_rpc_token: Option<Arc<str>>,
    /// Extra shared secrets that authorize media-blob byte download
    /// (`GET /v1/media/blob?id=…` and optionally `boing_getBlob`). From
    /// **`BOING_BLOB_DOWNLOAD_TOKENS`** (comma-separated).
    pub blob_download_tokens: Arc<Vec<String>>,
    /// When true **and** download auth is configured / ACL active, `boing_getBlob` requires the
    /// same credentials as the HTTP download path. Set explicitly with
    /// `BOING_BLOB_GET_REQUIRE_AUTH=1`, or auto-enabled when download tokens or
    /// `BOING_BLOB_ACL_ACTIVATION_HEIGHT` are configured (`=0`/`false` forces off).
    pub blob_get_require_auth: bool,
    /// Broadcast channel for WebSocket **`/ws`** **newHeads** subscribers (clone per connection).
    pub head_broadcast: Option<broadcast::Sender<serde_json::Value>>,
    /// Concurrent **`GET /ws`** connections (increment on accept, decrement on close). `ws_max_connections == 0` = unlimited.
    pub ws_active: Arc<AtomicUsize>,
    pub ws_max_connections: usize,
    /// **`RateLimitConfig.requests_per_sec`** used to build this router (**0** = HTTP JSON-RPC rate limit off). Exposed in **`boing_health`**.
    pub rate_limit_requests_per_sec: u32,
    /// Cumulative HTTP / JSON-RPC diagnostics (also returned on **`boing_health`**).
    pub rpc_metrics: Arc<RpcHttpMetrics>,
    /// Phase 34.1 partial: single-use download-proof nonce cache (process-local).
    pub blob_download_nonce_cache: Arc<crate::blob_download_nonce_cache::BlobDownloadNonceCache>,
    /// When set (`BOING_ORIGIN_GATE_TOKEN`), all HTTP except Fly health `GET|HEAD /live`
    /// requires matching `X-Boing-Origin-Gate` (companion to Cloudflare Access on the custom hostname).
    pub origin_gate_token: Option<Arc<str>>,
}

/// Monotonic counters for RPC UX / operator dashboards (best-effort; not a billing metric).
#[derive(Default)]
pub struct RpcHttpMetrics {
    pub rate_limited: AtomicU64,
    pub json_parse_errors: AtomicU64,
    pub batch_too_large: AtomicU64,
    pub method_not_found: AtomicU64,
    pub websocket_cap_rejects: AtomicU64,
}

/// Constant-time string comparison for shared secrets. Always scans `max(len(a), len(b))` bytes and
/// folds the length difference into the result, so neither contents nor a length mismatch
/// short-circuit (only the longer length is observable through timing).
pub(crate) fn secret_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let n = a.len().max(b.len());
    let mut diff: usize = a.len() ^ b.len();
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(x ^ y);
    }
    std::hint::black_box(diff) == 0
}

impl RpcState {
    fn operator_authorized(&self, headers: &HeaderMap) -> bool {
        operator_token_matches(self.operator_rpc_token.as_deref(), headers)
    }

    /// True when operator and/or dedicated download tokens are configured.
    fn blob_download_auth_configured(&self) -> bool {
        self.operator_rpc_token.is_some() || !self.blob_download_tokens.is_empty()
    }

    fn presented_blob_download_secrets<'a>(&self, headers: &'a HeaderMap) -> Vec<&'a str> {
        let mut out = Vec::with_capacity(3);
        if let Some(v) = headers
            .get("x-boing-blob-download")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            out.push(v);
        }
        if let Some(v) = headers
            .get("x-boing-operator")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            out.push(v);
        }
        if let Some(v) = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
        {
            let bearer = v
                .strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(t) = bearer {
                out.push(t);
            }
        }
        out
    }

    fn secret_matches_download_auth(&self, presented: &str) -> bool {
        if let Some(op) = &self.operator_rpc_token {
            if secret_eq(presented, op.as_ref()) {
                return true;
            }
        }
        self.blob_download_tokens
            .iter()
            .fold(false, |acc, t| secret_eq(t, presented) | acc)
    }

    /// Break-glass: matching operator / download shared secret.
    fn blob_download_secret_authorized(&self, headers: &HeaderMap) -> bool {
        self.presented_blob_download_secrets(headers)
            .into_iter()
            .any(|s| self.secret_matches_download_auth(s))
    }

    /// Authorize media-blob byte downloads for a specific blob.
    /// - Operator / download shared secrets (break-glass) always allow when configured.
    /// - Publisher / ACL grantee may present a short-lived Ed25519 download proof.
    /// - Open (no auth) only when secrets are unset **and** Phase 34 ACL is not active at tip.
    fn blob_download_authorized_for(
        &self,
        headers: &HeaderMap,
        blob_id: &boing_primitives::BlobId,
        tip: u64,
        store: &crate::media_blob_store::MediaBlobStore,
    ) -> bool {
        if self.blob_download_auth_configured() && self.blob_download_secret_authorized(headers) {
            return true;
        }
        if blob_download_proof_authorized(
            headers,
            blob_id,
            tip,
            store,
            &self.blob_download_nonce_cache,
        ) {
            return true;
        }
        if !self.blob_download_auth_configured()
            && !boing_primitives::phase34_blob_acl_active_at_tip(tip)
        {
            return true;
        }
        false
    }
}

fn parse_hex_header_bytes(headers: &HeaderMap, name: &str, expected_len: usize) -> Option<Vec<u8>> {
    let raw = headers.get(name).and_then(|v| v.to_str().ok())?.trim();
    let hex = raw.strip_prefix("0x").unwrap_or(raw);
    let bytes = hex::decode(hex).ok()?;
    if bytes.len() != expected_len {
        return None;
    }
    Some(bytes)
}

/// Phase 34 signed download proof headers:
/// `X-Boing-Blob-Downloader`, `X-Boing-Blob-Expires`, `X-Boing-Blob-Nonce`, `X-Boing-Blob-Signature`.
/// On success, consumes `(blob_id, nonce)` so the proof cannot be replayed until expiry (M8 / Phase 34.1 partial).
fn blob_download_proof_authorized(
    headers: &HeaderMap,
    blob_id: &boing_primitives::BlobId,
    _tip: u64,
    store: &crate::media_blob_store::MediaBlobStore,
    nonce_cache: &crate::blob_download_nonce_cache::BlobDownloadNonceCache,
) -> bool {
    let Some(downloader_bytes) = parse_hex_header_bytes(headers, "x-boing-blob-downloader", 32)
    else {
        return false;
    };
    let mut downloader = [0u8; 32];
    downloader.copy_from_slice(&downloader_bytes);
    let signer = boing_primitives::AccountId(downloader);

    let expires = headers
        .get("x-boing-blob-expires")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let Some(expires_at_unix) = expires else {
        return false;
    };
    let Some(nonce_bytes) = parse_hex_header_bytes(headers, "x-boing-blob-nonce", 32) else {
        return false;
    };
    let mut nonce = [0u8; 32];
    nonce.copy_from_slice(&nonce_bytes);
    let Some(sig) = parse_hex_header_bytes(headers, "x-boing-blob-signature", 64) else {
        return false;
    };

    let chain_id = crate::network_preset::configured_chain_id()
        .or_else(|| {
            std::env::var("BOING_CHAIN_ID")
                .ok()
                .and_then(|s| s.trim().parse().ok())
        })
        .or_else(boing_primitives::default_signing_chain_id)
        .unwrap_or(6913);

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if !boing_primitives::verify_blob_download_proof(
        &signer,
        chain_id,
        blob_id,
        expires_at_unix,
        &nonce,
        &sig,
        now_unix,
    ) {
        return false;
    }
    if !store.may_download(blob_id, &signer) {
        return false;
    }
    // Consume only after ACL/publisher check so rejected signers cannot burn a valid nonce.
    nonce_cache.try_consume(blob_id, &nonce, expires_at_unix, now_unix)
}

fn parse_blob_download_tokens_env() -> Arc<Vec<String>> {
    let raw = std::env::var("BOING_BLOB_DOWNLOAD_TOKENS").unwrap_or_default();
    let tokens: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    Arc::new(tokens)
}

/// Resolve `boing_getBlob` auth gate.
///
/// - Explicit `1`/`true`/`yes` → on
/// - Explicit `0`/`false`/`no` → off (keeps NFT/SDK meta public even if download secrets exist)
/// - Unset → on when `BOING_BLOB_DOWNLOAD_TOKENS` is non-empty **or**
///   `BOING_BLOB_ACL_ACTIVATION_HEIGHT` is set (aligns JSON-RPC with private HTTP downloads)
fn blob_get_require_auth_resolved(blob_download_tokens: &[String]) -> bool {
    match std::env::var("BOING_BLOB_GET_REQUIRE_AUTH")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some("1") | Some("true") | Some("TRUE") | Some("yes") | Some("YES") => true,
        Some("0") | Some("false") | Some("FALSE") | Some("no") | Some("NO") => false,
        _ => {
            !blob_download_tokens.is_empty()
                || boing_primitives::phase34_blob_acl_activation_height().is_some()
        }
    }
}

#[derive(Debug, Deserialize)]
struct MediaBlobDownloadQuery {
    /// Blob id: `0x…` / hex / `boing://blob/0x…`
    id: Option<String>,
}

/// **`GET /v1/media/blob?id=<blobId>`** — raw media bytes (bypasses JSON-RPC hex inflation).
/// Auth: operator/download shared secrets (break-glass), or Phase 34 publisher/grantee
/// Ed25519 download proof headers. When `BOING_BLOB_ACL_ACTIVATION_HEIGHT` is reached,
/// download is private-by-default (proof or operator secret required).
async fn http_media_blob_download(
    State(state): State<RpcState>,
    connect: Option<ConnectInfo<SocketAddr>>,
    Query(query): Query<MediaBlobDownloadQuery>,
    headers: HeaderMap,
) -> Response {
    // Same per-IP budget as JSON-RPC: a download is at least as expensive as a call.
    if let Some(ref limiter) = state.rate_limiter {
        let ip = client_ip_from_headers_or_connect(&headers, connect.as_ref());
        if !limiter.check(ip) {
            state
                .rpc_metrics
                .rate_limited
                .fetch_add(1, Ordering::Relaxed);
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [
                    (CONTENT_TYPE, "application/json"),
                    (axum::http::header::RETRY_AFTER, "1"),
                ],
                r#"{"error":"rate limit exceeded"}"#,
            )
                .into_response();
        }
    }
    let Some(raw_id) = query.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            [(CONTENT_TYPE, "application/json")],
            r#"{"error":"missing id query parameter","hint":"GET /v1/media/blob?id=0x…"}"#,
        )
            .into_response();
    };

    let Some(id) = boing_primitives::parse_media_blob_id(raw_id) else {
        return (
            StatusCode::BAD_REQUEST,
            [(CONTENT_TYPE, "application/json")],
            r#"{"error":"invalid blob id"}"#,
        )
            .into_response();
    };

    // Auth and lookups under the node lock; the (up to 16 MiB) file read happens after it is
    // released, so slow or many downloads can't hold off block import / production.
    let (meta, path) = {
        let n = state.node.read().await;
        let tip = n.chain.height();
        let Some(store) = n.media_blob_store() else {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(CONTENT_TYPE, "application/json")],
                r#"{"error":"media blob store unavailable (no data dir)"}"#,
            )
                .into_response();
        };

        if !state.blob_download_authorized_for(&headers, &id, tip, store) {
            return (
                StatusCode::UNAUTHORIZED,
                [(CONTENT_TYPE, "application/json")],
                r#"{"error":"blob download authentication required","hint":"operator/download token, or Phase 34 proof headers X-Boing-Blob-Downloader / Expires / Nonce / Signature (publisher or ACL grantee)"}"#,
            )
                .into_response();
        }
        (store.get_meta(&id), store.data_path(&id))
    };

    let data = match tokio::fs::read(&path).await {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (
                StatusCode::NOT_FOUND,
                [(CONTENT_TYPE, "application/json")],
                r#"{"error":"blob not found"}"#,
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(CONTENT_TYPE, "application/json")],
                format!(r#"{{"error":"failed to read blob: {}"}}"#, e),
            )
                .into_response();
        }
    };

    let content_type = meta
        .as_ref()
        .map(|m| m.content_type.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("application/octet-stream");
    let id_hex = format!("0x{}", hex::encode(id));
    let filename = format!("boing-blob-{}.bin", &id_hex[2..10]);
    let disposition = format!("attachment; filename=\"{filename}\"");

    let mut res = Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(CONTENT_DISPOSITION, disposition)
        // The content type is publisher-chosen: never let a browser sniff or run it on this origin.
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "sandbox; default-src 'none'")
        .header("x-boing-blob-id", id_hex)
        .header("x-boing-blob-size", data.len().to_string());
    if let Some(m) = &meta {
        res = res.header(
            "x-boing-blob-publisher",
            format!("0x{}", hex::encode(m.publisher)),
        );
    }
    res.body(Body::from(data))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `boing_getBlob` with the blob file read (and hex-encoded) outside the node lock: a 16 MiB blob is
/// a 32 MiB JSON string, and holding the read lock for that would stall block import.
async fn get_blob_off_node_lock(
    node: &Arc<RwLock<BoingNode>>,
    params: &serde_json::Value,
) -> Result<serde_json::Value, (i32, String)> {
    let id = crate::media_blobs_rpc::parse_id_param(params)?;
    let (meta, path) = {
        let n = node.read().await;
        let store = n
            .media_blob_store()
            .ok_or((-32000, "media blob store unavailable (no data dir)".into()))?;
        (store.get_meta(&id), store.data_path(&id))
    };
    let Some(meta) = meta else {
        return Ok(serde_json::Value::Null);
    };
    let data = match tokio::fs::read(&path).await {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(serde_json::Value::Null),
        Err(e) => return Err((-32000, e.to_string())),
    };
    tokio::task::spawn_blocking(move || crate::media_blobs_rpc::get_blob_json(&meta, &data))
        .await
        .map_err(|e| (-32000, e.to_string()))
}

/// Fails closed: with no configured token every operator call is rejected.
/// The header is compared with [`secret_eq`] (constant time).
fn operator_token_matches(expected: Option<&str>, headers: &HeaderMap) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    headers
        .get("x-boing-operator")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| secret_eq(v, expected))
}

/// Optional companion gate for naked `*.fly.dev` HTTP (pairs with Cloudflare Access on a custom hostname).
/// Read once at router build; unset = gate off (default).
fn parse_origin_gate_token_env() -> Option<Arc<str>> {
    std::env::var("BOING_ORIGIN_GATE_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(Arc::<str>::from)
}

fn origin_gate_path_exempt(method: &Method, path: &str) -> bool {
    // Fly `http_service.checks` probe GET /live without operator headers; keep them working when the
    // gate is on. JSON-RPC and other surfaces still require `X-Boing-Origin-Gate`.
    matches!(*method, Method::GET | Method::HEAD) && (path == "/live" || path == "/live.json")
}

fn origin_gate_authorized(expected: &str, headers: &HeaderMap) -> bool {
    headers
        .get("x-boing-origin-gate")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| secret_eq(v, expected))
}

async fn require_origin_gate(
    State(state): State<RpcState>,
    req: IncomingRequest,
    next: Next,
) -> Response {
    let Some(expected) = state.origin_gate_token.as_deref() else {
        return next.run(req).await;
    };
    if origin_gate_path_exempt(req.method(), req.uri().path()) {
        return next.run(req).await;
    }
    if origin_gate_authorized(expected, req.headers()) {
        return next.run(req).await;
    }
    let body = serde_json::json!({
        "error": "origin_gate",
        "message": "Unauthorized: set X-Boing-Origin-Gate to match BOING_ORIGIN_GATE_TOKEN (public clients must use https://testnet-rpc.boing.network/).",
    });
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

/// Domain-separated message for local-mirror `boing_submitSlashAppeal` without operator token.
fn slash_appeal_submit_message(slash_id: u64, evidence: &[u8]) -> [u8; 32] {
    let mut ev = boing_primitives::hasher();
    ev.update(evidence);
    let ev_hash = ev.finalize();
    let mut h = boing_primitives::hasher();
    h.update(b"BOING_SLASH_APPEAL_SUBMIT_V1");
    h.update(&slash_id.to_le_bytes());
    h.update(ev_hash.as_bytes());
    *h.finalize().as_bytes()
}

fn verify_slash_appeal_submit_sig(
    validator: &[u8; 32],
    slash_id: u64,
    evidence: &[u8],
    sig_hex: &str,
) -> bool {
    use ed25519_dalek::{Signature, VerifyingKey};
    let Ok(sig_bytes) = hex::decode(sig_hex.trim().trim_start_matches("0x")) else {
        return false;
    };
    let Ok(sig_arr) = <[u8; 64]>::try_from(sig_bytes.as_slice()) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(validator) else {
        return false;
    };
    let msg = slash_appeal_submit_message(slash_id, evidence);
    vk.verify_strict(&msg, &Signature::from_bytes(&sig_arr))
        .is_ok()
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<serde_json::Value>,
    method: String,
    params: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
    /// Optional HTTP-level hint for operators (e.g. rate limit + **`x-request-id`** correlation).
    #[serde(skip_serializing_if = "Option::is_none")]
    boing_http: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<serde_json::Value>,
}

pub(crate) fn decode_signed_intent(input: &str) -> Result<SignedIntent, String> {
    use crate::intent_pool::MAX_SIGNED_INTENT_BYTES;
    use bincode::Options;

    let hex = input.strip_prefix("0x").unwrap_or(input);
    if hex.len() > MAX_SIGNED_INTENT_BYTES * 2 {
        return Err("Signed intent exceeds size limit".into());
    }
    let bytes = hex::decode(hex).map_err(|e| format!("Invalid hex: {e}"))?;
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_SIGNED_INTENT_BYTES as u64)
        .reject_trailing_bytes()
        .deserialize(&bytes)
        .map_err(|e| format!("Invalid intent: {e}"))
}

fn rpc_error(id: Option<serde_json::Value>, code: i32, message: String) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message,
            data: None,
        }),
        boing_http: None,
    }
}

fn rpc_error_with_data(
    id: Option<serde_json::Value>,
    code: i32,
    message: String,
    data: serde_json::Value,
) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message,
            data: Some(data),
        }),
        boing_http: None,
    }
}

fn rpc_ok(id: Option<serde_json::Value>, result: serde_json::Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: Some(result),
        error: None,
        boing_http: None,
    }
}

/// Emit a structured **warn** when the JSON-RPC body carries an `error` object (semantic fields for operators).
fn respond_jsonrpc(
    method: &str,
    status: StatusCode,
    body: JsonRpcResponse,
) -> (StatusCode, Json<JsonRpcResponse>) {
    if let Some(ref err) = body.error {
        boing_telemetry::jsonrpc_error_response(
            method,
            &body.id,
            err.code,
            &err.message,
            err.data.is_some(),
            status.as_u16(),
        );
    }
    (status, Json(body))
}

/// HTTP **429** JSON-RPC error with **`Retry-After: 1`** (quota is per-second).
fn respond_jsonrpc_rate_limited(
    method: &str,
    mut body: JsonRpcResponse,
    request_id: Option<&str>,
) -> Response {
    if let Some(ref err) = body.error {
        boing_telemetry::jsonrpc_error_response(
            method,
            &body.id,
            err.code,
            &err.message,
            err.data.is_some(),
            StatusCode::TOO_MANY_REQUESTS.as_u16(),
        );
    }
    let rid = request_id.map(str::to_string).filter(|s| !s.is_empty());
    body.boing_http = Some(serde_json::json!({
        "code": "rate_limited",
        "message": "HTTP JSON-RPC global rate limit exceeded; honor Retry-After and see boing_health.rpc_surface.http_rate_limit_requests_per_sec.",
        "request_id": rid,
    }));
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(
            HeaderName::from_static("retry-after"),
            HeaderValue::from_static("1"),
        )],
        Json(body),
    )
        .into_response()
}

/// **`GET /`** — browsers and `curl` without `-X POST` hit this; point them at JSON-RPC.
async fn http_root_get() -> impl IntoResponse {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(
            HeaderName::from_static("allow"),
            HeaderValue::from_static("GET, HEAD, POST, OPTIONS"),
        )],
        concat!(
            "Boing JSON-RPC: use POST / with Content-Type: application/json (JSON-RPC 2.0).\n",
            "Discovery: GET /openapi.json, GET /.well-known/boing-rpc.\n",
            "Probes: GET /live, GET /ready (JSON: /live.json, /ready.json, or Accept: application/json).\n",
            "WebSocket: GET /ws (newHeads).\n",
            "Media blob download: GET /v1/media/blob?id=<blobId> (auth when download/operator tokens are set).\n",
            "See boing_getNetworkInfo.developer and docs/RPC-API-SPEC.md\n",
        ),
    )
}

/// **`HEAD /`** — same constraints as **`GET /`** (no body); for cheap proxy checks.
async fn http_head_root() -> impl IntoResponse {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(
            HeaderName::from_static("allow"),
            HeaderValue::from_static("GET, HEAD, POST, OPTIONS"),
        )],
    )
}

/// **`OPTIONS /`** — CORS preflight and `Allow` discovery (`curl -X OPTIONS`).
async fn http_options_root() -> impl IntoResponse {
    (
        StatusCode::NO_CONTENT,
        [(
            HeaderName::from_static("allow"),
            HeaderValue::from_static("GET, HEAD, POST, OPTIONS"),
        )],
    )
}

/// Declared gas limit a wallet should sign for a VM tx that used `gas_used` in simulation: 25% plus
/// 10k gas of headroom, never above what the network allows for the payload. `None` for txs that
/// do not run the VM (they must declare no limit).
pub fn suggested_gas_limit(
    payload: &TransactionPayload,
    gas_used: u64,
    call_gas_limit: u64,
) -> Option<u64> {
    let max = boing_execution::max_vm_gas_with(payload, call_gas_limit)?;
    Some(
        gas_used
            .saturating_add(gas_used / 4)
            .saturating_add(10_000)
            .min(max)
            .max(gas_used),
    )
}

fn execution_logs_to_json(logs: &[ExecutionLog]) -> serde_json::Value {
    serde_json::Value::Array(
        logs.iter()
            .map(|log| {
                serde_json::json!({
                    "topics": log
                        .topics
                        .iter()
                        .map(|t| format!("0x{}", hex::encode(t.as_slice())))
                        .collect::<Vec<_>>(),
                    "data": format!("0x{}", hex::encode(&log.data)),
                })
            })
            .collect(),
    )
}

fn access_list_to_json(al: &AccessList) -> serde_json::Value {
    serde_json::json!({
        "read": al
            .read
            .iter()
            .map(|a| format!("0x{}", hex::encode(a.0)))
            .collect::<Vec<_>>(),
        "write": al
            .write
            .iter()
            .map(|a| format!("0x{}", hex::encode(a.0)))
            .collect::<Vec<_>>(),
    })
}

fn receipt_with_context(
    r: &ExecutionReceipt,
    block: Option<&boing_primitives::Block>,
    head: u64,
) -> serde_json::Value {
    use boing_primitives::TransactionPayload;
    let mut out = execution_receipt_to_json(r);
    let Some(block) = block.filter(|b| b.header.height == r.block_height) else {
        return out;
    };
    let Some(tx) = block
        .transactions
        .get(r.tx_index as usize)
        .filter(|t| t.id() == r.tx_id)
    else {
        return out;
    };
    out["block_hash"] = format!("0x{}", hex::encode(block.hash().0)).into();
    out["block_timestamp"] = block.header.timestamp.into();
    out["sender"] = format!("0x{}", hex::encode(tx.sender.0)).into();
    out["nonce"] = tx.nonce.to_string().into();
    out["finalized"] = (r.block_height <= head).into();
    let call = match &tx.payload {
        TransactionPayload::ContractCallWithValue {
            contract, value, ..
        } => Some((contract, *value)),
        TransactionPayload::ContractCall { contract, .. } => Some((contract, 0)),
        _ => None,
    };
    if let Some((contract, value)) = call {
        out["contract"] = format!("0x{}", hex::encode(contract.0)).into();
        out["attached_value"] = value.to_string().into();
    }
    out
}

#[cfg(test)]
mod game_receipt_tests {
    use super::*;
    use boing_primitives::{AccountId, Transaction, TransactionPayload};
    #[test]
    fn enrich_only_matching_inclusions() {
        let mut b = crate::chain::ChainState::genesis(AccountId([1; 32]));
        b.header.height = 42;
        let tx = Transaction {
            sender: AccountId([2; 32]),
            nonce: u64::MAX,
            payload: TransactionPayload::ContractCallWithValue {
                contract: AccountId([3; 32]),
                value: u128::MAX,
                calldata: vec![],
            },
            access_list: Default::default(),
        };
        let r = ExecutionReceipt::from_tx_outcome(
            &tx,
            42,
            0,
            false,
            123,
            vec![],
            vec![],
            Some("failed".into()),
        );
        b.transactions.push(tx);
        let obj = receipt_with_context(&r, Some(&b), 42);
        assert_eq!(obj["attached_value"], u128::MAX.to_string());
        assert_eq!(obj["nonce"], u64::MAX.to_string());
        assert_eq!(obj["success"], false);
        assert_eq!(obj["finalized"], true);
        assert_eq!(obj["block_hash"], format!("0x{}", hex::encode(b.hash().0)));
        assert_eq!(receipt_with_context(&r, Some(&b), 41)["finalized"], false);
        b.transactions[0].nonce = 5;
        assert_eq!(
            receipt_with_context(&r, Some(&b), 42),
            execution_receipt_to_json(&r)
        );
        assert_eq!(
            receipt_with_context(&r, None, 42),
            execution_receipt_to_json(&r)
        );
    }
}

fn execution_receipt_to_json(r: &ExecutionReceipt) -> serde_json::Value {
    serde_json::json!({
        "tx_id": format!("0x{}", hex::encode(r.tx_id.0)),
        "block_height": r.block_height,
        "tx_index": r.tx_index,
        "success": r.success,
        "gas_used": r.gas_used,
        "return_data": format!("0x{}", hex::encode(&r.return_data)),
        "logs": execution_logs_to_json(&r.logs),
        "error": r.error,
    })
}

fn governance_proposal_json(p: &boing_governance::Proposal) -> serde_json::Value {
    let phase = match p.phase {
        boing_governance::ProposalPhase::Proposal => "proposal",
        boing_governance::ProposalPhase::Cooling => "cooling",
        boing_governance::ProposalPhase::Execution => "execution",
    };
    let secs = |t: std::time::SystemTime| {
        t.duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    };
    let mut approve_w = 0u128;
    let mut reject_w = 0u128;
    for v in p.votes.values() {
        if v.approve {
            approve_w = approve_w.saturating_add(v.weight);
        } else {
            reject_w = reject_w.saturating_add(v.weight);
        }
    }
    serde_json::json!({
        "id": p.id,
        "target_key": p.target_key,
        "target_value_utf8": String::from_utf8_lossy(&p.target_value),
        "phase": phase,
        "proposed_at_unix": secs(p.proposed_at),
        "cooling_ends_at_unix": p.cooling_ends_at.map(secs),
        "execution_ends_at_unix": p.execution_ends_at.map(secs),
        "vote_count": p.votes.len(),
        "approve_weight": approve_w.to_string(),
        "reject_weight": reject_w.to_string(),
        "cast_weight": approve_w.saturating_add(reject_w).to_string(),
    })
}

fn fee_policy_json(p: &NetworkFeePolicy) -> serde_json::Value {
    serde_json::json!({
        "fee_validators_bps": p.fee_validators_bps,
        "fee_treasury_bps": p.fee_treasury_bps,
        "fee_burn_bps": p.fee_burn_bps,
        "extra_fixed_fee": p.extra_fixed_fee.to_string(),
        "transfer_amount_bps": p.transfer_amount_bps,
        "blob_base_fee_per_kib": p.blob_base_fee_per_kib.to_string(),
        "blob_forever_pin_fee_per_kib": p.blob_forever_pin_fee_per_kib.to_string(),
        "execution_gas_fee_bps": p.execution_gas_fee_bps,
        "free_tx_min_balance": p.free_tx_min_balance.to_string(),
        "tip_proposer_bps": p.tip_proposer_bps,
        "tip_treasury_bps": p.tip_treasury_bps,
        "tip_burn_bps": p.tip_burn_bps,
        "execution_gas_waived": p.execution_gas_waived(),
        "micro_fee_execution_gas_bps": boing_tokenomics::MICRO_FEE_EXECUTION_GAS_BPS,
        "optional_priority_tips": true,
        "treasury_account": format!("0x{}", PROTOCOL_TREASURY_HEX),
        "fee_formula": "network_fee = ceil(gas_used * GAS_PRICE / GAS_UNITS_PER_BOING) * execution_gas_fee_bps/10000 + extra_fixed_fee + (transfer_amount * transfer_amount_bps / 10000) + blob fees; priority_tip paid separately (tip_proposer/treasury/burn BPS)",
        "gas_price_base_units": boing_tokenomics::GAS_PRICE_BASE_UNITS.to_string(),
        "fee_formula_base_units": "network_fee = gas_used * gas_price_base_units * execution_gas_fee_bps/10000 + extra_fixed_fee + transfer bps + blob fees; tip not included. Recommended execution_gas_fee_bps=100 (micro: ~0.00021 BOING/transfer). Blob/pin fees stay independent. Applies from native_currency.base_units_from_height.",
        "note": "Product target: always charge a tiny base execution fee (Solana-like) so spam costs money; attach priority_tip for preferred inclusion under congestion. Prefer execution_gas_fee_bps=100 (micro_fee_default). Waiving gas (bps=0) is supported but not recommended. Blob fees are never scaled by execution_gas_fee_bps. Tips default 100% to the proposer (tip_*_bps).",
    })
}

/// Native currency denomination (18 decimals; mainnet plan step 1). `decimals` is the unit of the
/// amounts this node returns *now* (committed state at `head_height`): 0 (whole BOING) before
/// `base_units_from_height`, 18 (base units) from it. Amounts are always decimal strings.
fn native_currency_json(n: &crate::node::BoingNode) -> serde_json::Value {
    let head = n.chain.height();
    let from = n.executor.redenomination_height();
    serde_json::json!({
        "symbol": "BOING",
        "decimals": n.executor.denomination_at(head).decimals(),
        "base_unit_decimals": boing_primitives::BOING_DECIMALS,
        "base_units_per_boing": boing_primitives::BASE_UNITS_PER_BOING.to_string(),
        "base_units_from_height": from,
        "gas_price_base_units": boing_tokenomics::GAS_PRICE_BASE_UNITS.to_string(),
        "note": "Native amounts in RPC responses are decimal strings in ledger units. From base_units_from_height on (and on chains where it is 0) the ledger unit is the base unit, 1 BOING = 10^18; blocks below it carry whole-BOING amounts.",
    })
}

/// Human-readable BOING string for a ledger amount committed at `height`.
fn format_native_at(n: &crate::node::BoingNode, height: u64, amount: u128) -> String {
    match n.executor.denomination_at(height) {
        boing_primitives::Denomination::BaseUnits => boing_primitives::format_boing(amount),
        boing_primitives::Denomination::WholeBoing => amount.to_string(),
    }
}

fn hex_account(a: &boing_primitives::AccountId) -> String {
    format!("0x{}", hex::encode(a.0))
}

/// Expected / produced block shares (scaled by `SHARE_SCALE`) as a decimal string, 3 decimals.
fn share_blocks_str(scaled: u128) -> String {
    let scale = boing_tokenomics::reward_pool::SHARE_SCALE;
    let milli = scaled.saturating_mul(1_000) / scale;
    format!("{}.{:03}", milli / 1_000, milli % 1_000)
}

fn reward_pool_settlement_json(
    n: &crate::node::BoingNode,
    head: u64,
    r: &boing_tokenomics::RewardPoolSettlement,
) -> serde_json::Value {
    serde_json::json!({
        "index": r.index,
        "month": r.month,
        "settled_at": r.settled_at,
        "budget": r.budget.to_string(),
        "budget_boing": format_native_at(n, head, r.budget),
        "paid": r.paid.to_string(),
        "paid_boing": format_native_at(n, head, r.paid),
        "validators_tracked": r.validators_tracked,
        "payouts": r.payouts.iter().map(|p| serde_json::json!({
            "validator": hex_account(&p.validator),
            "amount": p.amount.to_string(),
            "amount_boing": format_native_at(n, head, p.amount),
            "uptime_bps": p.uptime_bps,
        })).collect::<Vec<_>>(),
    })
}

/// `boing_getStakingRewardPool`: pool balance, rule, the month in progress (per-validator uptime
/// and an estimate of what each would receive if the month ended now) and the latest settlement.
fn staking_reward_pool_json(n: &crate::node::BoingNode) -> serde_json::Value {
    use boing_tokenomics::reward_pool as rp;
    let head = n.chain.height();
    let now = n
        .chain
        .get_block_by_height(head)
        .map(|b| b.header.timestamp)
        .unwrap_or(0);
    let pool = rp::staking_reward_pool_account();
    let balance = n.state.get(&pool).map(|s| s.balance).unwrap_or(0);
    let rule = n
        .executor
        .execution_history()
        .and_then(|h| h.reward_pool.as_ref());
    let budget_full = rp::monthly_budget_in(n.executor.denomination_at(head));
    let budget = budget_full.min(balance);
    let st = rp::reward_pool_status(&n.state);
    let estimates = rp::reward_pool_payouts(&st.validators, st.total_blocks, budget);
    let threshold = u128::from(rp::REWARD_POOL_UPTIME_THRESHOLD_BPS);
    let validators: Vec<serde_json::Value> = st
        .validators
        .iter()
        .map(|v| {
            let est = estimates
                .iter()
                .find(|(a, _)| *a == v.validator)
                .map(|(_, x)| *x)
                .unwrap_or(0);
            serde_json::json!({
                "validator": hex_account(&v.validator),
                "produced_blocks": share_blocks_str(v.produced),
                "expected_blocks": share_blocks_str(v.expected),
                "present_blocks": v.present.to_string(),
                "uptime_bps": v.uptime_bps(),
                "qualifies": v.present > 0 && v.uptime_bps() >= threshold,
                "estimated_payout": est.to_string(),
                "estimated_payout_boing": format_native_at(n, head, est),
            })
        })
        .collect();
    let month_start = st
        .started
        .then(|| st.start_time + st.month * rp::REWARD_POOL_MONTH_SECS);
    let count = rp::reward_pool_settlement_count(&n.state);
    let latest = count
        .checked_sub(1)
        .and_then(|i| rp::reward_pool_settlement(&n.state, i))
        .map(|r| reward_pool_settlement_json(n, head, &r));
    serde_json::json!({
        "pool": hex_account(&pool),
        "balance": balance.to_string(),
        "balance_boing": format_native_at(n, head, balance),
        "active_from_height": rule.map(|r| r.from),
        "excluded": rule
            .map(|r| r.excluded.iter().map(hex_account).collect::<Vec<_>>())
            .unwrap_or_default(),
        "rules": {
            "month_secs": rp::REWARD_POOL_MONTH_SECS,
            "monthly_budget": budget_full.to_string(),
            "monthly_budget_boing": format_native_at(n, head, budget_full),
            "uptime_threshold_bps": rp::REWARD_POOL_UPTIME_THRESHOLD_BPS,
            "min_shares": rp::REWARD_POOL_MIN_SHARES as u64,
        },
        "current_month": {
            "started": st.started,
            "start_time": st.started.then_some(st.start_time),
            "month": st.month,
            "month_start_time": month_start,
            "settles_after": month_start.map(|t| t + rp::REWARD_POOL_MONTH_SECS),
            "total_blocks": st.total_blocks.to_string(),
            "budget": budget.to_string(),
            "budget_boing": format_native_at(n, head, budget),
            "validators": validators,
        },
        "settlement_count": count,
        "latest_settlement": latest,
        "as_of_height": head,
        "as_of_timestamp": now,
    })
}

fn parse_hash32_hex(s: &str) -> Result<Hash, String> {
    let bytes = hex::decode(s.trim_start_matches("0x")).map_err(|e| e.to_string())?;
    if bytes.len() != 32 {
        return Err("tx_hash must be 32 bytes".into());
    }
    Hash::from_slice(&bytes).ok_or_else(|| "invalid hash".into())
}

/// JSON for `boing_getBridgeStatus`: activation, claim limits and today's usage at the head block
/// time, escrow balance, and which key signs claims for each counting validator.
fn bridge_status_json(n: &BoingNode) -> serde_json::Value {
    let head = n.chain.height();
    let now = n
        .chain
        .get_block_by_height(head)
        .map(|b| b.header.timestamp)
        .unwrap_or(0);
    let escrow = boing_primitives::bridge_escrow_account();
    let hex_id = |a: &AccountId| format!("0x{}", hex::encode(a.0));
    let chain_id = n.executor.vm().bridge_chain_id();
    let limits = chain_id.map(|c| {
        let caps = boing_primitives::bridge_claim_caps(c);
        let window = boing_primitives::bridge_claim_window(now);
        let claimed = boing_primitives::u128_from_storage_word(&n.state.get_contract_storage(
            &escrow,
            &boing_primitives::bridge_claim_window_total_key(window),
        ));
        serde_json::json!({
            "per_claim": caps.per_claim.to_string(),
            "per_day": caps.per_day.to_string(),
            "window_secs": boing_primitives::BRIDGE_CLAIM_WINDOW_SECS,
            "window": window,
            "claimed_in_window": claimed.to_string(),
            "remaining_in_window": caps.per_day.saturating_sub(claimed).to_string(),
        })
    });
    let counting = boing_execution::bridge_counting_validators(
        &n.state,
        n.consensus.validators(),
        head.saturating_add(1),
    );
    let attestors: Vec<serde_json::Value> = counting
        .iter()
        .map(|v| {
            let a = boing_execution::bridge_attestor_of(&n.state, v);
            serde_json::json!({
                "validator": hex_id(v),
                "attestor": hex_id(&a),
                "registered": a != *v,
            })
        })
        .collect();
    serde_json::json!({
        "active_from_height": n.bridge_activation_height(),
        "as_of_height": head,
        "as_of_timestamp": now,
        "boing_chain_id": chain_id,
        "paired_base_chain_id": chain_id.map(boing_primitives::bridge_paired_base_chain_id),
        "escrow": hex_id(&escrow),
        "escrow_balance": n.state.get(&escrow).map(|a| a.balance).unwrap_or(0).to_string(),
        "claim_limits": limits,
        "claim_quorum": {
            "counting": attestors.len(),
            "needed": attestors.len().saturating_mul(2).div_ceil(3),
            "attestors": attestors,
        },
    })
}

/// Most proposals `boing_getMultisig` returns in one response (newest first).
const MULTISIG_RPC_MAX_PROPOSALS: u64 = 256;
/// Most proposal ids `boing_getMultisig` reads per call (newest first). Without it an "open only"
/// query walked every closed proposal of the account while holding the node lock (audit
/// 2026-12-12); owners can create proposals without limit, so the walk was unbounded.
const MULTISIG_RPC_MAX_SCANNED: u64 = 4_096;

/// JSON for `boing_getMultisig`: config, owners, balance and proposals (newest first; open only
/// unless `include_closed`). `multisig` is `null` when the account is not a multisig.
fn multisig_json(n: &BoingNode, ms: &AccountId, include_closed: bool) -> serde_json::Value {
    let head = n.chain.height();
    let now = n
        .chain
        .get_block_by_height(head)
        .map(|b| b.header.timestamp)
        .unwrap_or(0);
    let active_from = n.executor.vm().multisig_from();
    let hex_id = |a: &AccountId| format!("0x{}", hex::encode(a.0));
    let Some(m) = boing_execution::read_multisig(&n.state, ms) else {
        return serde_json::json!({
            "multisig": null,
            "as_of_height": head,
            "as_of_timestamp": now,
            "active_from_height": active_from,
        });
    };
    let last_id = boing_primitives::u64_from_storage_word(
        &n.state
            .get_contract_storage(ms, &boing_primitives::multisig_last_proposal_key()),
    );
    let mut proposals = Vec::new();
    let mut id = last_id;
    let scan_floor = last_id.saturating_sub(MULTISIG_RPC_MAX_SCANNED);
    while id >= 1 && id > scan_floor && (proposals.len() as u64) < MULTISIG_RPC_MAX_PROPOSALS {
        if let Some(p) = boing_execution::read_multisig_proposal(&n.state, ms, id) {
            let stale = p.meta.epoch != m.config.epoch;
            let expired = now >= p.meta.expires_at;
            let status = if p.meta.executed {
                "executed"
            } else if stale {
                "voided"
            } else if expired {
                "expired"
            } else {
                "open"
            };
            if include_closed || status == "open" {
                // A voided proposal's approval bits index the owners it was made under, not the
                // current ones (multisig re-audit 2026-12-13), so name nobody for it.
                let approved_by: Vec<String> = if stale {
                    Vec::new()
                } else {
                    m.owners
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| p.meta.approvals & (1u16 << i) != 0)
                        .map(|(_, o)| hex_id(o))
                        .collect()
                };
                let action = match &p.action {
                    boing_primitives::MultisigAction::Transfer { to, amount } => {
                        serde_json::json!({
                            "type": "transfer",
                            "to": hex_id(to),
                            "amount": amount.to_string(),
                            "amount_boing": format_native_at(n, head, *amount),
                        })
                    }
                    boing_primitives::MultisigAction::SetOwners { owners, threshold } => {
                        serde_json::json!({
                            "type": "set_owners",
                            "owners": owners.iter().map(hex_id).collect::<Vec<_>>(),
                            "threshold": threshold,
                        })
                    }
                };
                proposals.push(serde_json::json!({
                    "id": p.id,
                    "status": status,
                    "action": action,
                    // Convenience only: a wallet must hash the action it decoded and shows.
                    "action_hash": format!(
                        "0x{}",
                        hex::encode(boing_primitives::multisig_action_hash(&p.action))
                    ),
                    "approvals": p.meta.approvals.count_ones(),
                    "approved_by": approved_by,
                    "expires_at": p.meta.expires_at,
                    "epoch": p.meta.epoch,
                }));
            }
        }
        id -= 1;
    }
    let balance = n.state.get(ms).map(|a| a.balance).unwrap_or(0);
    serde_json::json!({
        "multisig": {
            "account": hex_id(&m.account),
            "threshold": m.config.threshold,
            "owners": m.owners.iter().map(hex_id).collect::<Vec<_>>(),
            "epoch": m.config.epoch,
            "balance": balance.to_string(),
            "balance_boing": format_native_at(n, head, balance),
            "proposal_count": last_id,
            "proposals": proposals,
            "scanned_from_id": scan_floor.saturating_add(1),
        },
        "as_of_height": head,
        "as_of_timestamp": now,
        "active_from_height": active_from,
    })
}

fn parse_account_id_hex(s: &str) -> Result<AccountId, String> {
    let bytes = hex::decode(s.trim_start_matches("0x")).map_err(|e| e.to_string())?;
    if bytes.len() != 32 {
        return Err("account id must be 32 bytes".into());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Ok(AccountId(arr))
}

/// 32-byte zero `AccountId` used as default **`sender`** for `boing_simulateContractCall` when omitted.
fn zero_simulate_sender() -> AccountId {
    AccountId([0u8; 32])
}

/// Max calldata length for **`boing_simulateContractCall`** (DoS bound).
const SIMULATE_CONTRACT_CALL_MAX_CALLDATA_LEN: usize = 256 * 1024;

/// `at_block` only supports committed tip today: **`"latest"`**, **`null`**, or integer **== tip height**.
fn parse_at_block_for_simulate_contract_call(
    v: Option<&serde_json::Value>,
    tip_height: u64,
) -> Result<(), String> {
    match v {
        None => Ok(()),
        Some(serde_json::Value::Null) => Ok(()),
        Some(serde_json::Value::String(s)) if s.eq_ignore_ascii_case("latest") => Ok(()),
        Some(serde_json::Value::Number(n)) => {
            let h = n
                .as_u64()
                .ok_or_else(|| "at_block: height must be a non-negative integer".to_string())?;
            if h != tip_height {
                return Err(format!(
                    "at_block: only \"latest\", null, or current tip height {} is supported (got {})",
                    tip_height, h
                ));
            }
            Ok(())
        }
        Some(_) => {
            Err("at_block: expected null, \"latest\", or current tip height (integer)".to_string())
        }
    }
}

/// Max inclusive block span for `boing_getLogs` (prevents unbounded scans).
const GET_LOGS_MAX_BLOCK_RANGE: u64 = 128;
/// Max log entries returned per `boing_getLogs` call.
const GET_LOGS_MAX_RESULTS: usize = 2048;

/// `boing_*` method names implemented by this binary; returned by `boing_rpcSupportedMethods`.
/// Keep sorted and in sync with `rpc_router` match arms for `boing_*` methods.
const BOING_RPC_SUPPORTED_METHODS: &[&str] = &[
    "boing_chainHeight",
    "boing_checkNames",
    "boing_clientVersion",
    "boing_faucetRequest",
    "boing_faucetValidatorGrant",
    "boing_getAccount",
    "boing_getAccountProof",
    "boing_getBalance",
    "boing_getBlockByHash",
    "boing_getBlockByHeight",
    "boing_getContractCode",
    "boing_getContractStorage",
    "boing_getDexToken",
    "boing_getBlob",
    "boing_getBlobAccess",
    "boing_getBlobDasLightClientBatch",
    "boing_getBlobDasSample",
    "boing_getBlobMeta",
    "boing_listBlobSampleOffers",
    "boing_matchBlobSampleOffer",
    "boing_putBlobSampleOffer",
    "boing_quoteBlobSampleSettle",
    "boing_verifyBlobDasSuccinctProof",
    "boing_getLeaderVrfOutput",
    "boing_listSmtBlobSampleOffers",
    "boing_listBlobSampleServeChallenges",
    "boing_getBlobSampleServeChallenge",
    "boing_getBlobDasSuccinctProofPlan",
    "boing_getLogs",
    "boing_getMediaBlobParams",
    "boing_getNetworkFeePolicy",
    "boing_getNameInfo",
    "boing_getNetworkInfo",
    "boing_getQaRegistry",
    "boing_governanceGetProposal",
    "boing_governanceListProposals",
    "boing_getRpcMethodCatalog",
    "boing_getRpcOpenApi",
    "boing_getSyncState",
    "boing_getTokenMetadata",
    "boing_getTransactionReceipt",
    "boing_getValidators",
    "boing_getVestingSchedule",
    "boing_getMultisig",
    "boing_getBridgeStatus",
    "boing_getStakingRewardPool",
    "boing_getStakingRewardPoolSettlement",
    "boing_getAccountTransactions",
    "boing_governanceAdvanceCooling",
    "boing_governanceAdvanceExecution",
    "boing_governanceExecute",
    "boing_governancePropose",
    "boing_governanceVote",
    "boing_health",
    "boing_listDexPools",
    "boing_listDexTokens",
    "boing_listSlashRecords",
    "boing_listTokens",
    "boing_listBlsDualKeys",
    "boing_registerBlsDualKey",
    "boing_verifyBlsAggregate",
    "boing_verifyBlsAggregateResolve",
    "boing_reverifySlashAppealBallots",
    "boing_namesOwnedBy",
    "boing_operatorApplyFeePolicy",
    "boing_operatorApplyQaPolicy",
    "boing_qaCheck",
    "boing_qaPoolConfig",
    "boing_qaPoolList",
    "boing_qaPoolVote",
    "boing_qaStats",
    "boing_registerDappMetrics",
    "boing_resolveName",
    "boing_resolveSlashAppeal",
    "boing_reverseName",
    "boing_rpcSupportedMethods",
    "boing_simulateContractCall",
    "boing_simulateTransaction",
    "boing_submitIntent",
    "boing_submitSlashAppeal",
    "boing_submitTransaction",
    "boing_verifyAccountProof",
];

/// Test-only reference for [`crate::rpc_block_json`] (which now does this inline for block JSON).
/// `serde_json::to_value`, except that integers above `u64::MAX` (u128 amounts) become decimal
/// strings instead of failing. Previously a block holding such an amount (e.g. a failed transfer of
/// 1e30) was returned without `header` / `transactions`.
/// Integers above JavaScript's `Number.MAX_SAFE_INTEGER` (2^53 - 1) are emitted as decimal strings so
/// JS clients never round them (base-unit amounts are routinely ~10^18+).
#[cfg(test)]
pub(crate) fn json_value_lossless<T: serde::Serialize>(v: &T) -> serde_json::Value {
    let Ok(text) = serde_json::to_string(v) else {
        return serde_json::Value::Null;
    };
    serde_json::from_str(&quote_big_json_ints(&text)).unwrap_or(serde_json::Value::Null)
}

#[cfg(test)]
const JS_MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// Wraps bare JSON integers above 2^53 - 1 in quotes (outside strings only).
#[cfg(test)]
fn quote_big_json_ints(text: &str) -> String {
    let b = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(text.len() + 16);
    let (mut i, mut in_str) = (0usize, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
            out.push(b'"');
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let tok = &text[start..i];
            let is_int = i >= b.len() || !matches!(b[i], b'.' | b'e' | b'E');
            if is_int && tok.parse::<u64>().map_or(true, |n| n > JS_MAX_SAFE_INTEGER) {
                out.push(b'"');
                out.extend_from_slice(tok.as_bytes());
                out.push(b'"');
            } else {
                out.extend_from_slice(tok.as_bytes());
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod json_lossless_tests {
    #[test]
    fn big_u128_becomes_string_small_stays_number() {
        #[derive(serde::Serialize)]
        struct T {
            a: u128,
            b: u64,
            s: &'static str,
        }
        let v = super::json_value_lossless(&T {
            a: 10u128.pow(30),
            b: 7,
            s: "é x\\\"99999999999999999999999",
        });
        assert_eq!(v["a"], serde_json::json!("1000000000000000000000000000000"));
        assert_eq!(v["b"], serde_json::json!(7));
        let w = super::json_value_lossless(&T {
            a: 9_007_199_254_740_992,
            b: 9_007_199_254_740_991,
            s: "",
        });
        assert_eq!(
            w["a"],
            serde_json::json!("9007199254740992"),
            "above 2^53 - 1 is quoted"
        );
        assert_eq!(w["b"], serde_json::json!(9_007_199_254_740_991u64));
        assert_eq!(v["s"], serde_json::json!("é x\\\"99999999999999999999999"));
    }
}

#[cfg(test)]
mod phase22_reverify_tests {
    use super::build_reverify_slash_appeal_ballots;
    use boing_primitives::{
        phase20_pin_set_commitment, sign_slash_appeal_resolve_ballot_v1,
        sign_slash_appeal_resolve_ballot_v2, AccountId, PHASE14_MAX_APPEAL_EVIDENCE_BYTES,
    };
    use boing_state::{ConsensusSlashReason, SlashAppealRegistry};
    use ed25519_dalek::SigningKey;

    #[test]
    fn reverify_reports_ok_invalid_unattested() {
        let key_ok = SigningKey::from_bytes(&[31u8; 32]);
        let key_bad = SigningKey::from_bytes(&[32u8; 32]);
        let key_un = SigningKey::from_bytes(&[33u8; 32]);
        let v_ok = AccountId(key_ok.verifying_key().to_bytes());
        let v_bad = AccountId(key_bad.verifying_key().to_bytes());
        let v_un = AccountId(key_un.verifying_key().to_bytes());
        let provider = AccountId([40u8; 32]);
        let chain_id = 6913u64;
        let pin = phase20_pin_set_commitment(&[v_ok, v_bad, v_un]);

        let mut reg = SlashAppealRegistry::default();
        reg.record_slash_with_id(
            7,
            provider,
            100,
            ConsensusSlashReason::BlobFailedServe,
            1,
            10_000,
        )
        .unwrap();
        // Large W so three weight-100 votes stay Pending (needed for mixed statuses).
        let electorate_w = 1000u128;
        let aid = reg
            .submit_appeal(
                7,
                vec![],
                2,
                PHASE14_MAX_APPEAL_EVIDENCE_BYTES,
                electorate_w,
                pin,
            )
            .unwrap();

        let sig_ok = sign_slash_appeal_resolve_ballot_v2(chain_id, aid, 7, true, &key_ok, &pin);
        reg.cast_resolve_vote(aid, v_ok, true, 100, electorate_w, Some(sig_ok))
            .unwrap();

        // Invalid: V2 signed under wrong pin.
        let wrong = phase20_pin_set_commitment(&[AccountId([9u8; 32])]);
        let sig_bad = sign_slash_appeal_resolve_ballot_v2(chain_id, aid, 7, true, &key_bad, &wrong);
        reg.cast_resolve_vote(aid, v_bad, true, 100, electorate_w, Some(sig_bad))
            .unwrap();

        // Unattested (tx 31 style).
        reg.cast_resolve_vote(aid, v_un, true, 100, electorate_w, None)
            .unwrap();

        let out = build_reverify_slash_appeal_ballots(
            &reg,
            Some(&[v_ok, v_bad, v_un]),
            chain_id,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: Some(aid),
                filter_slash_id: None,
                include_unattested: true,
                include_expired: false,
                include_resolved: true, // include_resolved — Pending audit trail still present
                expected_registry_commitment: Some(reg.commitment()),
            },
        );
        assert_eq!(out["registryCommitmentMatch"], true);
        assert_eq!(out["appeals"][0]["pinSetMatch"], true);
        assert_eq!(out["appeals"][0]["okCount"], 1);
        assert_eq!(out["appeals"][0]["invalidCount"], 1);
        assert_eq!(out["appeals"][0]["unattestedCount"], 1);
        assert_eq!(out["appeals"][0]["allAttestedBallotsValid"], false);
        let votes = out["appeals"][0]["votes"].as_array().unwrap();
        let statuses: Vec<&str> = votes.iter().filter_map(|v| v["status"].as_str()).collect();
        assert!(statuses.contains(&"ok"));
        assert!(statuses.contains(&"invalid"));
        assert!(statuses.contains(&"unattested"));
        // V1 historical also reports ok when dual-verified.
        let key_v1 = SigningKey::from_bytes(&[34u8; 32]);
        let v1 = AccountId(key_v1.verifying_key().to_bytes());
        let mut reg2 = SlashAppealRegistry::default();
        reg2.record_slash_with_id(
            8,
            provider,
            100,
            ConsensusSlashReason::BlobFailedServe,
            1,
            10_000,
        )
        .unwrap();
        let pin2 = phase20_pin_set_commitment(&[v1]);
        let aid2 = reg2
            .submit_appeal(8, vec![], 2, PHASE14_MAX_APPEAL_EVIDENCE_BYTES, 100, pin2)
            .unwrap();
        let sig_v1 = sign_slash_appeal_resolve_ballot_v1(chain_id, aid2, 8, true, &key_v1);
        reg2.cast_resolve_vote(aid2, v1, true, 100, 100, Some(sig_v1))
            .unwrap();
        let out2 = build_reverify_slash_appeal_ballots(
            &reg2,
            Some(&[v1]),
            chain_id,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: None,
                filter_slash_id: None,
                include_unattested: true,
                include_expired: false,
                include_resolved: true, // finalized Approved still listed when include_resolved
                expected_registry_commitment: None,
            },
        );
        assert_eq!(out2["appeals"][0]["okCount"], 1);
        assert_eq!(out2["appeals"][0]["votes"][0]["domain"], "v1");
        assert_eq!(out2["appeals"][0]["allAttestedBallotsValid"], true);
    }

    #[test]
    fn reverify_skips_expired_by_default() {
        let mut reg = SlashAppealRegistry::default();
        let provider = AccountId([40u8; 32]);
        reg.record_slash_with_id(
            9,
            provider,
            100,
            ConsensusSlashReason::BlobFailedServe,
            1,
            10_000,
        )
        .unwrap();
        let pin = phase20_pin_set_commitment(&[]);
        let aid = reg
            .submit_appeal(9, vec![], 2, PHASE14_MAX_APPEAL_EVIDENCE_BYTES, 1, pin)
            .unwrap();
        assert_eq!(reg.expire_pending_appeals(10_000), 1);
        assert_eq!(
            reg.get_appeal(aid).unwrap().status,
            boing_state::ConsensusAppealStatus::Expired
        );
        let skip = build_reverify_slash_appeal_ballots(
            &reg,
            None,
            6913,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: None,
                filter_slash_id: None,
                include_unattested: true,
                include_expired: false,
                include_resolved: false,
                expected_registry_commitment: None,
            },
        );
        assert!(skip["appeals"].as_array().unwrap().is_empty());
        let keep = build_reverify_slash_appeal_ballots(
            &reg,
            None,
            6913,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: None,
                filter_slash_id: None,
                include_unattested: true,
                include_expired: true,
                include_resolved: false,
                expected_registry_commitment: None,
            },
        );
        assert_eq!(keep["appeals"].as_array().unwrap().len(), 1);
        assert_eq!(keep["appeals"][0]["status"], "expired");
    }

    #[test]
    fn reverify_skips_resolved_by_default() {
        let mut reg = SlashAppealRegistry::default();
        let provider = AccountId([40u8; 32]);
        let voter_key = SigningKey::from_bytes(&[35u8; 32]);
        let voter = AccountId(voter_key.verifying_key().to_bytes());
        reg.record_slash_with_id(
            10,
            provider,
            100,
            ConsensusSlashReason::BlobFailedServe,
            1,
            10_000,
        )
        .unwrap();
        let pin = phase20_pin_set_commitment(&[voter]);
        let aid = reg
            .submit_appeal(10, vec![], 2, PHASE14_MAX_APPEAL_EVIDENCE_BYTES, 100, pin)
            .unwrap();
        reg.cast_resolve_vote(aid, voter, true, 100, 100, None)
            .unwrap();
        assert_eq!(
            reg.get_appeal(aid).unwrap().status,
            boing_state::ConsensusAppealStatus::Approved
        );
        let skip = build_reverify_slash_appeal_ballots(
            &reg,
            None,
            6913,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: None,
                filter_slash_id: None,
                include_unattested: true,
                include_expired: false,
                include_resolved: false,
                expected_registry_commitment: None,
            },
        );
        assert!(skip["appeals"].as_array().unwrap().is_empty());
        let keep = build_reverify_slash_appeal_ballots(
            &reg,
            None,
            6913,
            super::ReverifySlashAppealBallotsOptions {
                filter_appeal_id: None,
                filter_slash_id: None,
                include_unattested: true,
                include_expired: false,
                include_resolved: true,
                expected_registry_commitment: None,
            },
        );
        assert_eq!(keep["appeals"].as_array().unwrap().len(), 1);
        assert_eq!(keep["appeals"][0]["status"], "approved");
    }
}

/// Parse optional `0x`-prefixed or raw hex into 32 bytes.
fn parse_hex32_opt(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    let hex = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    let bytes = hex::decode(hex).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Some(out)
}

/// Phase 22/23/25: read-only batch re-verify of consensus slash-appeal ballots.
///
/// Never mutates book state. Dual-verifies stored Ed25519 ballots (V2 then V1),
/// reports pin-set match vs live pins, and echoes registry commitment.
/// Phase 23: when `include_expired` is false (default for RPC), skip Expired appeals.
/// Phase 25: when `include_resolved` is false (default for RPC), skip Approved/Rejected.
#[derive(Clone, Copy, Default)]
pub(crate) struct ReverifySlashAppealBallotsOptions {
    pub filter_appeal_id: Option<u64>,
    pub filter_slash_id: Option<u64>,
    pub include_unattested: bool,
    pub include_expired: bool,
    pub include_resolved: bool,
    pub expected_registry_commitment: Option<[u8; 32]>,
}

pub(crate) fn build_reverify_slash_appeal_ballots(
    reg: &boing_state::SlashAppealRegistry,
    live_pinned: Option<&[boing_primitives::AccountId]>,
    chain_id: u64,
    opts: ReverifySlashAppealBallotsOptions,
) -> serde_json::Value {
    let filter_appeal_id = opts.filter_appeal_id;
    let filter_slash_id = opts.filter_slash_id;
    let include_unattested = opts.include_unattested;
    let include_expired = opts.include_expired;
    let include_resolved = opts.include_resolved;
    let expected_registry_commitment = opts.expected_registry_commitment;
    use boing_primitives::{
        phase20_is_legacy_electorate_snapshot, phase20_pin_set_commitment,
        verify_slash_appeal_resolve_ballot_dual,
    };

    let registry_commitment = reg.commitment();
    let registry_commitment_hex = format!("0x{}", hex::encode(registry_commitment));
    let registry_commitment_match =
        expected_registry_commitment.map(|exp| exp == registry_commitment);

    let live_pin_commit = match live_pinned {
        Some(set) => phase20_pin_set_commitment(set),
        None => phase20_pin_set_commitment(&[]),
    };

    let mut appeals_out = Vec::new();
    for a in reg.list_appeals() {
        if filter_appeal_id.map(|id| a.id == id) == Some(false) {
            continue;
        }
        if filter_slash_id.map(|id| a.slash_id == id) == Some(false) {
            continue;
        }
        if !include_expired && a.status == boing_state::ConsensusAppealStatus::Expired {
            continue;
        }
        if !include_resolved
            && matches!(
                a.status,
                boing_state::ConsensusAppealStatus::Approved
                    | boing_state::ConsensusAppealStatus::Rejected
            )
        {
            continue;
        }
        let status = match a.status {
            boing_state::ConsensusAppealStatus::Pending => "pending",
            boing_state::ConsensusAppealStatus::Approved => "approved",
            boing_state::ConsensusAppealStatus::Rejected => "rejected",
            boing_state::ConsensusAppealStatus::Expired => "expired",
        };
        let legacy =
            phase20_is_legacy_electorate_snapshot(a.electorate_w_snapshot, &a.pin_set_commitment);
        let (pin_set_match, pin_set_note): (serde_json::Value, Option<&str>) = if legacy {
            (
                serde_json::Value::Null,
                Some("legacy pin sentinel — pinSetMatch not applicable"),
            )
        } else {
            (
                serde_json::json!(a.pin_set_commitment == live_pin_commit),
                None,
            )
        };

        let mut ok = 0u64;
        let mut invalid = 0u64;
        let mut unattested = 0u64;
        let mut votes_out = Vec::new();
        for (voter, v) in &a.votes {
            match v.ballot_signature {
                None => {
                    if !include_unattested {
                        continue;
                    }
                    unattested += 1;
                    votes_out.push(serde_json::json!({
                        "voter": format!("0x{}", hex::encode(voter.0)),
                        "approved": v.approved,
                        "weight": v.weight.to_string(),
                        "status": "unattested",
                    }));
                }
                Some(sig) => {
                    match verify_slash_appeal_resolve_ballot_dual(
                        chain_id,
                        a.id,
                        a.slash_id,
                        v.approved,
                        voter,
                        &a.pin_set_commitment,
                        &sig,
                    ) {
                        Ok(domain) => {
                            ok += 1;
                            votes_out.push(serde_json::json!({
                                "voter": format!("0x{}", hex::encode(voter.0)),
                                "approved": v.approved,
                                "weight": v.weight.to_string(),
                                "status": "ok",
                                "domain": domain.as_str(),
                            }));
                        }
                        Err(_) => {
                            invalid += 1;
                            votes_out.push(serde_json::json!({
                                "voter": format!("0x{}", hex::encode(voter.0)),
                                "approved": v.approved,
                                "weight": v.weight.to_string(),
                                "status": "invalid",
                            }));
                        }
                    }
                }
            }
        }
        // True when every attested ballot verified and at least one attested vote exists.
        // Unattested (tx 31 / migrated) votes are ignored for this flag.
        let all_attested_ballots_valid = invalid == 0 && ok > 0;
        let mut appeal_obj = serde_json::json!({
            "appealId": a.id,
            "slashId": a.slash_id,
            "status": status,
            "electorateWSnapshot": a.electorate_w_snapshot.to_string(),
            "pinSetCommitment": format!("0x{}", hex::encode(a.pin_set_commitment)),
            "pinSetMatch": pin_set_match,
            "resolveDeadline": a.resolve_deadline,
            "okCount": ok,
            "invalidCount": invalid,
            "unattestedCount": unattested,
            "allAttestedBallotsValid": all_attested_ballots_valid,
            "votes": votes_out,
        });
        if let Some(note) = pin_set_note {
            if let Some(map) = appeal_obj.as_object_mut() {
                map.insert("pinSetNote".into(), serde_json::json!(note));
            }
        }
        appeals_out.push(appeal_obj);
    }

    let mut out = serde_json::json!({
        "chainId": chain_id,
        "registryCommitment": registry_commitment_hex,
        "appeals": appeals_out,
        "note": "Read-only Phase 22 audit: dual-verifies stored Ed25519 resolve ballots (V2 then V1); does not expire, restore, or mutate state.",
    });
    if let Some(m) = registry_commitment_match {
        if let Some(map) = out.as_object_mut() {
            map.insert("registryCommitmentMatch".into(), serde_json::json!(m));
        }
    }
    out
}

/// Additive protocol parameters shared by `boing_health` and `boing_getNetworkInfo`:
/// `storage_tree_v2_activation_height` (`null` = not configured, legacy 64-bit routing) and
/// `receipt_retention_blocks` (`null` = unbounded). Read-only; never affects consensus.
/// `(account_tree_v3_activation_height, vm_hardening_activation_height)` for health / network info.
/// Account tree: `null` = off. VM hardening: `0` when no execution history is configured (from genesis).
pub(crate) fn gate_heights_json(
    n: &crate::node::BoingNode,
) -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::json!(n.state.account_tree_v3_activation()),
        serde_json::json!(n
            .executor
            .execution_history()
            .map(|h| h.vm_hardening_from)
            .unwrap_or(0)),
    )
}

/// `(equivocation_slash_activation_height, vm_jump_strict_activation_height)`; `0` when no
/// execution history is configured (active from genesis).
pub(crate) fn consensus_fix_gates_json(
    n: &crate::node::BoingNode,
) -> (serde_json::Value, serde_json::Value) {
    let h = n.executor.execution_history();
    (
        serde_json::json!(h.map(|h| h.equivocation_slash_from).unwrap_or(0)),
        serde_json::json!(h.map(|h| h.vm_jump_strict_from).unwrap_or(0)),
    )
}

/// `qa_canonical_activation_height` (v0.1.23 canonical on-chain QA policy); `null` = off.
pub(crate) fn qa_canonical_gate_json(n: &crate::node::BoingNode) -> serde_json::Value {
    serde_json::json!(n.executor.vm().qa_canonical_from())
}

/// `(blake3_opcode_activation_height, governance_consensus_tx_activation_height)`.
/// Both are `null` when unset / never (M6 product gates — see
/// `docs/BLAKE3-AND-GOVERNANCE-ACTIVATION.md`).
pub(crate) fn m6_activation_gates_json(
    n: &crate::node::BoingNode,
) -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::json!(n.blake3_opcode_activation_height()),
        serde_json::json!(n.governance_consensus_activation_height()),
    )
}

/// `liveness_slash_activation_height` — `null` when unset / never (H2 gate).
pub(crate) fn liveness_slash_activation_json(n: &crate::node::BoingNode) -> serde_json::Value {
    serde_json::json!(n.liveness_slash_activation_height())
}

/// `bridge_activation_height` — `null` when unset / never (Boing ↔ Base bridge gate).
pub(crate) fn bridge_activation_json(n: &crate::node::BoingNode) -> serde_json::Value {
    serde_json::json!(n.bridge_activation_height())
}

pub(crate) fn protocol_params_json(
    n: &crate::node::BoingNode,
) -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::json!(n.state.storage_tree_v2_activation()),
        serde_json::json!(crate::receipt_retention::window_for_rpc(
            crate::receipt_retention::retention_blocks()
        )),
    )
}

/// Wallet / SDK version hints for `boing_health.client_hints` and `boing_getNetworkInfo.client_hints`.
///
/// Purely advisory and additive: clients compare their own version and may show an upgrade prompt;
/// nothing is enforced by the node. Operators can override every value with env vars so a hint can
/// follow a wallet or SDK release without rebuilding the node.
/// 0.1.18 is the first release that shows height-aware 18-decimal BOING amounts (the base_units_from_height
/// cut-over) and 0.1.16 the first that signs the chain-bound validator-registration proof; 0.1.15 only
/// had the v2 transaction domain, so it would mis-display amounts on testnet from that height.
const DEFAULT_MIN_WALLET_VERSION: &str = "0.1.18";
const DEFAULT_RECOMMENDED_WALLET_VERSION: &str = "0.1.26";
const DEFAULT_RECOMMENDED_SDK_VERSION: &str = "0.8.0";

fn env_or_default(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn client_version_hints() -> serde_json::Value {
    serde_json::json!({
        "min_wallet_version": env_or_default("BOING_MIN_WALLET_VERSION", DEFAULT_MIN_WALLET_VERSION),
        "recommended_wallet_version": env_or_default("BOING_RECOMMENDED_WALLET_VERSION", DEFAULT_RECOMMENDED_WALLET_VERSION),
        "recommended_sdk": env_or_default("BOING_RECOMMENDED_SDK_VERSION", DEFAULT_RECOMMENDED_SDK_VERSION),
        "sdk_npm_package": "@boing-network/boing-sdk",
        "note": "Advisory only (never enforced by the node). min_wallet_version is the oldest Boing Express release that signs with the chain-bound v2 domain and shows height-aware 18-decimal BOING amounts; recommended_* are the latest tested releases. Compare as semver.",
    })
}

/// Advertised signing rules (security review #2/#3), so wallets know to sign with the chain id.
fn tx_signing_info(n: &crate::node::BoingNode) -> serde_json::Value {
    let history = n.executor.execution_history();
    let chain_id = crate::network_preset::configured_chain_id();
    let policy = crate::network_preset::tx_sig_policy(chain_id, history, n.chain.height() + 1);
    serde_json::json!({
        "v2_supported": chain_id.is_some(),
        "domain": "BOING_TX_V2",
        "priority_tips_supported": true,
        "priority_tip_domain": "BOING_TX_PRIORITY",
        "chain_id": chain_id,
        "v2_from_height": chain_id.map(|_| crate::network_preset::tx_v2_from(history)),
        "v2_required": policy.require_v2,
        "failed_tx_fee_from_height": history.map(|h| h.failed_tx_fee_from).unwrap_or(0),
        "block_signatures_from_height": crate::network_preset::block_sigs_from(history),
        "registration_proof_domain": "BOING_OPEN_VALIDATOR_REGISTER_V2",
        "registration_proof_v2_from_height": chain_id.map(|_| history.map(|h| h.registration_proof_v2_from).unwrap_or(0)),
    })
}

static DEVELOPER_API_DOCUMENT: OnceLock<serde_json::Value> = OnceLock::new();

fn developer_api_document() -> &'static serde_json::Value {
    DEVELOPER_API_DOCUMENT.get_or_init(|| {
        serde_json::from_str(include_str!("../schemas/developer_api.json"))
            .expect("developer_api.json must parse")
    })
}

/// Default for `boing_getNetworkInfo.developer.repository_url` when `BOING_DEVELOPER_REPOSITORY_URL` is unset.
const DEFAULT_DEVELOPER_REPOSITORY_URL: &str = "https://github.com/Boing-Network/boing.network";

fn network_info_developer_hints() -> serde_json::Value {
    let repository_url = std::env::var("BOING_DEVELOPER_REPOSITORY_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_DEVELOPER_REPOSITORY_URL.to_string());
    let base = repository_url.trim_end_matches('/').to_string();
    let rpc_spec_url = std::env::var("BOING_DEVELOPER_RPC_SPEC_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}/blob/main/docs/RPC-API-SPEC.md", base));
    let dapp_integration_doc_url = std::env::var("BOING_DEVELOPER_DAPP_DOC_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}/blob/main/docs/BOING-DAPP-INTEGRATION.md", base));
    serde_json::json!({
        "repository_url": repository_url,
        "rpc_spec_url": rpc_spec_url,
        "dapp_integration_doc_url": dapp_integration_doc_url,
        "chain_metadata_url": format!("{}/blob/main/docs/chain-metadata.json", base),
        "sdk_npm_package": "@boing-network/boing-sdk",
        "websocket": {
            "path": "/ws",
            "handshake": {"type": "subscribe", "channel": "newHeads"},
            "event_types": ["newHead"]
        },
        "api_discovery_methods": ["boing_getRpcMethodCatalog", "boing_getRpcOpenApi", "boing_rpcSupportedMethods"],
        "dex_discovery_methods": ["boing_listDexPools", "boing_listDexTokens", "boing_getDexToken"],
        "token_metadata_methods": ["boing_getTokenMetadata", "boing_listTokens"],
        "http": {
            "live_path": "/live",
            "ready_path": "/ready",
            "live_json_path": "/live.json",
            "ready_json_path": "/ready.json",
            "openapi_http_path": "/openapi.json",
            "well_known_boing_rpc_path": "/.well-known/boing-rpc",
            "jsonrpc_post_path": "/",
            "response_header_rpc_version": "x-boing-rpc-version",
            "request_id_header": "x-request-id",
            "supports_jsonrpc_batch": true,
            "jsonrpc_batch_max_env": "BOING_RPC_MAX_BATCH",
            "jsonrpc_max_body_mb_env": "BOING_RPC_MAX_BODY_MB",
            "websocket_max_connections_env": "BOING_RPC_WS_MAX_CONNECTIONS",
            "ready_min_peers_env": "BOING_RPC_READY_MIN_PEERS"
        }
    })
}

/// Max JSON-RPC POST body size (default **8** MiB). Operators may raise for large deploy calldata.
fn max_rpc_body_bytes() -> usize {
    const DEFAULT_MB: usize = 8;
    const MIN_MB: usize = 1;
    match std::env::var("BOING_RPC_MAX_BODY_MB") {
        Ok(s) => match s.trim().parse::<usize>() {
            Ok(mb) if mb >= MIN_MB => {
                let bytes = mb.saturating_mul(1024 * 1024);
                if mb != DEFAULT_MB {
                    tracing::info!(
                        megabytes = mb,
                        "BOING_RPC_MAX_BODY_MB: max JSON-RPC POST body size"
                    );
                }
                bytes
            }
            Ok(_) => {
                tracing::warn!(
                    "BOING_RPC_MAX_BODY_MB must be >= {} MiB; using default {}",
                    MIN_MB,
                    DEFAULT_MB
                );
                DEFAULT_MB * 1024 * 1024
            }
            Err(_) => {
                tracing::warn!(
                    "BOING_RPC_MAX_BODY_MB invalid; using default {}",
                    DEFAULT_MB
                );
                DEFAULT_MB * 1024 * 1024
            }
        },
        Err(_) => DEFAULT_MB * 1024 * 1024,
    }
}

/// Max JSON-RPC objects per **batch** POST (default **32**, hard cap **256**). Set `BOING_RPC_MAX_BATCH`.
fn max_rpc_batch_len() -> usize {
    const DEFAULT: usize = 32;
    const HARD_CAP: usize = 256;
    match std::env::var("BOING_RPC_MAX_BATCH") {
        Ok(s) => match s.trim().parse::<usize>() {
            Ok(0) => {
                tracing::warn!(
                    "BOING_RPC_MAX_BATCH 0 is invalid; using default {}",
                    DEFAULT
                );
                DEFAULT
            }
            Ok(n) => n.min(HARD_CAP),
            Err(_) => {
                tracing::warn!("BOING_RPC_MAX_BATCH invalid; using default {}", DEFAULT);
                DEFAULT
            }
        },
        Err(_) => DEFAULT,
    }
}

/// Default WebSocket connection cap when `BOING_RPC_WS_MAX_CONNECTIONS` is unset (security review #15;
/// it used to be unlimited).
const DEFAULT_WS_MAX_CONNECTIONS: usize = 512;

/// Max concurrent **`GET /ws`** connections: **`BOING_RPC_WS_MAX_CONNECTIONS`**, default
/// [`DEFAULT_WS_MAX_CONNECTIONS`]; an explicit **0** means unlimited.
fn max_ws_connections() -> usize {
    parse_ws_max_connections(
        std::env::var("BOING_RPC_WS_MAX_CONNECTIONS")
            .ok()
            .as_deref(),
    )
}

fn parse_ws_max_connections(raw: Option<&str>) -> usize {
    match raw {
        Some(s) => match s.trim().parse::<usize>() {
            Ok(n) => {
                if n > 0 {
                    tracing::info!(
                        max = n,
                        "BOING_RPC_WS_MAX_CONNECTIONS: rejecting new WebSocket handshakes when at cap"
                    );
                }
                n
            }
            Err(_) => {
                tracing::warn!(
                    default = DEFAULT_WS_MAX_CONNECTIONS,
                    "BOING_RPC_WS_MAX_CONNECTIONS invalid; using the default cap"
                );
                DEFAULT_WS_MAX_CONNECTIONS
            }
        },
        None => DEFAULT_WS_MAX_CONNECTIONS,
    }
}

/// Node-wide faucet budget per minute (security review #15): the per-address cooldown is bypassed by
/// asking for fresh addresses. `BOING_FAUCET_MAX_PER_MINUTE`, default 30; 0 = unlimited.
fn faucet_max_per_minute() -> usize {
    static PARSED: OnceLock<usize> = OnceLock::new();
    *PARSED.get_or_init(|| {
        std::env::var("BOING_FAUCET_MAX_PER_MINUTE")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(30)
    })
}

/// Sliding one-minute window: admits and records `now` unless `max` grants already happened in it.
fn faucet_window_admit(
    recent: &mut std::collections::VecDeque<Instant>,
    now: Instant,
    max: usize,
    window: Duration,
) -> bool {
    if max == 0 {
        return true;
    }
    while recent
        .front()
        .is_some_and(|t| now.duration_since(*t) >= window)
    {
        recent.pop_front();
    }
    if recent.len() >= max {
        return false;
    }
    recent.push_back(now);
    true
}

static FAUCET_RECENT: std::sync::Mutex<std::collections::VecDeque<Instant>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

static FAUCET_RECENT_HOUR: std::sync::Mutex<std::collections::VecDeque<Instant>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

static FAUCET_GRANTS_DAY: std::sync::Mutex<std::collections::VecDeque<Instant>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

/// File the one-time validator grants are persisted to (set by `main` from `--data-dir`).
static FAUCET_GRANT_LEDGER_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
static FAUCET_GRANT_LEDGER: OnceLock<std::sync::Mutex<faucet::ValidatorGrantLedger>> =
    OnceLock::new();

/// Persist validator grants under `data_dir` so a restart doesn't allow a second grant. Call before serving.
pub fn set_faucet_grant_ledger_dir(data_dir: &std::path::Path) {
    let _ = FAUCET_GRANT_LEDGER_PATH.set(data_dir.join("faucet_validator_grants.txt"));
}

fn faucet_grant_ledger() -> &'static std::sync::Mutex<faucet::ValidatorGrantLedger> {
    FAUCET_GRANT_LEDGER.get_or_init(|| {
        std::sync::Mutex::new(faucet::ValidatorGrantLedger::load(
            FAUCET_GRANT_LEDGER_PATH.get().cloned(),
        ))
    })
}

/// Node-wide cap on validator grants per rolling 24 h. `BOING_FAUCET_VALIDATOR_GRANTS_PER_DAY`, default 40; 0 = unlimited.
fn faucet_grants_per_day() -> usize {
    static PARSED: OnceLock<usize> = OnceLock::new();
    *PARSED.get_or_init(|| {
        std::env::var("BOING_FAUCET_VALIDATOR_GRANTS_PER_DAY")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(40)
    })
}

/// Default per-address faucet cooldown: 24 hours (faucet farming, Nov 2026).
pub const DEFAULT_FAUCET_COOLDOWN_SECS: u64 = 24 * 60 * 60;

fn parse_faucet_cooldown_secs(raw: Option<&str>) -> u64 {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_FAUCET_COOLDOWN_SECS)
}

/// Per-address faucet cooldown. `BOING_FAUCET_COOLDOWN_SECS`, default 86400 (24 h); 0 disables it.
fn faucet_cooldown() -> Duration {
    static PARSED: OnceLock<u64> = OnceLock::new();
    Duration::from_secs(*PARSED.get_or_init(|| {
        parse_faucet_cooldown_secs(std::env::var("BOING_FAUCET_COOLDOWN_SECS").ok().as_deref())
    }))
}

/// Node-wide faucet budget per hour: bounds farming with fresh addresses over a whole night.
/// `BOING_FAUCET_MAX_PER_HOUR`, default 120; 0 = unlimited.
fn faucet_max_per_hour() -> usize {
    static PARSED: OnceLock<usize> = OnceLock::new();
    *PARSED.get_or_init(|| {
        std::env::var("BOING_FAUCET_MAX_PER_HOUR")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(120)
    })
}

/// Time left before `last` may claim again, or None when the cooldown has passed.
fn faucet_cooldown_remaining(last: Instant, now: Instant, cooldown: Duration) -> Option<Duration> {
    let elapsed = now.saturating_duration_since(last);
    (elapsed < cooldown).then(|| cooldown - elapsed)
}

/// "5h 12m", "12m 3s", "40s" for user-facing faucet errors.
fn human_wait(d: Duration) -> String {
    let s = d.as_secs().max(1);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{}h {}m", h, m)
    } else if m > 0 {
        format!("{}m {}s", m, sec)
    } else {
        format!("{}s", sec)
    }
}

/// When set, `GET /ready` returns **503** unless `connected_peers().len() >= N`. Unset = no peer check.
fn ready_min_peers() -> Option<u32> {
    static PARSED: OnceLock<Option<u32>> = OnceLock::new();
    *PARSED.get_or_init(|| match std::env::var("BOING_RPC_READY_MIN_PEERS") {
        Ok(s) => match s.trim().parse::<u32>() {
            Ok(0) => None,
            Ok(n) => {
                tracing::info!(
                    min_peers = n,
                    "BOING_RPC_READY_MIN_PEERS: /ready requires at least this many P2P peers"
                );
                Some(n)
            }
            Err(_) => {
                tracing::warn!("BOING_RPC_READY_MIN_PEERS invalid; ignoring peer requirement");
                None
            }
        },
        Err(_) => None,
    })
}

fn max_rpc_body_megabytes() -> u64 {
    (max_rpc_body_bytes() / (1024 * 1024)).max(1) as u64
}

fn accept_requests_json(headers: &HeaderMap) -> bool {
    let Some(raw) = headers.get(ACCEPT).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    for part in raw.split(',') {
        let mut it = part.trim().split(';');
        let mime = it.next().unwrap_or("").trim();
        if mime.eq_ignore_ascii_case("application/json") {
            let mut q = 1.0f32;
            for p in it {
                let p = p.trim();
                if let Some(rest) = p.strip_prefix("q=") {
                    if let Ok(qv) = rest.trim().parse::<f32>() {
                        q = qv;
                    }
                }
            }
            if q > 0.0 {
                return true;
            }
        }
    }
    false
}

fn probe_wants_json_path(uri_path: &str, headers: &HeaderMap) -> bool {
    uri_path.ends_with(".json") || accept_requests_json(headers)
}

fn rpc_surface_capabilities(state: &RpcState) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc_batch_max": max_rpc_batch_len(),
        "websocket_max_connections": max_ws_connections(),
        "http_rate_limit_requests_per_sec": state.rate_limit_requests_per_sec,
        "ready_min_peers": ready_min_peers(),
        "http_max_body_megabytes": max_rpc_body_megabytes(),
        "get_logs_max_block_range": GET_LOGS_MAX_BLOCK_RANGE,
        "get_logs_max_results": GET_LOGS_MAX_RESULTS,
        "max_log_topic_filters": MAX_EXECUTION_LOG_TOPICS,
        // Native atomic batch tx (`TransactionPayload::Batch`, variant 9) is accepted by this node.
        "tx_payload_batch": true,
        "tx_batch_max_calls": boing_primitives::MAX_BATCH_CALLS,
        "tx_batch_max_calldata_bytes": boing_primitives::MAX_BATCH_CALLDATA_BYTES,
    })
}

fn rpc_metrics_snapshot(state: &RpcState) -> serde_json::Value {
    serde_json::json!({
        "rate_limited_total": state.rpc_metrics.rate_limited.load(Ordering::Relaxed),
        "json_parse_errors_total": state.rpc_metrics.json_parse_errors.load(Ordering::Relaxed),
        "batch_too_large_total": state.rpc_metrics.batch_too_large.load(Ordering::Relaxed),
        "method_not_found_total": state.rpc_metrics.method_not_found.load(Ordering::Relaxed),
        "websocket_cap_rejects_total": state.rpc_metrics.websocket_cap_rejects.load(Ordering::Relaxed),
    })
}

fn well_known_boing_rpc_document() -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "openapi_url": "/openapi.json",
        "jsonrpc_post_path": "/",
        "live_plain_path": "/live",
        "live_json_path": "/live.json",
        "ready_plain_path": "/ready",
        "ready_json_path": "/ready.json",
        "websocket_path": "/ws",
        "media_blob_download_path": "/v1/media/blob?id={blobId}",
        "media_blob_download_auth": "Operator/download tokens (break-glass) and/or Phase 34 proof headers X-Boing-Blob-Downloader|Expires|Nonce|Signature. BOING_BLOB_ACL_ACTIVATION_HEIGHT makes HTTP download private-by-default.",
    })
}

/// Optional 32-byte `AccountId` from env for **`boing_getNetworkInfo.end_user`** (lowercase `0x` + 64 hex).
/// Malformed values are logged and ignored so a typo does not break JSON-RPC.
fn optional_account_id_hex(var: &'static str, raw: Option<String>) -> Option<String> {
    let raw = raw?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if body.len() != 64 || !body.chars().all(|c| c.is_ascii_hexdigit()) {
        tracing::warn!(
            %var,
            value = %trimmed,
            "invalid 32-byte hex AccountId for network hints; expected 64 hex chars (optional 0x prefix)"
        );
        return None;
    }
    Some(format!("0x{}", body.to_ascii_lowercase()))
}

fn end_user_network_hints() -> serde_json::Value {
    end_user_network_hints_from(|k| std::env::var(k).ok())
}

/// Builds `boing_getNetworkInfo.end_user` from a variable lookup (the process env in production).
/// Text hints: `BOING_CHAIN_DISPLAY_NAME`, `BOING_EXPLORER_URL`, `BOING_FAUCET_URL` (blank = null).
fn end_user_network_hints_from(get: impl Fn(&str) -> Option<String>) -> serde_json::Value {
    let text = |k: &str| {
        get(k)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let acct = |k: &'static str| optional_account_id_hex(k, get(k));
    serde_json::json!({
        "chain_display_name": text("BOING_CHAIN_DISPLAY_NAME"),
        "explorer_url": text("BOING_EXPLORER_URL"),
        "faucet_url": text("BOING_FAUCET_URL"),
        "canonical_native_cp_pool": acct("BOING_CANONICAL_NATIVE_CP_POOL"),
        "canonical_native_dex_factory": acct("BOING_CANONICAL_NATIVE_DEX_FACTORY"),
        "canonical_native_dex_multihop_swap_router": acct("BOING_CANONICAL_NATIVE_DEX_MULTIHOP_SWAP_ROUTER"),
        "canonical_native_dex_ledger_router_v2": acct("BOING_CANONICAL_NATIVE_DEX_LEDGER_ROUTER_V2"),
        "canonical_native_dex_ledger_router_v3": acct("BOING_CANONICAL_NATIVE_DEX_LEDGER_ROUTER_V3"),
        "canonical_native_amm_lp_vault": acct("BOING_CANONICAL_NATIVE_AMM_LP_VAULT"),
        "canonical_native_lp_share_token": acct("BOING_CANONICAL_NATIVE_LP_SHARE_TOKEN"),
    })
}

#[cfg(test)]
mod operator_auth_tests {
    use super::*;

    fn with_header(v: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("x-boing-operator", HeaderValue::from_str(v).unwrap());
        h
    }

    #[test]
    fn unset_token_rejects() {
        assert!(!operator_token_matches(None, &HeaderMap::new()));
        assert!(!operator_token_matches(None, &with_header("anything")));
        assert!(!operator_token_matches(None, &with_header("")));
    }

    #[test]
    fn wrong_or_missing_token_rejects() {
        let t = Some("s3cret");
        assert!(!operator_token_matches(t, &HeaderMap::new()));
        for bad in ["s3creT", "s3cre", "s3cretx", ""] {
            assert!(!operator_token_matches(t, &with_header(bad)), "{bad:?}");
        }
    }

    #[test]
    fn correct_token_accepts() {
        let t = Some("s3cret");
        assert!(operator_token_matches(t, &with_header("s3cret")));
    }
}

#[cfg(test)]
mod abuse_limit_tests {
    use super::*;

    /// Keeps `docs/RPC-API-SPEC.md` (the public source of truth for the RPC surface) in sync with the router.
    #[test]
    fn spec_lists_every_supported_method() {
        let spec = include_str!("../../../docs/RPC-API-SPEC.md");
        let missing: Vec<&&str> = BOING_RPC_SUPPORTED_METHODS
            .iter()
            .filter(|m| !spec.contains(&format!("`{m}`")))
            .collect();
        assert!(
            missing.is_empty(),
            "docs/RPC-API-SPEC.md does not document: {missing:?}"
        );
    }

    fn is_semver(s: &str) -> bool {
        let parts: Vec<&str> = s.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    }

    #[test]
    fn client_hints_are_semver_and_documented() {
        let hints = client_version_hints();
        for key in [
            "min_wallet_version",
            "recommended_wallet_version",
            "recommended_sdk",
        ] {
            let v = hints[key].as_str().unwrap_or_default();
            assert!(is_semver(v), "{key} must be semver, got {v:?}");
        }
        let spec = include_str!("../../../docs/RPC-API-SPEC.md");
        // The documented examples must carry the real defaults, so docs cannot drift from the node.
        let meta = include_str!("../../../docs/chain-metadata.json");
        for (key, value) in [
            ("min_wallet_version", DEFAULT_MIN_WALLET_VERSION),
            (
                "recommended_wallet_version",
                DEFAULT_RECOMMENDED_WALLET_VERSION,
            ),
            ("recommended_sdk", DEFAULT_RECOMMENDED_SDK_VERSION),
        ] {
            let line = format!("\"{key}\": \"{value}\"");
            assert!(
                spec.matches(&line).count() >= 2,
                "RPC-API-SPEC.md must show {line} in both client_hints examples"
            );
            assert!(
                meta.contains(&line),
                "docs/chain-metadata.json client_hints_defaults must carry {line}"
            );
        }
        for needle in [
            "client_hints",
            "min_wallet_version",
            "recommended_sdk",
            "priority_tip_domain",
            "Priority tips and block signatures",
            "storage_tree_v2_activation_height",
            "receipt_retention_blocks",
        ] {
            assert!(
                spec.contains(needle),
                "RPC-API-SPEC.md must mention {needle}"
            );
        }
    }

    #[test]
    fn developer_api_publishes_protocol_specs() {
        let specs = &developer_api_document()["method_catalog"]["protocol_specs"];
        assert!(specs["priority_tips"]["signing_digest"]["tip_nonzero"]
            .as_str()
            .unwrap()
            .contains("BOING_TX_PRIORITY"));
        assert!(specs["block_signatures"]["signatures"]["required_from_height"].is_string());
        let cp = &specs["chain_parameters"];
        assert!(cp["storage_tree_v2_activation_height"]["null_means"].is_string());
        assert!(cp["receipt_retention_blocks"]["null_means"].is_string());
        assert!(cp["blake3_opcode_activation_height"]["null_means"].is_string());
        assert!(cp["governance_consensus_tx_activation_height"]["null_means"].is_string());
        let meta = include_str!("../../../docs/chain-metadata.json");
        assert!(
            meta.contains("storage_tree_v2_activation_height")
                && meta.contains("receipt_retention_blocks")
                && meta.contains("blake3_opcode_activation_height")
        );
    }

    #[test]
    fn m6_activation_gates_default_null() {
        let n = crate::node::BoingNode::new();
        let (blake3, gov) = m6_activation_gates_json(&n);
        assert!(
            blake3.is_null(),
            "Blake3 gate must stay null until Nico sets height"
        );
        assert!(
            gov.is_null(),
            "governance consensus-tx gate must stay null until Nico sets height"
        );
    }

    #[test]
    fn suggested_gas_limit_adds_headroom_and_caps() {
        use boing_primitives::{AccountId, TransactionPayload};
        let call = TransactionPayload::ContractCall {
            contract: AccountId([1; 32]),
            calldata: vec![],
        };
        assert_eq!(
            super::suggested_gas_limit(&call, 270_000, 10_000_000),
            Some(347_500)
        );
        assert_eq!(
            super::suggested_gas_limit(&call, 9_900_000, 10_000_000),
            Some(10_000_000)
        );
        let transfer = TransactionPayload::Transfer {
            to: AccountId([2; 32]),
            amount: 1,
        };
        assert_eq!(
            super::suggested_gas_limit(&transfer, 21_000, 10_000_000),
            None
        );
    }

    #[test]
    fn chain_metadata_matches_node_constants() {
        let meta: serde_json::Value =
            serde_json::from_str(include_str!("../../../docs/chain-metadata.json"))
                .expect("docs/chain-metadata.json must parse");
        assert_eq!(meta["native_currency"]["symbol"], "BOING");
        assert_eq!(
            meta["native_currency"]["decimals"].as_u64(),
            Some(boing_primitives::BOING_DECIMALS as u64)
        );
        let ids: Vec<u64> = meta["networks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["chain_id"].as_u64().unwrap())
            .collect();
        assert_eq!(
            ids,
            vec![
                crate::network_preset::BOING_TESTNET_CHAIN_ID,
                crate::network_preset::BOING_MAINNET_CHAIN_ID
            ]
        );
        assert_eq!(
            meta["signing"]["priority_tip_signing_domain"]
                .as_str()
                .unwrap()
                .as_bytes(),
            boing_primitives::TX_SIGNING_DOMAIN_PRIORITY
        );
        assert_eq!(
            meta["signing"]["gas_limit_signing_domain"]
                .as_str()
                .unwrap()
                .as_bytes(),
            boing_primitives::TX_SIGNING_DOMAIN_GAS
        );
        assert_eq!(
            meta["signing"]["tx_signing_domain"]
                .as_str()
                .unwrap()
                .as_bytes(),
            boing_primitives::TX_SIGNING_DOMAIN_V2
        );
    }

    #[test]
    fn ws_cap_defaults_to_bounded() {
        assert_eq!(parse_ws_max_connections(None), DEFAULT_WS_MAX_CONNECTIONS);
        assert_eq!(parse_ws_max_connections(Some("64")), 64);
        assert_eq!(
            parse_ws_max_connections(Some("0")),
            0,
            "explicit 0 = unlimited"
        );
        assert_eq!(
            parse_ws_max_connections(Some("junk")),
            DEFAULT_WS_MAX_CONNECTIONS
        );
    }

    #[test]
    fn faucet_cooldown_defaults_to_24h_and_is_configurable() {
        assert_eq!(parse_faucet_cooldown_secs(None), 86_400);
        assert_eq!(parse_faucet_cooldown_secs(Some(" 3600 ")), 3600);
        assert_eq!(parse_faucet_cooldown_secs(Some("0")), 0);
        assert_eq!(parse_faucet_cooldown_secs(Some("nope")), 86_400);
    }

    #[test]
    fn faucet_cooldown_rejects_repeat_claims_until_it_expires() {
        let day = Duration::from_secs(86_400);
        let t0 = Instant::now();
        // Rapid repeat claims (the Nov 2026 farming pattern was 1-10 minutes apart) are refused.
        for gap in [1u64, 60, 600, 3600, 86_399] {
            let left = faucet_cooldown_remaining(t0, t0 + Duration::from_secs(gap), day);
            assert_eq!(left, Some(day - Duration::from_secs(gap)), "gap {gap}s");
        }
        assert_eq!(faucet_cooldown_remaining(t0, t0 + day, day), None);
        assert_eq!(faucet_cooldown_remaining(t0, t0 + day * 2, day), None);
        assert_eq!(
            faucet_cooldown_remaining(t0, t0 + Duration::from_secs(5), Duration::ZERO),
            None,
            "0 disables"
        );
    }

    #[test]
    fn faucet_hourly_window_caps_fresh_address_farming() {
        let mut recent = std::collections::VecDeque::new();
        let t0 = Instant::now();
        let hour = Duration::from_secs(3600);
        for i in 0..120u64 {
            assert!(faucet_window_admit(
                &mut recent,
                t0 + Duration::from_secs(i * 10),
                120,
                hour
            ));
        }
        assert!(!faucet_window_admit(
            &mut recent,
            t0 + Duration::from_secs(1300),
            120,
            hour
        ));
        assert!(faucet_window_admit(
            &mut recent,
            t0 + hour + Duration::from_secs(1),
            120,
            hour
        ));
    }

    #[test]
    fn human_wait_is_readable() {
        assert_eq!(human_wait(Duration::from_secs(86_399)), "23h 59m");
        assert_eq!(human_wait(Duration::from_secs(125)), "2m 5s");
        assert_eq!(human_wait(Duration::from_secs(0)), "1s");
    }

    #[test]
    fn faucet_window_is_node_wide_and_slides() {
        let mut recent = std::collections::VecDeque::new();
        let t0 = Instant::now();
        let w = Duration::from_secs(60);
        for i in 0..3 {
            assert!(faucet_window_admit(
                &mut recent,
                t0 + Duration::from_secs(i),
                3,
                w
            ));
        }
        assert!(!faucet_window_admit(
            &mut recent,
            t0 + Duration::from_secs(30),
            3,
            w
        ));
        assert!(
            faucet_window_admit(&mut recent, t0 + Duration::from_secs(60), 3, w),
            "oldest expired"
        );
        assert!(!faucet_window_admit(
            &mut recent,
            t0 + Duration::from_secs(60),
            3,
            w
        ));
        assert!(faucet_window_admit(&mut recent, t0, 0, w), "0 = unlimited");
    }
}

#[cfg(test)]
mod secret_eq_tests {
    use super::secret_eq;

    #[test]
    fn compares_exactly() {
        assert!(secret_eq("", ""));
        assert!(secret_eq("s3cret-token", "s3cret-token"));
        assert!(!secret_eq("s3cret-token", "s3cret-tokeN"));
        assert!(!secret_eq("s3cret-token", "s3cret-toke"));
        assert!(!secret_eq("a", ""));
        assert!(!secret_eq("", "a"));
        assert!(!secret_eq("s3cret-token\0", "s3cret-token"));
        assert!(!secret_eq("s3cret-token", "s3cret-token\0"));
    }
}

#[cfg(test)]
mod origin_gate_tests {
    use super::{origin_gate_authorized, origin_gate_path_exempt};
    use axum::http::{HeaderMap, HeaderValue, Method};

    #[test]
    fn live_probes_are_exempt() {
        assert!(origin_gate_path_exempt(&Method::GET, "/live"));
        assert!(origin_gate_path_exempt(&Method::HEAD, "/live.json"));
        assert!(!origin_gate_path_exempt(&Method::POST, "/live"));
        assert!(!origin_gate_path_exempt(&Method::GET, "/ready"));
        assert!(!origin_gate_path_exempt(&Method::GET, "/"));
    }

    #[test]
    fn header_must_match_secret() {
        let mut ok = HeaderMap::new();
        ok.insert(
            "x-boing-origin-gate",
            HeaderValue::from_static("gate-secret"),
        );
        assert!(origin_gate_authorized("gate-secret", &ok));
        assert!(!origin_gate_authorized("gate-secret", &HeaderMap::new()));
        let mut bad = HeaderMap::new();
        bad.insert("x-boing-origin-gate", HeaderValue::from_static("wrong"));
        assert!(!origin_gate_authorized("gate-secret", &bad));
    }
}

#[cfg(test)]
mod end_user_hints_tests {
    use super::end_user_network_hints_from;
    use std::collections::HashMap;

    #[test]
    fn urls_and_display_name_come_from_config() {
        let m: HashMap<&str, &str> = HashMap::from([
            ("BOING_CHAIN_DISPLAY_NAME", " Boing Testnet "),
            ("BOING_EXPLORER_URL", "https://boing.observer"),
            ("BOING_FAUCET_URL", "https://boing.network/faucet"),
            (
                "BOING_CANONICAL_NATIVE_CP_POOL",
                "0X5B60D6F8514D1A8A40340FA354951D778B0821CD3FF7E534D0BEA50F67D38976",
            ),
            ("BOING_CANONICAL_NATIVE_DEX_FACTORY", "not-hex"),
        ]);
        let v = end_user_network_hints_from(|k| m.get(k).map(|s| s.to_string()));
        assert_eq!(v["chain_display_name"], "Boing Testnet");
        assert_eq!(v["explorer_url"], "https://boing.observer");
        assert_eq!(v["faucet_url"], "https://boing.network/faucet");
        assert_eq!(
            v["canonical_native_cp_pool"],
            "0x5b60d6f8514d1a8a40340fa354951d778b0821cd3ff7e534d0bea50f67d38976"
        );
        assert!(v["canonical_native_dex_factory"].is_null());
    }

    #[test]
    fn unset_or_blank_is_null() {
        let v =
            end_user_network_hints_from(|k| (k == "BOING_FAUCET_URL").then(|| "  ".to_string()));
        assert!(v["faucet_url"].is_null());
        assert!(v["explorer_url"].is_null());
        assert!(v["chain_display_name"].is_null());
    }
}

/// One-line effective RPC config after env parsing (complements per-var logs from limit helpers).
pub fn log_rpc_config_banner(rpc_listen: &str, rate_limit_rps: u32) {
    info!(
        listen = %rpc_listen,
        jsonrpc_max_batch = max_rpc_batch_len(),
        jsonrpc_max_body_mib = max_rpc_body_megabytes(),
        websocket_max_connections = max_ws_connections(),
        ready_min_peers = ?ready_min_peers(),
        http_rate_limit_rps = rate_limit_rps,
        "Boing RPC: POST / (JSON-RPC); GET /openapi.json; GET /.well-known/boing-rpc; probes /live /ready (+ .json); WS /ws",
    );
}

async fn map_payload_too_large_to_json(req: IncomingRequest, next: Next) -> Response {
    let res = next.run(req).await;
    if res.status() != StatusCode::PAYLOAD_TOO_LARGE {
        return res;
    }
    let (mut parts, _) = res.into_parts();
    let rid = parts
        .headers
        .get(HeaderName::from_static("x-request-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let mb = max_rpc_body_megabytes();
    let body = serde_json::json!({
        "code": "payload_too_large",
        "message": format!(
            "JSON-RPC POST body exceeds the configured maximum ({} MiB). Raise BOING_RPC_MAX_BODY_MB on the node if legitimate.",
            mb
        ),
        "request_id": rid,
    });
    parts
        .headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Response::from_parts(parts, Body::from(body.to_string()))
}

/// **`GET /live`** — plain **`ok\\n`** by default, or JSON when **`Accept: application/json`** or path **`/live.json`**.
async fn http_live(uri: Uri, headers: HeaderMap) -> Response {
    if probe_wants_json_path(uri.path(), &headers) {
        return (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response();
    }
    (StatusCode::OK, "ok\n").into_response()
}

async fn http_head_live() -> StatusCode {
    StatusCode::OK
}

/// **`GET /ready`** — optional peer gate; JSON with **`503`** + **`Retry-After: 5`** when **`BOING_RPC_READY_MIN_PEERS`** not met.
async fn http_ready(State(state): State<RpcState>, uri: Uri, headers: HeaderMap) -> Response {
    let json = probe_wants_json_path(uri.path(), &headers);
    let n = state.node.read().await;
    if let Some(min) = ready_min_peers() {
        let count = n.p2p.connected_peers().await.len() as u32;
        if count < min {
            if json {
                let body = serde_json::json!({
                    "ready": false,
                    "reason": "peers_below_min",
                    "peers": count,
                    "min_peers": min,
                });
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    [(
                        HeaderName::from_static("retry-after"),
                        HeaderValue::from_static("5"),
                    )],
                    Json(body),
                )
                    .into_response();
            }
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(
                    HeaderName::from_static("retry-after"),
                    HeaderValue::from_static("5"),
                )],
                format!("not_ready: peers {} < {}\n", count, min),
            )
                .into_response();
        }
    }
    if json {
        return (StatusCode::OK, Json(serde_json::json!({ "ready": true }))).into_response();
    }
    (StatusCode::OK, "ready\n").into_response()
}

async fn http_head_ready(State(state): State<RpcState>) -> impl IntoResponse {
    let n = state.node.read().await;
    if let Some(min) = ready_min_peers() {
        let count = n.p2p.connected_peers().await.len() as u32;
        if count < min {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(
                    HeaderName::from_static("retry-after"),
                    HeaderValue::from_static("5"),
                )],
            )
                .into_response();
        }
    }
    StatusCode::OK.into_response()
}

async fn http_openapi_json() -> Json<serde_json::Value> {
    let root = developer_api_document();
    let oa = root
        .get("openapi")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    Json(oa)
}

async fn http_well_known_boing_rpc() -> Json<serde_json::Value> {
    Json(well_known_boing_rpc_document())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetLogsFilterParams {
    from_block: serde_json::Value,
    to_block: serde_json::Value,
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    topics: Option<Vec<serde_json::Value>>,
}

fn json_block_number(v: &serde_json::Value) -> Result<u64, String> {
    match v {
        serde_json::Value::Number(n) => n
            .as_u64()
            .ok_or_else(|| "block number must fit in u64".to_string()),
        serde_json::Value::String(s) => {
            let s = s.trim();
            if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).map_err(|e| e.to_string())
            } else {
                s.parse::<u64>().map_err(|e| e.to_string())
            }
        }
        _ => Err("block number must be a JSON number or decimal/hex string".into()),
    }
}

fn deployed_contract_address(tx: &Transaction) -> Option<AccountId> {
    match &tx.payload {
        TransactionPayload::ContractDeploy {
            bytecode,
            create2_salt,
        } => Some(match create2_salt {
            Some(salt) => create2_contract_address(&tx.sender, salt, bytecode),
            None => nonce_derived_contract_address(&tx.sender, tx.nonce),
        }),
        TransactionPayload::ContractDeployWithPurpose {
            bytecode,
            create2_salt,
            ..
        } => Some(match create2_salt {
            Some(salt) => create2_contract_address(&tx.sender, salt, bytecode),
            None => nonce_derived_contract_address(&tx.sender, tx.nonce),
        }),
        TransactionPayload::ContractDeployWithPurposeAndMetadata {
            bytecode,
            create2_salt,
            ..
        } => Some(match create2_salt {
            Some(salt) => create2_contract_address(&tx.sender, salt, bytecode),
            None => nonce_derived_contract_address(&tx.sender, tx.nonce),
        }),
        _ => None,
    }
}

/// Contract whose execution produced logs (call target or address created by deploy).
fn log_emitting_account(tx: &Transaction) -> Option<AccountId> {
    match &tx.payload {
        TransactionPayload::ContractCall { contract, .. }
        | TransactionPayload::ContractCallWithValue { contract, .. } => Some(*contract),
        TransactionPayload::ContractDeploy { .. }
        | TransactionPayload::ContractDeployWithPurpose { .. }
        | TransactionPayload::ContractDeployWithPurposeAndMetadata { .. } => {
            deployed_contract_address(tx)
        }
        _ => None,
    }
}

fn parse_topic_word(v: &serde_json::Value) -> Result<Option<[u8; 32]>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let s = v
        .as_str()
        .ok_or_else(|| "each topic filter must be null or a 32-byte hex string".to_string())?;
    let bytes = hex::decode(s.trim_start_matches("0x")).map_err(|e| e.to_string())?;
    if bytes.len() != 32 {
        return Err("topic must be 32 bytes hex".into());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Ok(Some(arr))
}

fn parse_topics_filter(
    raw: Option<Vec<serde_json::Value>>,
) -> Result<Vec<Option<[u8; 32]>>, String> {
    let Some(vec) = raw else {
        return Ok(Vec::new());
    };
    if vec.len() > boing_primitives::MAX_EXECUTION_LOG_TOPICS {
        return Err(format!(
            "topics filter length must be at most {}",
            boing_primitives::MAX_EXECUTION_LOG_TOPICS
        ));
    }
    let mut out = Vec::with_capacity(vec.len());
    for v in vec {
        out.push(parse_topic_word(&v)?);
    }
    Ok(out)
}

fn log_matches_topic_filter(log: &ExecutionLog, filter: &[Option<[u8; 32]>]) -> bool {
    for (i, want) in filter.iter().enumerate() {
        if let Some(expected) = want {
            match log.topics.get(i) {
                Some(actual) if actual == expected => {}
                _ => return false,
            }
        }
    }
    true
}

fn parse_qa_pool_vote(s: &str) -> Result<QaPoolVote, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "allow" => Ok(QaPoolVote::Allow),
        "reject" => Ok(QaPoolVote::Reject),
        "abstain" => Ok(QaPoolVote::Abstain),
        _ => Err("vote must be allow, reject, or abstain".into()),
    }
}

fn client_ip_from_headers_or_connect(
    headers: &HeaderMap,
    connect: Option<&ConnectInfo<SocketAddr>>,
) -> IpAddr {
    // Prefer the TCP peer (always present when the server uses ConnectInfo). Optional
    // X-Forwarded-For is only consulted when BOING_RPC_TRUST_FORWARDED=1 so clients cannot
    // spoof their way into another bucket on a public RPC.
    let trust_fwd = std::env::var("BOING_RPC_TRUST_FORWARDED")
        .map(|v| {
            let t = v.trim();
            t == "1" || t.eq_ignore_ascii_case("true")
        })
        .unwrap_or(false);
    if trust_fwd {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = xff.split(',').next() {
                if let Ok(ip) = first.trim().parse::<IpAddr>() {
                    return ip;
                }
            }
        }
    }
    connect
        .map(|c| c.0.ip())
        .unwrap_or_else(|| IpAddr::from([127, 0, 0, 1]))
}

async fn handle_rpc(
    State(state): State<RpcState>,
    connect: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let hdr_request_id = headers
        .get(HeaderName::from_static("x-request-id"))
        .and_then(|v| v.to_str().ok());

    let client_ip = client_ip_from_headers_or_connect(&headers, connect.as_ref());
    if let Some(ref limiter) = state.rate_limiter {
        if !limiter.check(client_ip) {
            state
                .rpc_metrics
                .rate_limited
                .fetch_add(1, Ordering::Relaxed);
            return respond_jsonrpc_rate_limited(
                "jsonrpc",
                rpc_error(None, -32016, "Rate limit exceeded. Try again later.".into()),
                hdr_request_id,
            );
        }
    }

    let v: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            state
                .rpc_metrics
                .json_parse_errors
                .fetch_add(1, Ordering::Relaxed);
            return respond_jsonrpc(
                "jsonrpc",
                StatusCode::OK,
                rpc_error(None, -32700, format!("Parse error: {}", e)),
            )
            .into_response();
        }
    };

    match v {
        serde_json::Value::Array(items) => {
            let max_batch = max_rpc_batch_len();
            if items.len() > max_batch {
                state
                    .rpc_metrics
                    .batch_too_large
                    .fetch_add(1, Ordering::Relaxed);
                return respond_jsonrpc(
                    "jsonrpc",
                    StatusCode::OK,
                    rpc_error(
                        None,
                        -32600,
                        format!(
                            "Invalid Request: batch exceeds max length {} (BOING_RPC_MAX_BATCH)",
                            max_batch
                        ),
                    ),
                )
                .into_response();
            }
            if items.is_empty() {
                return (StatusCode::OK, Json(Vec::<JsonRpcResponse>::new())).into_response();
            }
            // Every call of a batch costs one token (the first was charged above), so a batch
            // can't multiply a client's request rate by `BOING_RPC_MAX_BATCH`.
            if let Some(ref limiter) = state.rate_limiter {
                let extra = u32::try_from(items.len() - 1).unwrap_or(u32::MAX);
                if extra > 0 && !limiter.check_n(client_ip, extra) {
                    state
                        .rpc_metrics
                        .rate_limited
                        .fetch_add(1, Ordering::Relaxed);
                    return respond_jsonrpc_rate_limited(
                        "jsonrpc",
                        rpc_error(
                            None,
                            -32016,
                            "Rate limit exceeded (each batch call counts). Try again later.".into(),
                        ),
                        hdr_request_id,
                    );
                }
            }
            let mut out: Vec<JsonRpcResponse> = Vec::with_capacity(items.len());
            for item in items {
                let req = match serde_json::from_value::<JsonRpcRequest>(item) {
                    Ok(r) => r,
                    Err(_) => {
                        out.push(rpc_error(None, -32600, "Invalid Request".into()));
                        continue;
                    }
                };
                if req.id.is_none() {
                    // JSON-RPC notification: no response object in batch output
                    let _ = dispatch_jsonrpc_request(&state, &headers, req).await;
                    continue;
                }
                let (_st, resp) = dispatch_jsonrpc_request(&state, &headers, req).await;
                out.push(resp);
            }
            if out.is_empty() {
                // JSON-RPC 2.0: batch of notifications only → no response body
                return StatusCode::NO_CONTENT.into_response();
            }
            (StatusCode::OK, Json(out)).into_response()
        }
        serde_json::Value::Object(_) => {
            let req: JsonRpcRequest = match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => {
                    return respond_jsonrpc(
                        "jsonrpc",
                        StatusCode::OK,
                        rpc_error(None, -32600, format!("Invalid Request: {}", e)),
                    )
                    .into_response();
                }
            };
            if req.id.is_none() {
                let _ = dispatch_jsonrpc_request(&state, &headers, req).await;
                return StatusCode::NO_CONTENT.into_response();
            }
            let method = req.method.clone();
            let (st, resp) = dispatch_jsonrpc_request(&state, &headers, req).await;
            respond_jsonrpc(method.as_str(), st, resp).into_response()
        }
        _ => respond_jsonrpc(
            "jsonrpc",
            StatusCode::OK,
            rpc_error(
                None,
                -32600,
                "Invalid Request: top-level JSON must be an object or array".into(),
            ),
        )
        .into_response(),
    }
}

async fn dispatch_jsonrpc_request(
    state: &RpcState,
    headers: &HeaderMap,
    req: JsonRpcRequest,
) -> (StatusCode, JsonRpcResponse) {
    let node = &state.node;
    let id = req.id;

    let result = match req.method.as_str() {
        "boing_submitTransaction" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_tx = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_signed_tx]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_tx.trim_start_matches("0x")) {
                Ok(bytes) => match SignedTransaction::from_bincode(&bytes) {
                    Ok(signed) => {
                        let gossip_copy = signed.clone();
                        // Real tx id (same as receipts' `tx_id` / boing_getTransactionReceipt key).
                        let tx_hash = format!("0x{}", hex::encode(signed.tx.id().0));
                        let n = node.read().await;
                        match n.submit_transaction(signed) {
                            Ok(()) => {
                                let _ = n.p2p.broadcast_signed_transaction(&gossip_copy);
                                info!("RPC: transaction submitted {}", tx_hash);
                                rpc_ok(id, serde_json::json!({"tx_hash": tx_hash, "tx_id": tx_hash}))
                            }
                            Err(MempoolError::Duplicate) => rpc_error_with_data(
                                id,
                                -32000,
                                "Duplicate transaction".into(),
                                serde_json::json!({
                                    "tx_hash": tx_hash,
                                    "reason": "already_in_mempool",
                                    "hint": "This exact signed payload is already pending. Wait for a block or change nonce/metadata; do not resubmit the same token.",
                                }),
                            ),
                            Err(MempoolError::InsufficientFee { have, need }) => rpc_error_with_data(
                                id,
                                -32000,
                                format!("insufficient balance for fee: have {have}, need {need}"),
                                serde_json::json!({
                                    "reason": "insufficient_fee",
                                    "have": have.to_string(),
                                    "need": need.to_string(),
                                    "hint": "Request testnet BOING from the faucet and retry. Need = protocol fee (micro base by default) + optional priority_tip.",
                                }),
                            ),
                            Err(MempoolError::FreePendingLimitExceeded { limit, .. }) => {
                                rpc_error_with_data(
                                    id,
                                    -32000,
                                    format!(
                                        "free-tx pending limit exceeded (max {limit} zero-tip txs); attach a priority tip or wait"
                                    ),
                                    serde_json::json!({
                                        "reason": "free_pending_limit",
                                        "limit": limit,
                                        "hint": "Legacy path only when execution_gas_fee_bps=0: tip for priority, or wait for pending waived-gas txs to clear. Prefer a micro base fee instead.",
                                    }),
                                )
                            }
                            Err(MempoolError::FreeTxBalanceGate { have, need }) => {
                                rpc_error_with_data(
                                    id,
                                    -32000,
                                    format!(
                                        "free tx rejected: balance {have} below free_tx_min_balance {need}"
                                    ),
                                    serde_json::json!({
                                        "reason": "free_tx_balance_gate",
                                        "have": have.to_string(),
                                        "need": need.to_string(),
                                        "hint": "Legacy gate only when execution gas is waived. Prefer micro_fee_default(); otherwise hold free_tx_min_balance or attach a tip.",
                                    }),
                                )
                            },
                            Err(MempoolError::NativeValueNotActive { from }) => rpc_error_with_data(
                                id,
                                -32000,
                                format!("native value on contract calls is active from block {from}"),
                                serde_json::json!({
                                    "reason": "native_value_not_active",
                                    "active_from": from,
                                    "hint": "Send this value call once the chain reaches the activation height.",
                                }),
                            ),
                            Err(MempoolError::QaRejected(r)) => {
                                let mut data = serde_json::json!({ "rule_id": r.rule_id.0, "message": r.message });
                                if let Some(ref u) = r.doc_url {
                                    data["doc_url"] = serde_json::Value::String(u.clone());
                                }
                                rpc_error_with_data(id, -32050, format!("Deployment rejected by QA: {}", r.message), data)
                            }
                            Err(MempoolError::QaPendingPool(tx_hash)) => {
                                let _ = n.p2p.broadcast_signed_transaction(&gossip_copy);
                                rpc_error_with_data(
                                id,
                                -32051,
                                "Deployment referred to community QA pool.".into(),
                                serde_json::json!({
                                    "tx_hash": format!("0x{}", hex::encode(tx_hash.0)),
                                }),
                            )
                            }
                            Err(MempoolError::QaPoolEnqueue(msg)) => {
                                rpc_error(id, -32000, format!("QA pool enqueue failed: {}", msg))
                            }
                            Err(MempoolError::QaPoolDisabled) => rpc_error(
                                id,
                                -32054,
                                "QA pool is disabled by governance (configure administrators in qa_pool_config).".into(),
                            ),
                            Err(MempoolError::QaPoolFull) => rpc_error_with_data(
                                id,
                                -32055,
                                "QA pool is at capacity (max_pending_items).".into(),
                                serde_json::json!({ "reason": "pool_full" }),
                            ),
                            Err(MempoolError::QaPoolDeployerCap) => rpc_error_with_data(
                                id,
                                -32056,
                                "QA pool deployer pending limit exceeded.".into(),
                                serde_json::json!({ "reason": "deployer_cap" }),
                            ),
                            Err(MempoolError::StaleNonce { expected, got }) => rpc_error_with_data(
                                id,
                                -32000,
                                format!("stale nonce: account nonce is {expected}, tx nonce is {got}"),
                                serde_json::json!({
                                    "reason": "stale_nonce",
                                    "expected_nonce": expected,
                                    "got_nonce": got,
                                    "hint": "A transaction with this nonce has already executed. Re-read the account nonce (boing_getAccount returns `nonce`) and re-sign.",
                                }),
                            ),
                            Err(MempoolError::NonceTooFarAhead {
                                expected,
                                got,
                                max_ahead,
                            }) => rpc_error_with_data(
                                id,
                                -32000,
                                format!("nonce too far ahead: account nonce is {expected}, tx nonce is {got} (max {max_ahead} ahead)"),
                                serde_json::json!({
                                    "reason": "nonce_too_far_ahead",
                                    "expected_nonce": expected,
                                    "got_nonce": got,
                                    "max_ahead": max_ahead,
                                    "hint": "Send the earlier nonces first. Re-read the account nonce (boing_getAccount returns `nonce`) and re-sign.",
                                }),
                            ),
                            Err(MempoolError::UnknownSender) => rpc_error_with_data(
                                id,
                                -32000,
                                "unknown sender: account has no on-chain balance; fund it before sending".into(),
                                serde_json::json!({
                                    "reason": "unknown_sender",
                                    "hint": "The sender account does not exist on chain yet. Fund it (faucet or transfer) and retry.",
                                }),
                            ),
                            Err(e) => rpc_error(id, -32000, format!("{}", e)),
                        }
                    }
                    Err(e) => rpc_error(id, -32602, format!("Invalid transaction: {}", e)),
                },
                Err(e) => rpc_error(id, -32602, format!("Invalid hex: {}", e)),
            }
        }
        "boing_qaStats" => {
            let n = node.read().await;
            let canonical = n.canonical_qa_pool_for_next_block();
            let source = if canonical.is_some() {
                "canonical"
            } else {
                "local"
            };
            let pending_count = if canonical.is_some() {
                n.state.export_qa_pending().len()
            } else {
                n.qa_pool.pending_len()
            };
            let cfg = canonical.unwrap_or_else(|| n.qa_pool.governance_config());
            let stats = n.mempool.qa_stats();
            let checked = stats.allow + stats.unsure + stats.reject;
            rpc_ok(
                id,
                serde_json::json!({
                    "admission": {
                        "checked": checked,
                        "allow": stats.allow,
                        "unsure": stats.unsure,
                        "reject": stats.reject,
                        "reject_by_rule": stats.reject_by_rule,
                        "scope": "this node, since process start",
                    },
                    "pool": {
                        "source": source,
                        "accepts_new_pending": cfg.accepts_new_pending(),
                        "pending_count": pending_count,
                        "max_pending_items": cfg.max_pending_items,
                        "utilization": if cfg.max_pending_items == 0 {
                            0.0
                        } else {
                            pending_count as f64 / f64::from(cfg.max_pending_items)
                        },
                    },
                }),
            )
        }
        "boing_qaPoolList" => {
            let n = node.read().await;
            rpc_ok(
                id,
                serde_json::json!({ "items": n.qa_pool.list_summaries() }),
            )
        }
        "boing_listSlashRecords" => {
            // Optional filter object: { reason?, slashId? } or [{ reason?, slashId? }].
            let filter_obj = req.params.as_ref().and_then(|p| {
                if let Some(o) = p.as_object() {
                    Some(o.clone())
                } else {
                    p.as_array()
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_object())
                        .cloned()
                }
            });
            let filter_reason = filter_obj
                .as_ref()
                .and_then(|o| o.get("reason"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let filter_slash_id = filter_obj
                .as_ref()
                .and_then(|o| o.get("slashId").or_else(|| o.get("slash_id")))
                .and_then(|v| v.as_u64());
            // Phase 23/25: optional appealStatus (pending|approved|rejected|expired),
            // includeExpired (default true), includeResolved (default true).
            let filter_appeal_status = filter_obj
                .as_ref()
                .and_then(|o| o.get("appealStatus").or_else(|| o.get("appeal_status")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_ascii_lowercase());
            let include_expired = filter_obj
                .as_ref()
                .and_then(|o| o.get("includeExpired").or_else(|| o.get("include_expired")))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let include_resolved = filter_obj
                .as_ref()
                .and_then(|o| {
                    o.get("includeResolved")
                        .or_else(|| o.get("include_resolved"))
                })
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let n = node.read().await;
            // Prefer consensus slash-appeal book (Phase 14); keep localMirror rows for ids not in consensus.
            let consensus_ids: std::collections::HashSet<u64> = n
                .state
                .slash_appeals()
                .list_slashes()
                .into_iter()
                .map(|s| s.id)
                .collect();
            let mut slashes: Vec<serde_json::Value> = n
                .state
                .slash_appeals()
                .list_slashes()
                .into_iter()
                .filter(|s| filter_slash_id.map(|id| s.id == id).unwrap_or(true))
                .filter_map(|s| {
                    let reason = match &s.reason {
                        boing_state::ConsensusSlashReason::Equivocation => {
                            "equivocation".to_string()
                        }
                        boing_state::ConsensusSlashReason::Liveness => "liveness".to_string(),
                        boing_state::ConsensusSlashReason::Fraud => "fraud".to_string(),
                        boing_state::ConsensusSlashReason::BlobFailedServe => {
                            "blobFailedServe".to_string()
                        }
                        boing_state::ConsensusSlashReason::Other(x) => format!("other:{x}"),
                    };
                    if let Some(ref want) = filter_reason {
                        if !reason.eq_ignore_ascii_case(want) {
                            return None;
                        }
                    }
                    let penalty_kind = match &s.reason {
                        boing_state::ConsensusSlashReason::BlobFailedServe => "balancePenalty",
                        _ => "stakeSlash",
                    };
                    Some(serde_json::json!({
                        "id": s.id,
                        "validator": format!("0x{}", hex::encode(s.account.0)),
                        "amount": s.amount.to_string(),
                        "reason": reason,
                        "penaltyKind": penalty_kind,
                        "block_height": s.block_height,
                        "appeal_deadline": s.appeal_deadline,
                        "reversed": s.reversed,
                        "source": "consensus",
                    }))
                })
                .collect();
            for s in n.slash_registry.list_slashes() {
                if consensus_ids.contains(&s.id) {
                    continue;
                }
                if filter_slash_id.map(|id| s.id == id) == Some(false) {
                    continue;
                }
                let reason = match &s.reason {
                    boing_governance::SlashReason::Equivocation => "equivocation".to_string(),
                    boing_governance::SlashReason::Liveness => "liveness".to_string(),
                    boing_governance::SlashReason::Fraud => "fraud".to_string(),
                    boing_governance::SlashReason::BlobFailedServe => "blobFailedServe".to_string(),
                    boing_governance::SlashReason::Other(x) => format!("other:{x}"),
                };
                if let Some(ref want) = filter_reason {
                    if !reason.eq_ignore_ascii_case(want) {
                        continue;
                    }
                }
                let penalty_kind = match &s.reason {
                    boing_governance::SlashReason::BlobFailedServe => "balancePenalty",
                    _ => "stakeSlash",
                };
                slashes.push(serde_json::json!({
                    "id": s.id,
                    "validator": format!("0x{}", hex::encode(s.validator)),
                    "amount": s.amount.to_string(),
                    "reason": reason,
                    "penaltyKind": penalty_kind,
                    "block_height": s.block_height,
                    "appeal_deadline": s.appeal_deadline,
                    "reversed": n.slash_registry.is_slash_reversed(s.id),
                    "source": "localMirror",
                }));
            }
            slashes.sort_by_key(|v| v.get("id").and_then(|x| x.as_u64()).unwrap_or(0));
            let consensus_appeal_slash_ids: std::collections::HashSet<u64> = n
                .state
                .slash_appeals()
                .list_appeals()
                .into_iter()
                .map(|a| a.slash_id)
                .collect();
            let mut appeals: Vec<serde_json::Value> = n
                .state
                .slash_appeals()
                .list_appeals()
                .into_iter()
                .filter(|a| filter_slash_id.map(|id| a.slash_id == id).unwrap_or(true))
                .filter(|a| {
                    let status = match a.status {
                        boing_state::ConsensusAppealStatus::Pending => "pending",
                        boing_state::ConsensusAppealStatus::Approved => "approved",
                        boing_state::ConsensusAppealStatus::Rejected => "rejected",
                        boing_state::ConsensusAppealStatus::Expired => "expired",
                    };
                    if a.status == boing_state::ConsensusAppealStatus::Expired && !include_expired {
                        return false;
                    }
                    if !include_resolved
                        && matches!(
                            a.status,
                            boing_state::ConsensusAppealStatus::Approved
                                | boing_state::ConsensusAppealStatus::Rejected
                        )
                    {
                        return false;
                    }
                    if let Some(ref want) = filter_appeal_status {
                        return status == want.as_str();
                    }
                    true
                })
                .map(|a| {
                    let status = match a.status {
                        boing_state::ConsensusAppealStatus::Pending => "pending",
                        boing_state::ConsensusAppealStatus::Approved => "approved",
                        boing_state::ConsensusAppealStatus::Rejected => "rejected",
                        boing_state::ConsensusAppealStatus::Expired => "expired",
                    };
                    let approve_votes = a.votes.values().filter(|v| v.approved).count();
                    let reject_votes = a.votes.values().filter(|v| !v.approved).count();
                    let (approve_weight, reject_weight) = n
                        .state
                        .slash_appeals()
                        .weight_tallies(a.id)
                        .unwrap_or((0, 0));
                    let pinned: Option<Vec<_>> =
                        n.state.slash_appeal_resolvers().map(|s| s.to_vec());
                    let live_electorate_weight = match pinned.as_deref() {
                        Some(set) if !set.is_empty() => set
                            .iter()
                            .map(|id| n.state.get(id).map(|s| s.stake).unwrap_or(0))
                            .fold(0u128, |acc, s| acc.saturating_add(s)),
                        _ => 1u128,
                    };
                    // Phase 20: prefer frozen snapshot for display when present (non-legacy).
                    let electorate_weight =
                        if boing_primitives::phase20_is_legacy_electorate_snapshot(
                            a.electorate_w_snapshot,
                            &a.pin_set_commitment,
                        ) {
                            live_electorate_weight
                        } else {
                            a.electorate_w_snapshot
                        };
                    let votes: Vec<serde_json::Value> = a
                        .votes
                        .iter()
                        .map(|(voter, v)| {
                            let mut obj = serde_json::json!({
                                "voter": format!("0x{}", hex::encode(voter.0)),
                                "approved": v.approved,
                                "weight": v.weight.to_string(),
                            });
                            if let Some(sig) = v.ballot_signature {
                                if let Some(map) = obj.as_object_mut() {
                                    map.insert(
                                        "ballotSignatureHex".into(),
                                        serde_json::json!(format!("0x{}", hex::encode(sig.0))),
                                    );
                                }
                            }
                            obj
                        })
                        .collect();
                    serde_json::json!({
                        "id": a.id,
                        "slash_id": a.slash_id,
                        "status": status,
                        "evidence_len": a.evidence.len(),
                        "approveVotes": approve_votes,
                        "rejectVotes": reject_votes,
                        "voteCount": a.votes.len(),
                        "approveWeight": approve_weight.to_string(),
                        "rejectWeight": reject_weight.to_string(),
                        "electorateWeight": electorate_weight.to_string(),
                        "electorateWSnapshot": a.electorate_w_snapshot.to_string(),
                        "pinSetCommitment": format!("0x{}", hex::encode(a.pin_set_commitment)),
                        "resolveDeadline": a.resolve_deadline,
                        "votes": votes,
                        "source": "consensus",
                    })
                })
                .collect();
            for a in n.slash_registry.list_appeals() {
                if consensus_appeal_slash_ids.contains(&a.slash_id) {
                    continue;
                }
                if filter_slash_id.map(|id| a.slash_id == id) == Some(false) {
                    continue;
                }
                let status = match a.status {
                    boing_governance::AppealStatus::Pending => "pending",
                    boing_governance::AppealStatus::Approved => "approved",
                    boing_governance::AppealStatus::Rejected => "rejected",
                };
                if let Some(ref want) = filter_appeal_status {
                    if status != want.as_str() {
                        continue;
                    }
                }
                appeals.push(serde_json::json!({
                    "id": a.id,
                    "slash_id": a.slash_id,
                    "status": status,
                    "evidence_len": a.evidence.len(),
                    "source": "localMirror",
                }));
            }
            appeals.sort_by_key(|v| v.get("id").and_then(|x| x.as_u64()).unwrap_or(0));
            let persisted = n.persistence.is_some();
            rpc_ok(
                id,
                serde_json::json!({
                    "slashes": slashes,
                    "appeals": appeals,
                    "persisted": persisted,
                    "registryCommitment": format!(
                        "0x{}",
                        hex::encode(n.state.slash_appeals().commitment())
                    ),
                    "note": "Optional params: { reason, slashId, appealStatus, includeExpired, includeResolved }. includeExpired / includeResolved default true (back-compat); appealStatus filters consensus appeals (pending|approved|rejected|expired). Prefer consensus Submit/Resolve txs (30/31) for FailedServe / equivocation / liveness; operator RPC is secondary. source=consensus|localMirror.",
                }),
            )
        }
        "boing_reverifySlashAppealBallots" => {
            // Phase 22/23/25 read-only audit. Params object (optional filters):
            // { appealId?, slashId?, includeUnattested?, includeExpired?, includeResolved?, expectedRegistryCommitment? }
            let filter_obj = req.params.as_ref().and_then(|p| {
                if let Some(o) = p.as_object() {
                    Some(o.clone())
                } else {
                    p.as_array()
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_object())
                        .cloned()
                }
            });
            let filter_appeal_id = filter_obj.as_ref().and_then(|o| {
                o.get("appealId")
                    .or_else(|| o.get("appeal_id"))
                    .and_then(|v| v.as_u64())
            });
            let filter_slash_id = filter_obj.as_ref().and_then(|o| {
                o.get("slashId")
                    .or_else(|| o.get("slash_id"))
                    .and_then(|v| v.as_u64())
            });
            let include_unattested = filter_obj
                .as_ref()
                .and_then(|o| {
                    o.get("includeUnattested")
                        .or_else(|| o.get("include_unattested"))
                })
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            // Phase 23: default false — skip Expired.
            let include_expired = filter_obj
                .as_ref()
                .and_then(|o| o.get("includeExpired").or_else(|| o.get("include_expired")))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            // Phase 25: default false — auditors focus Pending (and optional Expired).
            let include_resolved = filter_obj
                .as_ref()
                .and_then(|o| {
                    o.get("includeResolved")
                        .or_else(|| o.get("include_resolved"))
                })
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let expected_registry_commitment = filter_obj.as_ref().and_then(|o| {
                o.get("expectedRegistryCommitment")
                    .or_else(|| o.get("expected_registry_commitment"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_hex32_opt)
            });
            let n = node.read().await;
            let chain_id =
                crate::network_preset::effective_chain_id(n.executor.execution_history())
                    .or_else(crate::network_preset::configured_chain_id)
                    .unwrap_or(0);
            let pinned: Option<Vec<_>> = n.state.slash_appeal_resolvers().map(|s| s.to_vec());
            let result = build_reverify_slash_appeal_ballots(
                n.state.slash_appeals(),
                pinned.as_deref(),
                chain_id,
                ReverifySlashAppealBallotsOptions {
                    filter_appeal_id,
                    filter_slash_id,
                    include_unattested,
                    include_expired,
                    include_resolved,
                    expected_registry_commitment,
                },
            );
            rpc_ok(id, result)
        }
        "boing_submitSlashAppeal" => {
            // Local-mirror RPC (prefer consensus SubmitSlashAppeal tx). Auth: operator token
            // **or** Ed25519 signature from the slashed validator (audit #61 item 46).
            // Fail closed on auth before param shape errors so operator-gate probes
            // (empty params, wrong/missing token) still see -32057.
            let params = req.params.unwrap_or(serde_json::Value::Null);
            let (slash_id, evidence_hex, validator_sig_hex) = match &params {
                serde_json::Value::Array(arr) if !arr.is_empty() => {
                    let sid = arr[0]
                        .as_u64()
                        .or_else(|| arr[0].as_str().and_then(|s| s.parse().ok()));
                    let ev = arr
                        .get(1)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let sig = arr.get(2).and_then(|v| v.as_str()).map(|s| s.to_string());
                    (sid, ev, sig)
                }
                serde_json::Value::Object(map) => {
                    let sid = map.get("slash_id").and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    });
                    let ev = map
                        .get("evidence")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let sig = map
                        .get("validator_signature")
                        .or_else(|| map.get("signature"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    (sid, ev, sig)
                }
                _ => (None, String::new(), None),
            };
            let operator_ok = state.operator_authorized(headers);
            if !operator_ok && validator_sig_hex.is_none() {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Authentication required: set X-Boing-Operator, or pass validator_signature (Ed25519 over BOING_SLASH_APPEAL_SUBMIT_V1) from the slashed validator. Prefer SubmitSlashAppeal tx (index 30)."
                            .into(),
                    ),
                );
            }
            let Some(slash_id) = slash_id else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [slash_id, evidence_hex, validator_sig?] or {slash_id, evidence, validator_signature?}"
                            .into(),
                    ),
                );
            };
            let evidence = if evidence_hex.is_empty() {
                Vec::new()
            } else {
                match hex::decode(evidence_hex.trim_start_matches("0x")) {
                    Ok(b) => b,
                    Err(e) => {
                        return (
                            StatusCode::OK,
                            rpc_error(id, -32602, format!("Invalid evidence hex: {e}")),
                        );
                    }
                }
            };
            if evidence.len() > boing_governance::MAX_SLASH_APPEAL_EVIDENCE_BYTES {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        format!(
                            "evidence exceeds {} bytes",
                            boing_governance::MAX_SLASH_APPEAL_EVIDENCE_BYTES
                        ),
                    ),
                );
            }
            if !operator_ok {
                // `validator_sig_hex` is Some: empty-sig path already returned -32057 above.
                let sig_hex = validator_sig_hex.as_deref().unwrap_or("");
                let n = node.read().await;
                let Some(slash) = n.slash_registry.get_slash(slash_id) else {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32060, "Slash record not found".into()),
                    );
                };
                if !verify_slash_appeal_submit_sig(&slash.validator, slash_id, &evidence, sig_hex) {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32057,
                            "Invalid validator_signature for slashed validator".into(),
                        ),
                    );
                }
                drop(n);
            }
            let mut n = node.write().await;
            match n.submit_slash_appeal(slash_id, evidence) {
                Ok(appeal_id) => rpc_ok(
                    id,
                    serde_json::json!({
                        "appeal_id": appeal_id,
                        "slash_id": slash_id,
                        "deprecatedForFailedServe": true,
                        "deprecatedForEquivocationLiveness": true,
                        "preferTx": "SubmitSlashAppeal (index 30)",
                    }),
                ),
                Err(e) => rpc_error(id, -32060, e.to_string()),
            }
        }
        "boing_resolveSlashAppeal" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let params = req.params.unwrap_or(serde_json::Value::Null);
            let (appeal_id, approved) = match &params {
                serde_json::Value::Array(arr) if arr.len() >= 2 => {
                    let aid = arr[0]
                        .as_u64()
                        .or_else(|| arr[0].as_str().and_then(|s| s.parse().ok()));
                    let ap = arr[1].as_bool().or_else(|| {
                        arr[1].as_str().map(|s| {
                            matches!(
                                s.to_ascii_lowercase().as_str(),
                                "true" | "approve" | "approved" | "1"
                            )
                        })
                    });
                    (aid, ap)
                }
                serde_json::Value::Object(map) => {
                    let aid = map.get("appeal_id").and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    });
                    let ap = map.get("approved").and_then(|v| {
                        v.as_bool().or_else(|| {
                            v.as_str().map(|s| {
                                matches!(
                                    s.to_ascii_lowercase().as_str(),
                                    "true" | "approve" | "approved" | "1"
                                )
                            })
                        })
                    });
                    (aid, ap)
                }
                _ => (None, None),
            };
            let (Some(appeal_id), Some(approved)) = (appeal_id, approved) else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [appeal_id, approved] or {appeal_id, approved}"
                            .into(),
                    ),
                );
            };
            let mut n = node.write().await;
            match n.resolve_slash_appeal(appeal_id, approved) {
                Ok(restored) => rpc_ok(
                    id,
                    serde_json::json!({
                        "appeal_id": appeal_id,
                        "approved": approved,
                        "restored": restored.to_string(),
                        "deprecatedForFailedServe": true,
                        "deprecatedForEquivocationLiveness": true,
                        "preferTx": "ResolveSlashAppealAttested (index 32) until BLS committee flip; when flip active (|pinned|>1) use ResolveSlashAppealBlsAggregate (33); ResolveSlashAppeal (31) only for solo/unpinned/|pinned|≤1",
                    }),
                ),
                Err(e) => rpc_error(id, -32061, e.to_string()),
            }
        }
        "boing_qaPoolConfig" => {
            let n = node.read().await;
            // v0.1.24: from the canonical QA gate, report the committed (consensus) pool config.
            let canonical = n.canonical_qa_pool_for_next_block();
            let source = if canonical.is_some() {
                "canonical"
            } else {
                "local"
            };
            let pending_count = if canonical.is_some() {
                n.state.export_qa_pending().len()
            } else {
                n.qa_pool.pending_len()
            };
            let cfg = canonical.unwrap_or_else(|| n.qa_pool.governance_config());
            let expiry = match cfg.default_on_expiry {
                QaPoolExpiryPolicy::Reject => "reject",
                QaPoolExpiryPolicy::Allow => "allow",
            };
            rpc_ok(
                id,
                serde_json::json!({
                    "max_pending_items": cfg.max_pending_items,
                    "max_pending_per_deployer": cfg.max_pending_per_deployer,
                    "review_window_secs": cfg.review_window_secs,
                    "quorum_fraction": cfg.quorum_fraction,
                    "allow_threshold_fraction": cfg.allow_threshold_fraction,
                    "reject_threshold_fraction": cfg.reject_threshold_fraction,
                    "default_on_expiry": expiry,
                    "dev_open_voting": cfg.dev_open_voting,
                    "public_membership": cfg.public_membership,
                    "min_voter_stake": cfg.min_voter_stake.to_string(),
                    "validators_only": cfg.validators_only,
                    "min_quorum_votes": cfg.min_quorum_votes,
                    "reward_per_counted_vote": cfg.reward_per_counted_vote.to_string(),
                    "pay_abstain": cfg.pay_abstain,
                    "administrator_count": cfg.administrator_accounts().len(),
                    "accepts_new_pending": cfg.accepts_new_pending(),
                    "pending_count": pending_count,
                    "review_window_blocks": cfg.review_window_blocks,
                    "source": source,
                }),
            )
        }
        "boing_getQaRegistry" => {
            let n = node.read().await;
            let reg = n.mempool.qa_registry();
            match serde_json::to_value(reg) {
                Ok(v) => rpc_ok(id, v),
                Err(e) => rpc_error(
                    id,
                    -32000,
                    format!("Failed to serialize QA registry: {}", e),
                ),
            }
        }
        "boing_qaPoolVote" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (tx_hex, voter_hex, vote_s, signed_hex) = match params {
                Some(v) if v.len() >= 4 => {
                    (v[0].clone(), v[1].clone(), v[2].clone(), Some(v[3].clone()))
                }
                Some(v) if v.len() >= 3 => (v[0].clone(), v[1].clone(), v[2].clone(), None),
                _ => {
                    return (StatusCode::OK, rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [tx_hash_hex, voter_hex, allow|reject|abstain] or [..., signed_vote_tx_hex]".into(),
                        ),
                    );
                }
            };
            let tx_hash = match parse_hash32_hex(&tx_hex) {
                Ok(h) => h,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let voter = match parse_account_id_hex(&voter_hex) {
                Ok(a) => a,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let vote = match parse_qa_pool_vote(&vote_s) {
                Ok(v) => v,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let public = {
                let n = node.read().await;
                n.qa_pool.governance_config().public_membership
            };
            if !public && !state.operator_authorized(headers) {
                return (StatusCode::OK, rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            if public {
                let Some(signed_hex) = signed_hex else {
                    return (StatusCode::OK, rpc_error(
                        id,
                        -32602,
                        "public_membership requires a 4th param: hex-encoded signed QaPoolVote transaction".into(),
                    ));
                };
                let bytes = match hex::decode(signed_hex.trim_start_matches("0x")) {
                    Ok(b) => b,
                    Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e.to_string())),
                };
                let signed: SignedTransaction = match SignedTransaction::from_bincode(&bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        return (
                            StatusCode::OK,
                            rpc_error(id, -32602, format!("invalid signed vote tx: {e}")),
                        )
                    }
                };
                node.read().await.refresh_tx_sig_policy();
                if signed.verify().is_err() {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "invalid vote transaction signature".into()),
                    );
                }
                if signed.tx.sender != voter {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "signed vote sender must equal voter_hex".into()),
                    );
                }
                let expected_kind = match vote {
                    QaPoolVote::Allow => QaPoolVoteKind::Allow,
                    QaPoolVote::Reject => QaPoolVoteKind::Reject,
                    QaPoolVote::Abstain => QaPoolVoteKind::Abstain,
                };
                match &signed.tx.payload {
                    TransactionPayload::QaPoolVote {
                        subject,
                        vote: kind,
                    } if *subject == tx_hash && *kind == expected_kind => {}
                    _ => {
                        return (
                            StatusCode::OK,
                            rpc_error(
                                id,
                                -32602,
                                "signed payload must be QaPoolVote matching tx_hash and vote"
                                    .into(),
                            ),
                        );
                    }
                }
                let gossip = signed.clone();
                let n = node.read().await;
                if let Err(e) = n.submit_transaction(signed) {
                    return (
                        StatusCode::OK,
                        match e {
                            MempoolError::InsufficientFee { have, need } => rpc_error_with_data(
                                id,
                                -32000,
                                format!("insufficient balance for fee: have {have}, need {need}"),
                                serde_json::json!({
                                    "reason": "insufficient_fee",
                                    "have": have.to_string(),
                                    "need": need.to_string(),
                                }),
                            ),
                            other => rpc_error(id, -32000, other.to_string()),
                        },
                    );
                }
                let _ = n.p2p.broadcast_signed_transaction(&gossip);
            }
            let n = node.read().await;
            match n.qa_pool_vote(tx_hash, voter, vote) {
                Ok(QaPoolVoteResult::Pending) => {
                    rpc_ok(id, serde_json::json!({ "outcome": "pending" }))
                }
                Ok(QaPoolVoteResult::Rejected) => {
                    rpc_ok(id, serde_json::json!({ "outcome": "reject" }))
                }
                Ok(QaPoolVoteResult::AllowedAdmitted) => rpc_ok(
                    id,
                    serde_json::json!({ "outcome": "allow", "mempool": true }),
                ),
                Ok(QaPoolVoteResult::AllowedAlreadyInMempool) => rpc_ok(
                    id,
                    serde_json::json!({ "outcome": "allow", "mempool": false, "duplicate": true }),
                ),
                Ok(QaPoolVoteResult::AllowedMempoolFailed(msg)) => rpc_ok(
                    id,
                    serde_json::json!({ "outcome": "allow", "mempool": false, "error": msg }),
                ),
                Err(PoolError::NotFound) => rpc_error(
                    id,
                    -32052,
                    "No pending QA pool item for that tx_hash.".into(),
                ),
                Err(PoolError::NotAdministrator) => rpc_error(
                    id,
                    -32053,
                    "Voter is not eligible to vote on this QA pool item.".into(),
                ),
                Err(e) => rpc_error(id, -32000, e.to_string()),
            }
        }
        "boing_operatorApplyQaPolicy" => {
            if !state.operator_authorized(headers) {
                return (StatusCode::OK, rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (reg_json, pool_json) = match params {
                Some(v) if v.len() >= 2 => (v[0].clone(), v[1].clone()),
                _ => {
                    return (StatusCode::OK, rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [qa_registry_json, qa_pool_config_json] (two JSON strings).".into(),
                        ),
                    );
                }
            };
            let registry = match rule_registry_from_json(reg_json.as_bytes()) {
                Ok(r) => r,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid qa_registry JSON: {}", e)),
                    );
                }
            };
            if let Err(e) = registry.validate() {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32602, format!("Invalid qa_registry: {}", e)),
                );
            }
            let pool_cfg = match qa_pool_config_from_json(pool_json.as_bytes()) {
                Ok(c) => c,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid qa_pool_config JSON: {}", e)),
                    );
                }
            };
            if let Err(e) = pool_cfg.validate() {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32602, format!("Invalid qa_pool_config: {}", e)),
                );
            }
            let mut n = node.write().await;
            n.set_qa_policy(registry, pool_cfg);
            info!("RPC: operator applied QA policy (registry + pool config)");
            rpc_ok(id, serde_json::json!({ "ok": true }))
        }
        "boing_getNetworkFeePolicy" => {
            let n = node.read().await;
            let p = n.executor.fee_policy();
            rpc_ok(id, fee_policy_json(p))
        }
        "boing_operatorApplyFeePolicy" => {
            if !state.operator_authorized(headers) {
                return (StatusCode::OK, rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let json = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [network_fee_config_json]".into(),
                        ),
                    );
                }
            };
            let policy = match network_fee_policy_from_json(json.as_bytes()) {
                Ok(p) => p,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            format!("Invalid network_fee_config JSON: {}", e),
                        ),
                    );
                }
            };
            if let Err(e) = policy.validate() {
                return (StatusCode::OK, rpc_error(id, -32602, e));
            }
            let mut n = node.write().await;
            n.set_fee_policy(policy);
            info!("RPC: operator applied network fee policy");
            rpc_ok(id, serde_json::json!({ "ok": true }))
        }
        "boing_governancePropose" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (key, value_json) = match params {
                Some(v) if v.len() >= 2 => (v[0].clone(), v[1].clone()),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [target_key, target_value_json] (two strings). Allowlisted keys: qa_registry, qa_pool_config, network_fee_config.".into(),
                        ),
                    );
                }
            };
            let mut n = node.write().await;
            match n.governance_propose(key, value_json.into_bytes()) {
                Ok(pid) => {
                    info!("RPC: governance propose id={pid}");
                    rpc_ok(id, serde_json::json!({ "ok": true, "id": pid }))
                }
                Err(e) => rpc_error(id, -32602, e.to_string()),
            }
        }
        "boing_governanceVote" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            // Params: [proposal_id, voter_hex, approve_bool, optional_weight_string]
            let params = match req.params {
                Some(p) => p,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [proposal_id, voter_hex, approve] (optional weight string)".into(),
                        ),
                    );
                }
            };
            let arr = match params.as_array() {
                Some(a) if a.len() >= 3 => a,
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [proposal_id, voter_hex, approve] (optional weight string)".into(),
                        ),
                    );
                }
            };
            let pid = match arr[0].as_u64() {
                Some(x) => x,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: proposal_id must be u64".into()),
                    );
                }
            };
            let voter_hex = match arr[1].as_str() {
                Some(s) => s,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: voter_hex must be a string".into(),
                        ),
                    );
                }
            };
            let voter = match parse_account_id_hex(voter_hex) {
                Ok(a) => a,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let approve = match arr[2].as_bool() {
                Some(b) => b,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: approve must be a bool".into()),
                    );
                }
            };
            let weight_override = if arr.len() >= 4 {
                if let Some(s) = arr[3].as_str() {
                    match s.parse::<u128>() {
                        Ok(w) => Some(w),
                        Err(_) => {
                            return (
                                StatusCode::OK,
                                rpc_error(
                                    id,
                                    -32602,
                                    "Invalid params: weight must be a decimal u128 string".into(),
                                ),
                            );
                        }
                    }
                } else if let Some(w) = arr[3].as_u64() {
                    Some(u128::from(w))
                } else {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: weight must be a decimal u128 string or number".into(),
                        ),
                    );
                }
            } else {
                None
            };
            let mut n = node.write().await;
            match n.governance_vote(pid, voter, approve, weight_override) {
                Ok(()) => {
                    let (yes, no, cast) = n.governance.tally(pid).unwrap_or((0, 0, 0));
                    let quorum = n.governance.quorum_met(pid).unwrap_or(false);
                    rpc_ok(
                        id,
                        serde_json::json!({
                            "ok": true,
                            "id": pid,
                            "approve_weight": yes.to_string(),
                            "reject_weight": no.to_string(),
                            "cast_weight": cast.to_string(),
                            "quorum_met": quorum,
                            "strict_quorum": n.governance.strict_quorum,
                        }),
                    )
                }
                Err(e) => rpc_error(id, -32602, e.to_string()),
            }
        }
        "boing_governanceAdvanceCooling" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let pid = match req
                .params
                .and_then(|p| serde_json::from_value::<Vec<u64>>(p).ok())
                .and_then(|v| v.first().copied())
            {
                Some(x) => x,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: expected [proposal_id]".into()),
                    );
                }
            };
            let mut n = node.write().await;
            match n.governance_advance_cooling(pid, std::time::SystemTime::now()) {
                Ok(()) => rpc_ok(
                    id,
                    serde_json::json!({ "ok": true, "id": pid, "phase": "cooling" }),
                ),
                Err(e) => rpc_error(id, -32602, e.to_string()),
            }
        }
        "boing_governanceAdvanceExecution" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let pid = match req
                .params
                .and_then(|p| serde_json::from_value::<Vec<u64>>(p).ok())
                .and_then(|v| v.first().copied())
            {
                Some(x) => x,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: expected [proposal_id]".into()),
                    );
                }
            };
            let mut n = node.write().await;
            match n.governance_advance_execution(pid, std::time::SystemTime::now()) {
                Ok(()) => rpc_ok(
                    id,
                    serde_json::json!({ "ok": true, "id": pid, "phase": "execution" }),
                ),
                Err(e) => rpc_error(id, -32602, e.to_string()),
            }
        }
        "boing_governanceExecute" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let pid = match req
                .params
                .and_then(|p| serde_json::from_value::<Vec<u64>>(p).ok())
                .and_then(|v| v.first().copied())
            {
                Some(x) => x,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: expected [proposal_id]".into()),
                    );
                }
            };
            let mut n = node.write().await;
            match n.governance_execute(pid, std::time::SystemTime::now()) {
                Ok((key, _)) => {
                    info!("RPC: governance execute id={pid} key={key}");
                    rpc_ok(
                        id,
                        serde_json::json!({ "ok": true, "id": pid, "target_key": key, "applied": true }),
                    )
                }
                Err(e) => rpc_error(id, -32602, e),
            }
        }
        "boing_governanceGetProposal" => {
            let pid = match req
                .params
                .and_then(|p| serde_json::from_value::<Vec<u64>>(p).ok())
                .and_then(|v| v.first().copied())
            {
                Some(x) => x,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: expected [proposal_id]".into()),
                    );
                }
            };
            let n = node.read().await;
            match n.governance_get(pid) {
                Some(p) => rpc_ok(id, governance_proposal_json(p)),
                None => rpc_ok(id, serde_json::Value::Null),
            }
        }
        "boing_governanceListProposals" => {
            let n = node.read().await;
            let list: Vec<serde_json::Value> = n
                .governance_list()
                .into_iter()
                .map(governance_proposal_json)
                .collect();
            rpc_ok(id, serde_json::json!({ "proposals": list }))
        }
        "boing_chainHeight" => {
            let n = node.read().await;
            let height = n.chain.height();
            rpc_ok(id, serde_json::json!(height))
        }
        "boing_health" => {
            // Read-only P2P snapshot first (no node lock held while the swarm task answers).
            let p2p_handle = node.read().await.p2p.clone();
            let p2p_status = p2p_handle.status().await;
            let n = node.read().await;
            let (storage_tree_v2_activation_height, receipt_retention_blocks) =
                protocol_params_json(&n);
            let chain_id = std::env::var("BOING_CHAIN_ID")
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok());
            let chain_name = std::env::var("BOING_CHAIN_NAME")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            rpc_ok(
                id,
                serde_json::json!({
                    "ok": true,
                    "storage_tree_v2_activation_height": storage_tree_v2_activation_height,
                    "account_tree_v3_activation_height": gate_heights_json(&n).0,
                    "vm_hardening_activation_height": gate_heights_json(&n).1,
                    "equivocation_slash_activation_height": consensus_fix_gates_json(&n).0,
                    "vm_jump_strict_activation_height": consensus_fix_gates_json(&n).1,
                    "qa_canonical_activation_height": qa_canonical_gate_json(&n),
                    "execution_safety_activation_height": n.executor.vm().execution_safety_from(),
                    "blake3_opcode_activation_height": m6_activation_gates_json(&n).0,
                    "governance_consensus_tx_activation_height": m6_activation_gates_json(&n).1,
                    "liveness_slash_activation_height": liveness_slash_activation_json(&n),
                    "bridge_activation_height": bridge_activation_json(&n),
                    "receipt_retention_blocks": receipt_retention_blocks,
                    "client_version": format!("boing-node/{}", env!("CARGO_PKG_VERSION")),
                    "chain_id": chain_id,
                    "chain_name": chain_name,
                    "head_height": n.chain.height(),
                    "p2p": {
                        "peer_count": p2p_status.connected_peers,
                        "bootnodes": p2p_status.bootnodes,
                        "bootnodes_connected": p2p_status.bootnodes_connected,
                    },
                    "tx_signing": tx_signing_info(&n),
                    "native_currency": native_currency_json(&n),
                    "client_hints": client_version_hints(),
                    "rpc_surface": rpc_surface_capabilities(state),
                    "rpc_metrics": rpc_metrics_snapshot(state),
                }),
            )
        }
        "boing_clientVersion" => rpc_ok(
            id,
            serde_json::Value::String(format!("boing-node/{}", env!("CARGO_PKG_VERSION"))),
        ),
        "boing_rpcSupportedMethods" => rpc_ok(
            id,
            serde_json::Value::Array(
                BOING_RPC_SUPPORTED_METHODS
                    .iter()
                    .map(|s| serde_json::Value::String((*s).to_string()))
                    .collect(),
            ),
        ),
        "boing_getAccountTransactions" => {
            // Params: [hex_account] or [hex_account, { "cursor"?: "<height>:<index>", "limit"?: n }]
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok())
                .unwrap_or_default();
            let Some(acct_hex) = params.first().and_then(|v| v.as_str()) else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [hex_account, {cursor?, limit?}]".into(),
                    ),
                );
            };
            let account = match parse_account_id_hex(acct_hex) {
                Ok(a) => a,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let opts = params.get(1);
            let limit = opts
                .and_then(|o| o.get("limit"))
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .unwrap_or(crate::account_tx_index::DEFAULT_LIMIT);
            let cursor = match opts.and_then(|o| o.get("cursor")).filter(|v| !v.is_null()) {
                None => None,
                Some(v) => match v.as_str().and_then(crate::account_tx_index::parse_cursor) {
                    Some(c) => Some(c),
                    None => {
                        return (
                            StatusCode::OK,
                            rpc_error(
                                id,
                                -32602,
                                "Invalid cursor: expected \"<height>:<index>\"".into(),
                            ),
                        );
                    }
                },
            };
            let n = node.read().await;
            let key = n.account_tx_cache_key;
            rpc_ok(
                id,
                crate::account_tx_index::account_transactions_json(
                    &n, key, &account, cursor, limit,
                ),
            )
        }
        "boing_getValidators" => {
            let n = node.read().await;
            rpc_ok(id, n.validators_report())
        }
        "boing_resolveName" | "boing_reverseName" | "boing_getNameInfo" | "boing_checkNames"
        | "boing_namesOwnedBy" => {
            let params = req
                .params
                .clone()
                .unwrap_or(serde_json::Value::Array(vec![]));
            let n = node.read().await;
            match n.names_rpc(req.method.as_str(), &params) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_getBlob"
        | "boing_getBlobMeta"
        | "boing_getBlobAccess"
        | "boing_getMediaBlobParams"
        | "boing_getBlobDasSample"
        | "boing_getBlobDasLightClientBatch"
        | "boing_putBlobSampleOffer"
        | "boing_listBlobSampleOffers"
        | "boing_matchBlobSampleOffer"
        | "boing_quoteBlobSampleSettle"
        | "boing_verifyBlobDasSuccinctProof"
        | "boing_getLeaderVrfOutput"
        | "boing_listSmtBlobSampleOffers"
        | "boing_listBlobSampleServeChallenges"
        | "boing_getBlobSampleServeChallenge"
        | "boing_getBlobDasSuccinctProofPlan"
        | "boing_listBlsDualKeys"
        | "boing_verifyBlsAggregate"
        | "boing_verifyBlsAggregateResolve" => {
            // The node-local sample-offer book is an unauthenticated disk write otherwise (each call
            // rewrites `sample_offers.bin`; 1,024 slots can be squatted). Gate it like other operator
            // writes. With no `BOING_OPERATOR_RPC_TOKEN` configured the method is rejected (fail closed).
            if req.method == "boing_putBlobSampleOffer" && !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            // L2: DAS sample/batch paths leak chunk bytes — same gate as `boing_getBlob` when auth required.
            let blob_auth_methods = [
                "boing_getBlob",
                "boing_getBlobDasSample",
                "boing_getBlobDasLightClientBatch",
            ];
            if blob_auth_methods.contains(&req.method.as_str()) && state.blob_get_require_auth {
                let params = req
                    .params
                    .clone()
                    .unwrap_or(serde_json::Value::Array(vec![]));
                let n = node.read().await;
                let tip = n.chain.height();
                let blob_id = params
                    .get(0)
                    .and_then(|v| v.as_str())
                    .or_else(|| params.get("blobId").and_then(|v| v.as_str()))
                    .or_else(|| params.get("id").and_then(|v| v.as_str()))
                    .and_then(boing_primitives::parse_media_blob_id);
                let denied = match (blob_id, n.media_blob_store()) {
                    (Some(bid), Some(store)) => {
                        !state.blob_download_authorized_for(headers, &bid, tip, store)
                    }
                    _ => {
                        state.blob_download_auth_configured()
                            && !state.blob_download_secret_authorized(headers)
                            || boing_primitives::phase34_blob_acl_active_at_tip(tip)
                                && !state.blob_download_secret_authorized(headers)
                    }
                };
                if denied {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32057,
                            "Blob download authentication required: operator/download token or Phase 34 proof headers (BOING_BLOB_GET_REQUIRE_AUTH)."
                                .into(),
                        ),
                    );
                }
                if req.method == "boing_getBlob" {
                    drop(n);
                    return match get_blob_off_node_lock(node, &params).await {
                        Ok(v) => (StatusCode::OK, rpc_ok(id, v)),
                        Err((code, msg)) => (StatusCode::OK, rpc_error(id, code, msg)),
                    };
                }
                match n.media_blobs_rpc(req.method.as_str(), &params) {
                    Ok(v) => return (StatusCode::OK, rpc_ok(id, v)),
                    Err((code, msg)) => return (StatusCode::OK, rpc_error(id, code, msg)),
                }
            }
            let params = req
                .params
                .clone()
                .unwrap_or(serde_json::Value::Array(vec![]));
            if req.method == "boing_getBlob" {
                return match get_blob_off_node_lock(node, &params).await {
                    Ok(v) => (StatusCode::OK, rpc_ok(id, v)),
                    Err((code, msg)) => (StatusCode::OK, rpc_error(id, code, msg)),
                };
            }
            let n = node.read().await;
            match n.media_blobs_rpc(req.method.as_str(), &params) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_registerBlsDualKey" => {
            if !state.operator_authorized(headers) {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32057,
                        "Operator authentication required: set X-Boing-Operator to match the node's BOING_OPERATOR_RPC_TOKEN."
                            .into(),
                    ),
                );
            }
            let params = req.params.unwrap_or(serde_json::Value::Null);
            let (account_hex, pk_hex, pop_hex, chain_id_param) = match &params {
                serde_json::Value::Array(arr) if arr.len() >= 3 => (
                    arr[0].as_str().unwrap_or("").to_string(),
                    arr[1].as_str().unwrap_or("").to_string(),
                    arr[2].as_str().unwrap_or("").to_string(),
                    arr.get(3).and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    }),
                ),
                serde_json::Value::Object(map) => (
                    map.get("accountId")
                        .or_else(|| map.get("account"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    map.get("blsPubkey")
                        .or_else(|| map.get("blsPublicKey"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    map.get("blsPop")
                        .or_else(|| map.get("popSignature"))
                        .or_else(|| map.get("pop"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    map.get("chainId").and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    }),
                ),
                _ => (String::new(), String::new(), String::new(), None),
            };
            if account_hex.is_empty() || pk_hex.is_empty() {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [accountId, blsPubkey, blsPop, chainId?] or {accountId, blsPubkey, blsPop, chainId?}"
                            .into(),
                    ),
                );
            }
            if pop_hex.is_empty() && boing_primitives::PHASE28_BLS_POP_REQUIRED {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "blsPop required (Phase 28 BLS dual-key proof-of-possession)".into(),
                    ),
                );
            }
            let acct_bytes = match hex::decode(account_hex.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => {
                    let mut a = [0u8; 32];
                    a.copy_from_slice(&b);
                    a
                }
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "accountId must be 32-byte hex".into()),
                    );
                }
            };
            let pk_bytes = match hex::decode(pk_hex.trim_start_matches("0x")) {
                Ok(b) => b,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("blsPubkey hex: {e}")),
                    );
                }
            };
            let pk = match boing_primitives::phase27_parse_bls_pubkey(&pk_bytes) {
                Ok(pk) => pk,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("invalid blsPubkey: {e}")),
                    );
                }
            };
            let pop_bytes = match hex::decode(pop_hex.trim_start_matches("0x")) {
                Ok(b) => b,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("blsPop hex: {e}")),
                    );
                }
            };
            let pop = match boing_primitives::BlsSignatureG2::try_from_slice(&pop_bytes) {
                Ok(s) => s,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("invalid blsPop: {e}")),
                    );
                }
            };
            let mut n = node.write().await;
            let chain_id = chain_id_param.or_else(|| {
                crate::network_preset::effective_chain_id(n.executor.execution_history())
            });
            let Some(chain_id) = chain_id else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "chainId required for BLS dual-key PoP (pass chainId or set BOING_CHAIN_ID / network history)"
                            .into(),
                    ),
                );
            };
            match n.register_bls_dual_key_with_pop(
                chain_id,
                boing_primitives::AccountId(acct_bytes),
                pk,
                &pop,
            ) {
                Ok(()) => rpc_ok(
                    id,
                    serde_json::json!({
                        "ok": true,
                        "accountId": format!("0x{}", hex::encode(acct_bytes)),
                        "blsPubkey": format!("0x{}", hex::encode(pk.as_bytes())),
                        "chainId": chain_id,
                        "popVerified": true,
                        "count": n.bls_dual_key_registry.len(),
                        "file": boing_primitives::PHASE28_BLS_DUAL_KEY_REGISTRY_FILE,
                        "liveTx32StillEd25519": true,
                    }),
                ),
                Err(e) => rpc_error(id, -32000, e.to_string()),
            }
        }
        "boing_getSyncState" => {
            let n = node.read().await;
            let head_height = n.chain.height();
            let latest_block_hash = n.chain.latest_hash();
            rpc_ok(
                id,
                serde_json::json!({
                    "head_height": head_height,
                    "finalized_height": head_height,
                    "latest_block_hash": format!("0x{}", hex::encode(latest_block_hash.0)),
                }),
            )
        }
        "boing_getNetworkInfo" => {
            let n = node.read().await;
            let head_height = n.chain.height();
            let latest_block_hash = n.chain.latest_hash();
            let chain_id = std::env::var("BOING_CHAIN_ID")
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok());
            // Genesis can be identical across resets. Block one anchors the actual history.
            let instance_id = chain_id.and_then(|cid| {
                n.block_by_height(1)
                    .map(|b| format!("{}:0x{}", cid, hex::encode(b.hash().0)))
            });
            let chain_name = std::env::var("BOING_CHAIN_NAME")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let agg = &n.native_aggregates;
            let (storage_tree_v2_activation_height, receipt_retention_blocks) =
                protocol_params_json(&n);
            rpc_ok(
                id,
                serde_json::json!({
                    "storage_tree_v2_activation_height": storage_tree_v2_activation_height,
                    "account_tree_v3_activation_height": gate_heights_json(&n).0,
                    "vm_hardening_activation_height": gate_heights_json(&n).1,
                    "equivocation_slash_activation_height": consensus_fix_gates_json(&n).0,
                    "vm_jump_strict_activation_height": consensus_fix_gates_json(&n).1,
                    "qa_canonical_activation_height": qa_canonical_gate_json(&n),
                    "execution_safety_activation_height": n.executor.vm().execution_safety_from(),
                    "blake3_opcode_activation_height": m6_activation_gates_json(&n).0,
                    "governance_consensus_tx_activation_height": m6_activation_gates_json(&n).1,
                    "liveness_slash_activation_height": liveness_slash_activation_json(&n),
                    "bridge_activation_height": bridge_activation_json(&n),
                    "receipt_retention_blocks": receipt_retention_blocks,
                    "chain_id": chain_id,
                    "instance_id": instance_id,
                    "chain_name": chain_name,
                    "head_height": head_height,
                    // Tip after quorum commit; not a separate finality gadget (audit #61 item 21).
                    "finalized_height": head_height,
                    "latest_block_hash": format!("0x{}", hex::encode(latest_block_hash.0)),
                    "target_block_time_secs": BLOCK_TIME_SECS,
                    "client_version": format!("boing-node/{}", env!("CARGO_PKG_VERSION")),
                    "consensus": {
                        "validator_count": n.consensus.num_validators(),
                        "model": if n.consensus_v2_active() {
                            "locked_two_phase_bft"
                        } else {
                            "single_round_quorum_commit"
                        },
                        "finality": if n.consensus_v2_active() {
                            "commit_certificate"
                        } else {
                            "quorum_commit_tip"
                        },
                        "consensus_v2_activation_height": n.consensus_v2_from(),
                    },
                    "native_currency": native_currency_json(&n),
                    "chain_native": {
                        "account_count": agg.account_count,
                        "total_balance": agg.total_balance.to_string(),
                        "total_stake": agg.total_stake.to_string(),
                        "total_native_held": agg.total_native_held.to_string(),
                        "as_of_height": head_height,
                    },
                    "treasury": {
                        "account": format!("0x{}", PROTOCOL_TREASURY_HEX),
                        "balance": n.state.get(&PROTOCOL_TREASURY).map(|s| s.balance).unwrap_or(0).to_string(),
                        "fee_policy": fee_policy_json(n.executor.fee_policy()),
                    },
                    "developer": network_info_developer_hints(),
                    "client_hints": client_version_hints(),
                    "rpc_surface": rpc_surface_capabilities(state),
                    "end_user": end_user_network_hints(),
                    "rpc": {
                        "not_available": ["staking_apy"],
                        "not_available_note": "This JSON-RPC surface does not expose staking APY. Chain-wide sums of committed account balances and stakes are in chain_native (not circulating supply or treasury totals). Per-account balance and stake are available via boing_getAccount. For APY or custom supply definitions, use protocol metrics or indexers."
                    }
                }),
            )
        }
        "boing_getRpcMethodCatalog" => {
            let root = developer_api_document();
            let cat = root
                .get("method_catalog")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            rpc_ok(id, cat)
        }
        "boing_getRpcOpenApi" => {
            let root = developer_api_document();
            let oa = root
                .get("openapi")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            rpc_ok(id, oa)
        }
        "boing_getBalance" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_account = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_account_id]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_account.trim_start_matches("0x")) {
                Ok(bytes) if bytes.len() == 32 => {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&bytes);
                    let account_id = boing_primitives::AccountId(arr);
                    let n = node.read().await;
                    let balance = n.state.get(&account_id).map(|s| s.balance).unwrap_or(0);
                    let head = n.chain.height();
                    rpc_ok(
                        id,
                        serde_json::json!({
                            "balance": balance.to_string(),
                            "balance_boing": format_native_at(&n, head, balance),
                            "decimals": n.executor.denomination_at(head).decimals(),
                        }),
                    )
                }
                _ => rpc_error(
                    id,
                    -32602,
                    "Invalid account id: expected 32 bytes hex".into(),
                ),
            }
        }
        "boing_getAccount" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_account = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_account_id]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_account.trim_start_matches("0x")) {
                Ok(bytes) if bytes.len() == 32 => {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&bytes);
                    let account_id = boing_primitives::AccountId(arr);
                    let n = node.read().await;
                    let head = n.chain.height();
                    let s = n.state.get(&account_id).cloned().unwrap_or_default();
                    rpc_ok(
                        id,
                        serde_json::json!({
                            "balance": s.balance.to_string(),
                            "nonce": s.nonce,
                            "stake": s.stake.to_string(),
                            "pending_unbond": s.pending_unbond.to_string(),
                            "unbond_unlock_height": s.unbond_unlock_height,
                            "balance_boing": format_native_at(&n, head, s.balance),
                            "stake_boing": format_native_at(&n, head, s.stake),
                            "pending_unbond_boing": format_native_at(&n, head, s.pending_unbond),
                            "decimals": n.executor.denomination_at(head).decimals(),
                        }),
                    )
                }
                _ => rpc_error(
                    id,
                    -32602,
                    "Invalid account id: expected 32 bytes hex".into(),
                ),
            }
        }
        "boing_getContractCode" => {
            // Read-only: deployed bytecode + BLAKE3 code hash (the `code_hash` folded into the account leaf).
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_contract = match params.as_ref().and_then(|v| v.first()) {
                Some(h) => h.clone(),
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_contract_id]".into(),
                        ),
                    );
                }
            };
            let contract_bytes = match hex::decode(hex_contract.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => b,
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid contract id: expected 32 bytes hex".into(),
                        ),
                    )
                }
            };
            let mut contract_arr = [0u8; 32];
            contract_arr.copy_from_slice(&contract_bytes);
            let contract_id = boing_primitives::AccountId(contract_arr);
            let n = node.read().await;
            match n.state.get_contract_code(&contract_id) {
                Some(code) if !code.is_empty() => {
                    let hash = boing_state::hash_contract_code(code);
                    rpc_ok(
                        id,
                        serde_json::json!({
                            "bytecode": format!("0x{}", hex::encode(code)),
                            "code_hash": format!("0x{}", hex::encode(hash.as_bytes())),
                            "size": code.len(),
                        }),
                    )
                }
                _ => rpc_ok(id, serde_json::Value::Null),
            }
        }
        "boing_getContractStorage" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (hex_contract, hex_key) = match params.as_ref() {
                Some(v) if v.len() >= 2 => (v[0].clone(), v[1].clone()),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_contract_id, hex_storage_key]".into(),
                        ),
                    );
                }
            };
            let contract_bytes = match hex::decode(hex_contract.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => b,
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid contract id: expected 32 bytes hex".into(),
                        ),
                    )
                }
            };
            let key_bytes = match hex::decode(hex_key.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => b,
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid storage key: expected 32 bytes hex".into(),
                        ),
                    )
                }
            };
            let mut contract_arr = [0u8; 32];
            contract_arr.copy_from_slice(&contract_bytes);
            let mut key_arr = [0u8; 32];
            key_arr.copy_from_slice(&key_bytes);
            let contract_id = boing_primitives::AccountId(contract_arr);
            let n = node.read().await;
            let word = n.state.get_contract_storage(&contract_id, &key_arr);
            rpc_ok(
                id,
                serde_json::json!({
                    "value": format!("0x{}", hex::encode(word)),
                }),
            )
        }
        "boing_getVestingSchedule" => {
            let schedule_id = req.params.as_ref().and_then(|p| match p {
                serde_json::Value::Array(a) if a.len() == 1 => match &a[0] {
                    serde_json::Value::Number(n) => n.as_u64(),
                    serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
                    _ => None,
                },
                _ => None,
            });
            let Some(schedule_id) = schedule_id else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [schedule_id] (u64)".into(),
                    ),
                );
            };
            let n = node.read().await;
            let head = n.chain.height();
            let now = n
                .chain
                .get_block_by_height(head)
                .map(|b| b.header.timestamp)
                .unwrap_or(0);
            let count = boing_execution::vesting_schedule_count(&n.state);
            let active_from = n.executor.vm().vesting_from();
            let schedule = boing_execution::read_vesting_schedule(&n.state, schedule_id).map(|s| {
                let unlocked = s.terms.unlocked_amount(s.amount, now);
                serde_json::json!({
                    "id": s.id,
                    "beneficiary": format!("0x{}", hex::encode(s.beneficiary.0)),
                    "creator": format!("0x{}", hex::encode(s.creator.0)),
                    "amount": s.amount.to_string(),
                    "amount_boing": format_native_at(&n, head, s.amount),
                    "claimed": s.claimed.to_string(),
                    "unlocked": unlocked.to_string(),
                    "claimable": unlocked.saturating_sub(s.claimed).to_string(),
                    "locked": s.amount.saturating_sub(unlocked).to_string(),
                    "first_unlock_time": s.terms.first_unlock_time,
                    "period_secs": s.terms.period_secs,
                    "period_count": s.terms.period_count,
                    "steps_unlocked": s.terms.steps_unlocked(now),
                    "next_unlock_time": s.terms.next_unlock_time(now),
                    "end_time": s.terms.end_time(),
                })
            });
            rpc_ok(
                id,
                serde_json::json!({
                    "schedule": schedule,
                    "schedule_count": count,
                    "escrow": format!("0x{}", hex::encode(boing_primitives::vesting_escrow_account().0)),
                    "as_of_height": head,
                    "as_of_timestamp": now,
                    "active_from_height": active_from,
                }),
            )
        }
        "boing_getMultisig" => {
            // [multisig_account_hex] or [multisig_account_hex, { "proposals": "open" | "all" }]
            let parsed = req.params.as_ref().and_then(|p| match p {
                serde_json::Value::Array(a) if !a.is_empty() && a.len() <= 2 => {
                    let ms = a[0].as_str().and_then(|s| parse_account_id_hex(s).ok())?;
                    let all = match a.get(1) {
                        None => false,
                        Some(o) => match o.get("proposals").and_then(|v| v.as_str()) {
                            None | Some("open") => false,
                            Some("all") => true,
                            Some(_) => return None,
                        },
                    };
                    Some((ms, all))
                }
                _ => None,
            });
            let Some((ms, include_closed)) = parsed else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [multisig_account_hex] or [multisig_account_hex, { proposals: \"open\" | \"all\" }]".into(),
                    ),
                );
            };
            let n = node.read().await;
            rpc_ok(id, multisig_json(&n, &ms, include_closed))
        }
        "boing_getBridgeStatus" => {
            let n = node.read().await;
            rpc_ok(id, bridge_status_json(&n))
        }
        "boing_getStakingRewardPool" => {
            let n = node.read().await;
            rpc_ok(id, staking_reward_pool_json(&n))
        }
        "boing_getStakingRewardPoolSettlement" => {
            let index = req.params.as_ref().and_then(|p| match p {
                serde_json::Value::Array(a) if a.len() == 1 => match &a[0] {
                    serde_json::Value::Number(n) => n.as_u64(),
                    serde_json::Value::String(s) => s.trim().parse::<u64>().ok(),
                    _ => None,
                },
                _ => None,
            });
            let Some(index) = index else {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "Invalid params: expected [settlement_index] (u64, 0-based)".into(),
                    ),
                );
            };
            let n = node.read().await;
            let head = n.chain.height();
            let settlement = boing_tokenomics::reward_pool_settlement(&n.state, index)
                .map(|r| reward_pool_settlement_json(&n, head, &r));
            rpc_ok(
                id,
                serde_json::json!({
                    "settlement": settlement,
                    "settlement_count": boing_tokenomics::reward_pool_settlement_count(&n.state),
                    "as_of_height": head,
                }),
            )
        }
        "boing_getTokenMetadata" => {
            let n = node.read().await;
            match crate::token_metadata::get_token_metadata(
                crate::token_metadata::global_index(),
                &n.state,
                &n.receipts,
                &n.chain,
                &req.params,
            ) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_listTokens" => {
            let n = node.read().await;
            match crate::token_metadata::list_tokens(
                crate::token_metadata::global_index(),
                &n.state,
                &n.receipts,
                &n.chain,
                &req.params,
            ) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_getDexToken" => {
            let n = node.read().await;
            match crate::native_dex_discovery::get_dex_token(
                &n.state,
                &n.receipts,
                &n.chain,
                &req.params,
            ) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_listDexPools" => {
            let n = node.read().await;
            match crate::native_dex_discovery::list_dex_pools(
                &n.state,
                &n.receipts,
                &n.chain,
                &req.params,
            ) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_listDexTokens" => {
            let n = node.read().await;
            match crate::native_dex_discovery::list_dex_tokens(
                &n.state,
                &n.receipts,
                &n.chain,
                &req.params,
            ) {
                Ok(v) => rpc_ok(id, v),
                Err((code, msg)) => rpc_error(id, code, msg),
            }
        }
        "boing_getAccountProof" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_account = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_account_id]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_account.trim_start_matches("0x")) {
                Ok(bytes) if bytes.len() == 32 => {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&bytes);
                    let account_id = boing_primitives::AccountId(arr);
                    // Release the read guard before serializing the owned path.
                    let proof = node.read().await.state.cached_account_proof(&account_id);
                    let proof = match proof {
                        Ok(value) => value,
                        Err(reason) => {
                            return (StatusCode::OK, rpc_error(id, -32000, reason.into()))
                        }
                    };
                    if let Some(proof) = proof {
                        match bincode::serialize(&proof) {
                            Ok(ser) => rpc_ok(
                                id,
                                serde_json::json!({
                                    "proof": hex::encode(ser),
                                    "root": hex::encode(proof.root.0),
                                    "value_hash": hex::encode(proof.value_hash.0)
                                }),
                            ),
                            Err(e) => rpc_error(id, -32000, format!("Serialization error: {}", e)),
                        }
                    } else {
                        rpc_error(id, -32000, "Account not found".into())
                    }
                }
                _ => rpc_error(
                    id,
                    -32602,
                    "Invalid account id: expected 32 bytes hex".into(),
                ),
            }
        }
        "boing_verifyAccountProof" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (hex_proof, hex_root) = match params {
                Some(v) if v.len() >= 2 => (v[0].clone(), v[1].clone()),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_proof, hex_state_root]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_proof.trim_start_matches("0x")) {
                Ok(bytes) => match bincode::deserialize::<boing_state::MerkleProof>(&bytes) {
                    Ok(proof) => {
                        let root_bytes = hex::decode(hex_root.trim_start_matches("0x")).ok();
                        let expected_root = root_bytes
                            .as_ref()
                            .and_then(|b| boing_primitives::Hash::from_slice(b));
                        let valid = expected_root
                            .map(|r| proof.verify() && proof.root == r)
                            .unwrap_or(proof.verify());
                        rpc_ok(id, serde_json::json!({ "valid": valid }))
                    }
                    Err(e) => rpc_error(id, -32602, format!("Invalid proof: {}", e)),
                },
                Err(e) => rpc_error(id, -32602, format!("Invalid hex: {}", e)),
            }
        }
        "boing_simulateTransaction" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_tx = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_signed_tx]".into(),
                        ),
                    )
                }
            };
            match hex::decode(hex_tx.trim_start_matches("0x")) {
                Ok(bytes) => match SignedTransaction::from_bincode(&bytes) {
                    Ok(signed) => {
                        let (mut state_copy, vm, exec_ctx, fee_policy, fee_denom, gas_limit_ok) = {
                            let n = node.read().await;
                            let h = n.chain.height();
                            let ts = n
                                .chain
                                .get_block_by_height(h)
                                .map(|b| b.header.timestamp)
                                .unwrap_or(0);
                            let mut snapshot = n.state.snapshot();
                            // Pin the consensus set like block production does, so txs whose
                            // rules depend on it (BridgeClaimFromBase, ReportLiveness) simulate
                            // the way they will execute.
                            snapshot.set_slash_appeal_resolvers(Some(
                                n.consensus.validators().to_vec(),
                            ));
                            (
                                snapshot,
                                n.admission_vm(),
                                // The tx would land in the next block: simulate at its height (fee
                                // denomination and height-gated rules, e.g. native value, match).
                                boing_execution::VmExecutionContext {
                                    block_height: h.saturating_add(1),
                                    block_timestamp: ts,
                                    native_value: false, // set by the VM from the height
                                    vm_hardening: false,
                                    blake3_opcode: false,
                                    jump_strict: false,
                                    qa_canonical: false,
                                    execution_safety: false,
                                },
                                n.executor.fee_policy().clone(),
                                n.executor.denomination_at(h.saturating_add(1)),
                                n.executor.vm_gas_upfront_active(h.saturating_add(1)),
                            )
                        };
                        let sug = signed.tx.suggested_parallel_access_list();
                        let covers = signed.tx.access_list_covers_parallel_suggestion();
                        let call_gas_limit = vm.call_gas_limit();
                        match vm
                            .execute_with_context_metered_limit(
                                &signed.tx,
                                &mut state_copy,
                                exec_ctx,
                                signed.gas_limit,
                            )
                            .0
                        {
                            Ok(out) => {
                                // Network fee for this tx if included in the next block (ledger units).
                                let protocol_fee = boing_tokenomics::network_fee_amount_in(
                                    out.gas_used,
                                    &signed.tx.payload,
                                    &fee_policy,
                                    fee_denom,
                                );
                                let tip = signed.priority_tip;
                                let fee = protocol_fee.saturating_add(tip);
                                rpc_ok(
                                    id,
                                    serde_json::json!({
                                        "gas_used": out.gas_used,
                                        "success": true,
                                        "return_data": format!("0x{}", hex::encode(&out.return_data)),
                                        "logs": execution_logs_to_json(&out.logs),
                                        "suggested_access_list": access_list_to_json(&sug),
                                        "access_list_covers_suggestion": covers,
                                        "network_fee": fee.to_string(),
                                        "protocol_fee": protocol_fee.to_string(),
                                        "priority_tip": tip.to_string(),
                                        "network_fee_decimals": fee_denom.decimals(),
                                        "gas_limit_supported": gas_limit_ok,
                                        "suggested_gas_limit": suggested_gas_limit(
                                            &signed.tx.payload,
                                            out.gas_used,
                                            call_gas_limit,
                                        ),
                                    }),
                                )
                            }
                            Err(e) => rpc_ok(
                                id,
                                serde_json::json!({
                                    "gas_used": 0,
                                    "success": false,
                                    "error": format!("{}", e),
                                    "return_data": "0x",
                                    "logs": serde_json::json!([]),
                                    "suggested_access_list": access_list_to_json(&sug),
                                    "access_list_covers_suggestion": covers,
                                }),
                            ),
                        }
                    }
                    Err(e) => rpc_error(id, -32602, format!("Invalid transaction: {}", e)),
                },
                Err(e) => rpc_error(id, -32602, format!("Invalid hex: {}", e)),
            }
        }
        "boing_simulateContractCall" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok());
            let arr = match params {
                Some(ref v) if v.len() >= 2 => v,
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [contract_hex, calldata_hex, sender_hex?, at_block?]"
                                .into(),
                        ),
                    );
                }
            };
            let contract_hex = match arr[0].as_str() {
                Some(s) => s,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "contract must be a hex string (32-byte AccountId)".into(),
                        ),
                    );
                }
            };
            let contract = match parse_account_id_hex(contract_hex) {
                Ok(c) => c,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid contract: {}", e)),
                    );
                }
            };
            let calldata_hex = match arr[1].as_str() {
                Some(s) => s,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "calldata must be a hex string".into()),
                    );
                }
            };
            let calldata = match hex::decode(calldata_hex.trim_start_matches("0x")) {
                Ok(b) if b.len() <= SIMULATE_CONTRACT_CALL_MAX_CALLDATA_LEN => b,
                Ok(_) => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            format!(
                                "calldata exceeds max length {} bytes",
                                SIMULATE_CONTRACT_CALL_MAX_CALLDATA_LEN
                            ),
                        ),
                    );
                }
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid calldata hex: {}", e)),
                    );
                }
            };
            let sender = if arr.len() >= 3 && !arr[2].is_null() {
                let sh = match arr[2].as_str() {
                    Some(s) => s,
                    None => {
                        return (
                            StatusCode::OK,
                            rpc_error(
                                id,
                                -32602,
                                "sender must be a hex string or JSON null".into(),
                            ),
                        );
                    }
                };
                match parse_account_id_hex(sh) {
                    Ok(s) => s,
                    Err(e) => {
                        return (
                            StatusCode::OK,
                            rpc_error(id, -32602, format!("Invalid sender: {}", e)),
                        );
                    }
                }
            } else {
                zero_simulate_sender()
            };
            let at_block_param = arr.get(3);

            let n = node.read().await;
            let tip_height = n.chain.height();
            if let Err(msg) = parse_at_block_for_simulate_contract_call(at_block_param, tip_height)
            {
                return (StatusCode::OK, rpc_error(id, -32602, msg));
            }
            let ts = n
                .chain
                .get_block_by_height(tip_height)
                .map(|b| b.header.timestamp)
                .unwrap_or(0);
            let mut state_copy = n.state.snapshot();
            let z = zero_simulate_sender();
            if sender == z {
                if state_copy.get(&z).is_none() {
                    state_copy.insert(Account {
                        id: z,
                        state: AccountState {
                            balance: 0,
                            nonce: 0,
                            stake: 0,
                            ..Default::default()
                        },
                    });
                }
            } else if state_copy.get(&sender).is_none() {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        "sender account not found in committed state (use 32-byte zero sender or omit sender for read-only simulation)"
                            .into(),
                    ),
                );
            }
            let nonce = state_copy.get(&sender).map(|a| a.nonce).unwrap_or(0);
            let tx_base = Transaction {
                nonce,
                sender,
                payload: TransactionPayload::ContractCall { contract, calldata },
                access_list: AccessList::default(),
            };
            let access_list = tx_base.suggested_parallel_access_list();
            let tx = Transaction {
                access_list,
                ..tx_base
            };
            let sug = tx.suggested_parallel_access_list();
            let covers = tx.access_list_covers_parallel_suggestion();
            let vm = n.admission_vm();
            let exec_ctx = boing_execution::VmExecutionContext {
                block_height: tip_height,
                block_timestamp: ts,
                native_value: false, // set by the VM from the height
                vm_hardening: false,
                blake3_opcode: false,
                jump_strict: false,
                qa_canonical: false,
                execution_safety: false,
            };
            let gas_limit_ok = n.executor.vm_gas_upfront_active(tip_height);
            drop(n);
            match vm.execute_with_context(&tx, &mut state_copy, exec_ctx) {
                Ok(out) => rpc_ok(
                    id,
                    serde_json::json!({
                        "gas_used": out.gas_used,
                        "success": true,
                        "return_data": format!("0x{}", hex::encode(&out.return_data)),
                        "logs": execution_logs_to_json(&out.logs),
                        "suggested_access_list": access_list_to_json(&sug),
                        "access_list_covers_suggestion": covers,
                        "gas_limit_supported": gas_limit_ok,
                        "suggested_gas_limit": suggested_gas_limit(
                            &tx.payload,
                            out.gas_used,
                            vm.call_gas_limit(),
                        ),
                    }),
                ),
                Err(e) => rpc_ok(
                    id,
                    serde_json::json!({
                        "gas_used": 0,
                        "success": false,
                        "error": format!("{}", e),
                        "return_data": "0x",
                        "logs": serde_json::json!([]),
                        "suggested_access_list": access_list_to_json(&sug),
                        "access_list_covers_suggestion": covers,
                    }),
                ),
            }
        }
        "boing_getBlockByHeight" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok());
            let height = match params.as_ref() {
                Some(v) if !v.is_empty() => v[0].as_u64(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                                "Invalid params: expected [height] or [height, include_receipts] or [height, include_receipts, include_code]"
                                    .into(),
                        ),
                    );
                }
            };
            let height = match height {
                Some(h) => h,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid height: expected u64".into()),
                    );
                }
            };
            let include_receipts = params
                .as_ref()
                .and_then(|v| v.get(1))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            // Third param: include_code (default true). When false, large byte fields
            // (bytecode/calldata/blob data) become {omitted,size,hash} stubs.
            let include_code = params
                .as_ref()
                .and_then(|v| v.get(2))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let n = node.read().await;
            match n.block_by_height(height) {
                Some(block) => {
                    let hash = block.hash();
                    let mut block_json =
                        crate::rpc_block_json::block_to_rpc_json(&block, include_code);
                    let obj = block_json.as_object_mut().expect("block object");
                    // Historical: `hash` is bare hex (no 0x); tip helpers use 0x-prefixed forms.
                    obj.insert("hash".to_string(), serde_json::json!(hex::encode(hash.0)));
                    if include_receipts {
                        let arr: Vec<serde_json::Value> = n
                            .receipts_in_block(&block)
                            .iter()
                            .map(|r| {
                                r.as_ref()
                                    .map(execution_receipt_to_json)
                                    .unwrap_or(serde_json::Value::Null)
                            })
                            .collect();
                        obj.insert("receipts".to_string(), serde_json::Value::Array(arr));
                    }
                    rpc_ok(id, block_json)
                }
                None => rpc_ok(id, serde_json::Value::Null),
            }
        }
        "boing_getTransactionReceipt" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_id = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Invalid params: expected [hex_tx_id]".into()),
                    );
                }
            };
            match parse_hash32_hex(&hex_id) {
                Ok(tx_id) => {
                    let n = node.read().await;
                    match n.receipts.get(&tx_id) {
                        Some(r) => {
                            let block = n.block_by_height(r.block_height);
                            let receipt = receipt_with_context(r, block.as_ref(), n.chain.height());
                            rpc_ok(id, receipt)
                        }
                        None => rpc_ok(id, serde_json::Value::Null),
                    }
                }
                Err(e) => rpc_error(id, -32602, e),
            }
        }
        "boing_getLogs" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok());
            let filter_val =
                match params.as_ref().and_then(|v| v.first()) {
                    Some(v) => v.clone(),
                    None => {
                        return (StatusCode::OK, rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [filter_object] with fromBlock and toBlock"
                                .into(),
                        ),
                    );
                    }
                };
            let filter: GetLogsFilterParams = match serde_json::from_value(filter_val) {
                Ok(f) => f,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid getLogs filter: {}", e)),
                    );
                }
            };
            let from_block = match json_block_number(&filter.from_block) {
                Ok(h) => h,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            let to_block = match json_block_number(&filter.to_block) {
                Ok(h) => h,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };
            if to_block < from_block {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32602, "toBlock must be >= fromBlock".into()),
                );
            }
            let span = to_block.saturating_sub(from_block).saturating_add(1);
            if span > GET_LOGS_MAX_BLOCK_RANGE {
                return (
                    StatusCode::OK,
                    rpc_error(
                        id,
                        -32602,
                        format!(
                            "block range too large (max {} inclusive blocks)",
                            GET_LOGS_MAX_BLOCK_RANGE
                        ),
                    ),
                );
            }
            let addr_filter = match filter.address.as_deref() {
                None | Some("") => None,
                Some(s) => match parse_account_id_hex(s) {
                    Ok(a) => Some(a),
                    Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
                },
            };
            let topic_filter = match parse_topics_filter(filter.topics) {
                Ok(t) => t,
                Err(e) => return (StatusCode::OK, rpc_error(id, -32602, e)),
            };

            let n = node.read().await;
            let mut out: Vec<serde_json::Value> = Vec::new();
            for height in from_block..=to_block {
                let Some(block) = n.chain.get_block_by_height(height) else {
                    continue;
                };
                for tx in block.transactions.iter() {
                    let tid = tx.id();
                    let Some(receipt) = n.receipts.get(&tid) else {
                        continue;
                    };
                    // A tx id re-included in a later block (no-op duplicate) must not emit the
                    // executed inclusion's logs a second time.
                    if receipt.block_height != height {
                        continue;
                    }
                    if receipt.logs.is_empty() {
                        continue;
                    }
                    let emit_addr = log_emitting_account(tx);
                    if let Some(want) = addr_filter {
                        if emit_addr != Some(want) {
                            continue;
                        }
                    }
                    for (log_index, log) in receipt.logs.iter().enumerate() {
                        if !log_matches_topic_filter(log, &topic_filter) {
                            continue;
                        }
                        if out.len() >= GET_LOGS_MAX_RESULTS {
                            return (StatusCode::OK, rpc_error(
                                    id,
                                    -32603,
                                    format!(
                                        "log result limit exceeded (max {}); narrow filters or block range",
                                        GET_LOGS_MAX_RESULTS
                                    ),
                                ),
                            );
                        }
                        let addr_hex = emit_addr.map(|a| format!("0x{}", hex::encode(a.0)));
                        out.push(serde_json::json!({
                            "block_height": receipt.block_height,
                            "tx_index": receipt.tx_index,
                            "tx_id": format!("0x{}", hex::encode(receipt.tx_id.0)),
                            "log_index": log_index as u32,
                            "address": addr_hex,
                            "topics": log.topics.iter().map(|t| format!("0x{}", hex::encode(t.as_slice()))).collect::<Vec<_>>(),
                            "data": format!("0x{}", hex::encode(&log.data)),
                        }));
                    }
                }
            }
            rpc_ok(id, serde_json::Value::Array(out))
        }
        "boing_getBlockByHash" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok());
            let hex_hash = match params.as_ref() {
                Some(v) if !v.is_empty() => match v[0].as_str() {
                    Some(s) => s.to_string(),
                    None => {
                        return (StatusCode::OK, rpc_error(
                                id,
                                -32602,
                                "Invalid params: expected [hex_block_hash] or [hex_block_hash, include_receipts] or [hex_block_hash, include_receipts, include_code]"
                                    .into(),
                            ),
                        );
                    }
                },
                _ => {
                    return (StatusCode::OK, rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_block_hash] or [hex_block_hash, include_receipts] or [hex_block_hash, include_receipts, include_code]"
                                .into(),
                        ),
                    );
                }
            };
            let include_receipts = params
                .as_ref()
                .and_then(|v| v.get(1))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let include_code = params
                .as_ref()
                .and_then(|v| v.get(2))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let bytes = match hex::decode(hex_hash.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => b,
                Ok(_) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Hash must be 32 bytes".into()),
                    );
                }
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid hex: {}", e)),
                    );
                }
            };
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            let hash = boing_primitives::Hash(arr);
            let n = node.read().await;
            match n.chain.get_block_by_hash(&hash) {
                Some(block) => {
                    let mut block_json =
                        crate::rpc_block_json::block_to_rpc_json(&block, include_code);
                    let obj = block_json.as_object_mut().expect("block object");
                    obj.insert(
                        "hash".to_string(),
                        serde_json::json!(hex::encode(block.hash().0)),
                    );
                    if include_receipts {
                        let arr_r: Vec<serde_json::Value> = n
                            .receipts_in_block(&block)
                            .iter()
                            .map(|r| {
                                r.as_ref()
                                    .map(execution_receipt_to_json)
                                    .unwrap_or(serde_json::Value::Null)
                            })
                            .collect();
                        obj.insert("receipts".to_string(), serde_json::Value::Array(arr_r));
                    }
                    rpc_ok(id, block_json)
                }
                None => rpc_ok(id, serde_json::Value::Null),
            }
        }
        "boing_registerDappMetrics" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let (hex_contract, hex_owner) = match params {
                Some(v) if v.len() >= 2 => (v[0].clone(), v[1].clone()),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_contract, hex_owner]".into(),
                        ),
                    )
                }
            };
            let parse_account = |hex_s: &str| -> Result<boing_primitives::AccountId, String> {
                let bytes = hex::decode(hex_s.trim_start_matches("0x"))
                    .map_err(|e| format!("Invalid hex: {}", e))?;
                if bytes.len() != 32 {
                    return Err("Account ID must be 32 bytes".into());
                }
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&bytes);
                Ok(boing_primitives::AccountId(arr))
            };
            match (parse_account(&hex_contract), parse_account(&hex_owner)) {
                (Ok(contract), Ok(owner)) => {
                    // Soft-cap the in-memory map; no auth required today but growth is bounded
                    // (audit #61 item 20).
                    let n = node.read().await;
                    if !n.dapp_registry.register(contract, owner) {
                        return (
                            StatusCode::OK,
                            rpc_error(
                                id,
                                -32000,
                                format!(
                                    "dApp registry full (max {})",
                                    crate::dapp_registry::DappRegistry::MAX_REGISTRATIONS
                                ),
                            ),
                        );
                    }
                    info!(
                        "RPC: dApp registered contract={} owner={}",
                        hex::encode(contract.0),
                        hex::encode(owner.0)
                    );
                    rpc_ok(
                        id,
                        serde_json::json!({"registered": true, "contract": hex::encode(contract.0), "owner": hex::encode(owner.0)}),
                    )
                }
                (Err(e), _) | (_, Err(e)) => rpc_error(id, -32602, e),
            }
        }
        "boing_qaCheck" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<serde_json::Value>>(p).ok());
            let hex_bytecode = match params.as_ref().and_then(|v| v.first()) {
                Some(serde_json::Value::String(s)) => s.clone(),
                _ => return (StatusCode::OK, rpc_error(id, -32602, "Invalid params: expected [hex_bytecode] or [hex_bytecode, purpose_category?, description_hash?, asset_name?, asset_symbol?]".into())),
            };
            let bytecode = match hex::decode(hex_bytecode.trim_start_matches("0x")) {
                Ok(b) => b,
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid hex bytecode: {}", e)),
                    )
                }
            };
            let purpose = params
                .as_ref()
                .and_then(|v| v.get(1))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let desc_hash = params
                .as_ref()
                .and_then(|v| v.get(2))
                .and_then(|v| v.as_str())
                .and_then(|s| hex::decode(s.trim_start_matches("0x")).ok())
                .filter(|b| b.len() == 32);
            let asset_name = params
                .as_ref()
                .and_then(|v| v.get(3))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let asset_symbol = params
                .as_ref()
                .and_then(|v| v.get(4))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let n = node.read().await;
            // A deploy checked now lands in the next block: allow the native-value opcodes once they
            // are active there (same rule as mempool admission and execution).
            let next = n.chain.height().saturating_add(1);
            let registry = n
                .mempool
                .qa_registry()
                .clone()
                .with_native_value_opcodes(n.executor.native_value_active(next))
                .with_blake3_opcodes(n.executor.vm().blake3_active(next));
            drop(n);
            let result = check_contract_deploy_full_with_metadata(
                &bytecode,
                purpose.as_deref(),
                desc_hash.as_deref(),
                asset_name.as_deref(),
                asset_symbol.as_deref(),
                &registry,
            );
            let (result_str, rule_id, message, doc_url) = match result {
                QaResult::Allow => ("allow".to_string(), None, None, None),
                QaResult::Reject(r) => (
                    "reject".to_string(),
                    Some(r.rule_id.0),
                    Some(r.message),
                    r.doc_url,
                ),
                QaResult::Unsure => (
                    "unsure".to_string(),
                    None,
                    Some("Deployment referred to community QA pool".into()),
                    None,
                ),
            };
            let mut obj = serde_json::Map::new();
            obj.insert("result".to_string(), serde_json::Value::String(result_str));
            if let Some(rid) = rule_id {
                obj.insert("rule_id".to_string(), serde_json::Value::String(rid));
            }
            if let Some(msg) = message {
                obj.insert("message".to_string(), serde_json::Value::String(msg));
            }
            if let Some(u) = doc_url {
                obj.insert("doc_url".to_string(), serde_json::Value::String(u));
            }
            rpc_ok(id, serde_json::Value::Object(obj))
        }
        "boing_submitIntent" => {
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_intent = match params.as_ref().and_then(|values| values.first()) {
                Some(value) => value,
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_signed_intent]".into(),
                        ),
                    )
                }
            };
            match decode_signed_intent(hex_intent) {
                Ok(signed) => {
                    let n = node.read().await;
                    match n.submit_intent(signed) {
                        Ok(intent_id) => {
                            info!("RPC: intent submitted");
                            rpc_ok(
                                id,
                                serde_json::json!({"intent_id": hex::encode(intent_id.0)}),
                            )
                        }
                        Err(e) => rpc_error(id, -32000, e.to_string()),
                    }
                }
                Err(e) => rpc_error(id, -32602, e),
            }
        }
        "boing_faucetRequest" => {
            let Some(ref faucet_signer) = state.faucet_signer else {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32601, "Faucet not enabled on this node.".into()),
                );
            };
            let Some(ref cooldown) = state.faucet_cooldown else {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32601, "Faucet not enabled on this node.".into()),
                );
            };
            let Some(ref submit_lock) = state.faucet_submit_lock else {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32601, "Faucet not enabled on this node.".into()),
                );
            };
            let params = req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok());
            let hex_account = match params {
                Some(v) if !v.is_empty() => v[0].clone(),
                _ => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_account_id] (32 bytes hex)".into(),
                        ),
                    )
                }
            };
            let to_bytes = match hex::decode(hex_account.trim_start_matches("0x")) {
                Ok(b) if b.len() == 32 => b,
                Ok(_) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, "Account ID must be 32 bytes hex.".into()),
                    )
                }
                Err(e) => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32602, format!("Invalid hex: {}", e)),
                    );
                }
            };
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&to_bytes);
            let to_id = AccountId(arr);

            let cooldown_dur = faucet_cooldown();

            // Serialize per-node faucet work *before* cooldown / window checks so two concurrent
            // requests for the same address cannot both pass the cooldown (issue #61 item 17).
            let faucet_id = faucet::faucet_account_of(faucet_signer);
            let _faucet_gate = submit_lock.lock().await;

            {
                let map = cooldown.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(&last) = map.get(&to_id) {
                    if let Some(left) =
                        faucet_cooldown_remaining(last, Instant::now(), cooldown_dur)
                    {
                        return (
                            StatusCode::OK,
                            rpc_error_with_data(
                                id,
                                -32016,
                                format!(
                                    "Faucet cooldown: this address already received testnet BOING. Try again in {}.",
                                    human_wait(left)
                                ),
                                serde_json::json!({
                                    "reason": "faucet_cooldown",
                                    "retry_after_secs": left.as_secs().max(1),
                                    "cooldown_secs": cooldown_dur.as_secs(),
                                }),
                            ),
                        );
                    }
                }
            }

            {
                let mut recent = FAUCET_RECENT.lock().unwrap_or_else(|e| e.into_inner());
                if !faucet_window_admit(
                    &mut recent,
                    Instant::now(),
                    faucet_max_per_minute(),
                    Duration::from_secs(60),
                ) {
                    return (
                        StatusCode::OK,
                        rpc_error_with_data(
                            id,
                            -32016,
                            "Faucet is busy (node-wide limit reached); try again in a minute."
                                .into(),
                            serde_json::json!({ "reason": "faucet_busy", "retry_after_secs": 60 }),
                        ),
                    );
                }
            }

            {
                let mut recent = FAUCET_RECENT_HOUR.lock().unwrap_or_else(|e| e.into_inner());
                if !faucet_window_admit(
                    &mut recent,
                    Instant::now(),
                    faucet_max_per_hour(),
                    Duration::from_secs(3600),
                ) {
                    return (
                        StatusCode::OK,
                        rpc_error_with_data(
                            id,
                            -32016,
                            "Faucet hourly budget used up; try again later in the hour.".into(),
                            serde_json::json!({ "reason": "faucet_hourly_budget", "retry_after_secs": 600 }),
                        ),
                    );
                }
            }

            let n = node.write().await;
            let tip_height = n.chain.height();
            let peer_count = n.p2p.connected_peers().await.len();
            // Dispense in the ledger unit of the block the tx should land in (base units from the
            // redenomination height; one faucet tx per block on testnet). The committed balance is in
            // the tip's unit, so lift it to the next block's unit before comparing.
            let next_denom = n.executor.denomination_at(tip_height.saturating_add(1));
            let dispense = next_denom.scale(faucet::FAUCET_DISPENSE_AMOUNT);
            let lift = next_denom.unit() / n.executor.denomination_at(tip_height).unit();
            let (chain_nonce, balance_ok) = match n.state.get(&faucet_id) {
                Some(s) => (s.nonce, s.balance.saturating_mul(lift) >= dispense),
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32000, "Faucet account not initialized.".into()),
                    );
                }
            };
            if !balance_ok {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32000, "Faucet balance too low.".into()),
                );
            }
            let nonce = n.mempool.suggested_next_nonce(faucet_id, chain_nonce);
            let tx = Transaction {
                nonce,
                sender: faucet_id,
                payload: TransactionPayload::Transfer {
                    to: to_id,
                    amount: dispense,
                },
                access_list: AccessList::new(vec![faucet_id, to_id], vec![faucet_id, to_id]),
            };
            // The faucet signs v2 for the node's chain: after the v2 activation a legacy signature is
            // rejected by the node's own admission check (faucet was failing on testnet since 900).
            let signed = crate::network_preset::sign_for_chain(
                tx,
                faucet_signer.as_ref(),
                crate::network_preset::effective_chain_id(n.executor.execution_history()),
            );
            let gossip_copy = signed.clone();
            drop(n);
            let n = node.write().await;
            match n.submit_transaction(signed) {
                Ok(()) => {
                    let _ = n.p2p.broadcast_signed_transaction(&gossip_copy);
                    if let Ok(mut map) = cooldown.lock() {
                        // Drop expired entries so fresh-address requests cannot grow the map forever.
                        map.retain(|_, t| t.elapsed() < cooldown_dur);
                        map.insert(to_id, Instant::now());
                    }
                    info!(
                        "RPC: faucet sent {} (ledger units) to {} (tip_height={} peers={})",
                        dispense,
                        hex::encode(to_id.0),
                        tip_height,
                        peer_count
                    );
                    // Tip 0 + no peers: full nodes often look "ready" while faucet txs never commit.
                    let warning = if tip_height == 0 && peer_count == 0 {
                        Some(
                            "Chain tip is height 0 with no connected peers. The faucet tx is in the local mempool but may never commit until this node syncs with a block-producing validator (check bootnodes / P2P) or runs with --validator.",
                        )
                    } else if tip_height == 0 {
                        Some(
                            "Chain tip is still height 0. The faucet tx is in the mempool; wait for block production or sync before expecting a non-zero balance.",
                        )
                    } else {
                        None
                    };
                    let mut body = serde_json::json!({
                        "ok": true,
                        "amount": dispense.to_string(),
                        "amount_boing": faucet::FAUCET_DISPENSE_AMOUNT.to_string(),
                        "decimals": next_denom.decimals(),
                        "to": hex::encode(to_id.0),
                        "tip_height": tip_height,
                        "connected_peers": peer_count,
                        "message": if warning.is_some() {
                            "Faucet tx accepted into mempool — tip may not advance; check tip_height / connected_peers / warning."
                        } else {
                            "Check your wallet; tx is in the mempool."
                        }
                    });
                    if let Some(w) = warning {
                        body.as_object_mut()
                            .expect("faucet result object")
                            .insert("warning".into(), serde_json::Value::String(w.into()));
                    }
                    rpc_ok(id, body)
                }
                Err(e) => rpc_error(id, -32000, format!("Faucet submit failed: {}", e)),
            }
        }
        "boing_faucetValidatorGrant" => {
            // One-time grant for a new validator: tops the address up to the bond plus fees
            // (`BOING_FAUCET_VALIDATOR_GRANT`, default 102 BOING), once per address ever.
            let (Some(faucet_signer), Some(submit_lock)) = (
                state.faucet_signer.as_ref(),
                state.faucet_submit_lock.as_ref(),
            ) else {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32601, "Faucet not enabled on this node.".into()),
                );
            };
            let to_id = match req
                .params
                .and_then(|p| serde_json::from_value::<Vec<String>>(p).ok())
                .and_then(|v| v.into_iter().next())
                .and_then(|h| hex::decode(h.trim().trim_start_matches("0x")).ok())
                .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
            {
                Some(arr) => AccountId(arr),
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(
                            id,
                            -32602,
                            "Invalid params: expected [hex_account_id] (32 bytes hex)".into(),
                        ),
                    )
                }
            };
            let faucet_id = faucet::faucet_account_of(faucet_signer);
            let _faucet_gate = submit_lock.lock().await;

            if faucet_grant_ledger()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&to_id)
            {
                return (
                    StatusCode::OK,
                    rpc_error_with_data(
                        id,
                        -32016,
                        "This address already received its one-time validator grant.".into(),
                        serde_json::json!({ "reason": "faucet_grant_used" }),
                    ),
                );
            }
            {
                let mut recent = FAUCET_GRANTS_DAY.lock().unwrap_or_else(|e| e.into_inner());
                if !faucet_window_admit(
                    &mut recent,
                    Instant::now(),
                    faucet_grants_per_day(),
                    Duration::from_secs(86_400),
                ) {
                    return (
                        StatusCode::OK,
                        rpc_error_with_data(
                            id,
                            -32016,
                            "Today's validator grants are used up; try again tomorrow.".into(),
                            serde_json::json!({ "reason": "faucet_grant_daily_budget", "retry_after_secs": 3600 }),
                        ),
                    );
                }
            }

            let n = node.write().await;
            let tip_height = n.chain.height();
            let next_denom = n.executor.denomination_at(tip_height.saturating_add(1));
            let lift = next_denom.unit() / n.executor.denomination_at(tip_height).unit();
            let grant_boing = faucet::validator_grant_boing();
            let target = next_denom.scale(grant_boing);
            let have = n
                .state
                .get(&to_id)
                .map(|s| s.balance.saturating_mul(lift))
                .unwrap_or(0);
            let amount = faucet::validator_grant_amount(target, have);
            if amount == 0 {
                return (
                    StatusCode::OK,
                    rpc_error_with_data(
                        id,
                        -32016,
                        format!("This address already has at least {grant_boing} BOING, enough to register a validator."),
                        serde_json::json!({ "reason": "faucet_grant_not_needed" }),
                    ),
                );
            }
            let (chain_nonce, balance_ok) = match n.state.get(&faucet_id) {
                Some(s) => (s.nonce, s.balance.saturating_mul(lift) >= amount),
                None => {
                    return (
                        StatusCode::OK,
                        rpc_error(id, -32000, "Faucet account not initialized.".into()),
                    );
                }
            };
            if !balance_ok {
                return (
                    StatusCode::OK,
                    rpc_error(id, -32000, "Faucet balance too low.".into()),
                );
            }
            let nonce = n.mempool.suggested_next_nonce(faucet_id, chain_nonce);
            let tx = Transaction {
                nonce,
                sender: faucet_id,
                payload: TransactionPayload::Transfer { to: to_id, amount },
                access_list: AccessList::new(vec![faucet_id, to_id], vec![faucet_id, to_id]),
            };
            let signed = crate::network_preset::sign_for_chain(
                tx,
                faucet_signer.as_ref(),
                crate::network_preset::effective_chain_id(n.executor.execution_history()),
            );
            let gossip_copy = signed.clone();
            match n.submit_transaction(signed) {
                Ok(()) => {
                    let _ = n.p2p.broadcast_signed_transaction(&gossip_copy);
                    faucet_grant_ledger()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record(to_id);
                    info!(
                        "RPC: faucet validator grant {} (ledger units) to {} (tip_height={})",
                        amount,
                        hex::encode(to_id.0),
                        tip_height
                    );
                    rpc_ok(
                        id,
                        serde_json::json!({
                            "ok": true,
                            "amount": amount.to_string(),
                            "target_boing": grant_boing.to_string(),
                            "decimals": next_denom.decimals(),
                            "to": hex::encode(to_id.0),
                            "tip_height": tip_height,
                            "message": format!("Sent enough testnet BOING to reach {grant_boing} BOING. It arrives with the next block."),
                        }),
                    )
                }
                Err(e) => rpc_error(id, -32000, format!("Faucet submit failed: {}", e)),
            }
        }
        _ => {
            state
                .rpc_metrics
                .method_not_found
                .fetch_add(1, Ordering::Relaxed);
            rpc_error_with_data(
                id,
                -32601,
                format!("Method not found: {}", req.method),
                serde_json::json!({ "method": req.method }),
            )
        }
    };

    (StatusCode::OK, result)
}

/// Per-request span for the HTTP RPC stack (after [`SetRequestIdLayer`]); includes **`x-request-id`** for log correlation.
fn rpc_http_make_span<B>(req: &HttpRequest<B>) -> tracing::Span {
    let request_id = req
        .extensions()
        .get::<RequestId>()
        .and_then(|id| id.header_value().to_str().ok())
        .filter(|s| !s.is_empty())
        .unwrap_or("-");
    tracing::info_span!(
        "rpc_http",
        method = %req.method(),
        path = %req.uri().path(),
        request_id = %request_id,
    )
}

type RpcHttpTraceLayer = TraceLayer<
    tower_http::classify::SharedClassifier<tower_http::classify::ServerErrorsAsFailures>,
    fn(&HttpRequest<axum::body::Body>) -> tracing::Span,
    DefaultOnRequest,
    DefaultOnResponse,
    tower_http::trace::DefaultOnBodyChunk,
    tower_http::trace::DefaultOnEos,
    DefaultOnFailure,
>;

fn rpc_http_trace_layer() -> RpcHttpTraceLayer {
    TraceLayer::new_for_http()
        .make_span_with(rpc_http_make_span as fn(&HttpRequest<axum::body::Body>) -> tracing::Span)
        .on_request(DefaultOnRequest::new().level(Level::DEBUG))
        .on_response(
            DefaultOnResponse::new()
                .level(Level::DEBUG)
                .latency_unit(LatencyUnit::Millis),
        )
        .on_failure(DefaultOnFailure::new().level(Level::WARN))
}

fn build_rpc_cors_layer() -> CorsLayer {
    let mut origins = vec![
        HeaderValue::from_static("https://boing.observer"),
        HeaderValue::from_static("https://boing.express"),
        HeaderValue::from_static("https://boing.network"),
        HeaderValue::from_static("https://www.boing.network"),
        HeaderValue::from_static("https://boing.finance"),
        HeaderValue::from_static("https://www.boing.finance"),
        HeaderValue::from_static("https://bootnode2.boing.network"),
        HeaderValue::from_static("https://testnet-rpc-2.boing.network"),
    ];
    // Localhost origins only in `BOING_RATE_PROFILE=dev` or when explicitly enabled.
    // Public / mainnet-profile nodes should not advertise loopback CORS by default (M10).
    let allow_localhost = std::env::var("BOING_RPC_CORS_ALLOW_LOCALHOST")
        .ok()
        .as_deref()
        .map(str::trim)
        .is_some_and(|v| matches!(v, "1" | "true" | "TRUE" | "yes" | "YES"))
        || std::env::var("BOING_RATE_PROFILE")
            .ok()
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| v.eq_ignore_ascii_case("dev"));
    if allow_localhost {
        origins.extend([
            HeaderValue::from_static("http://localhost:3000"),
            HeaderValue::from_static("http://localhost:4321"),
            HeaderValue::from_static("http://127.0.0.1:3000"),
            HeaderValue::from_static("http://127.0.0.1:4321"),
            HeaderValue::from_static("http://localhost:5173"),
            HeaderValue::from_static("http://127.0.0.1:5173"),
            HeaderValue::from_static("http://localhost:5174"),
            HeaderValue::from_static("http://127.0.0.1:5174"),
            HeaderValue::from_static("http://localhost:4173"),
            HeaderValue::from_static("http://127.0.0.1:4173"),
            HeaderValue::from_static("http://localhost:8080"),
            HeaderValue::from_static("http://127.0.0.1:8080"),
        ]);
    }
    let mut cors_extra_merged: usize = 0;
    if let Ok(raw) = std::env::var("BOING_RPC_CORS_EXTRA_ORIGINS") {
        for part in raw.split(',') {
            let t = part.trim();
            if t.is_empty() {
                continue;
            }
            match HeaderValue::from_str(t) {
                Ok(v) => {
                    origins.push(v);
                    cors_extra_merged = cors_extra_merged.saturating_add(1);
                }
                Err(_) => tracing::warn!(
                    origin = %t,
                    "BOING_RPC_CORS_EXTRA_ORIGINS: skipped invalid origin"
                ),
            }
        }
    }
    if cors_extra_merged > 0 {
        tracing::info!(
            merged = cors_extra_merged,
            "BOING_RPC_CORS_EXTRA_ORIGINS: merged extra browser origins for JSON-RPC POST / and WebSocket GET /ws"
        );
    }
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::HEAD, Method::POST, Method::OPTIONS])
        .allow_headers([
            CONTENT_TYPE,
            AUTHORIZATION,
            HeaderName::from_static("x-boing-operator"),
            HeaderName::from_static("x-boing-blob-download"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("sec-websocket-protocol"),
            HeaderName::from_static("sec-websocket-version"),
            HeaderName::from_static("sec-websocket-key"),
            HeaderName::from_static("upgrade"),
            HeaderName::from_static("connection"),
        ])
        .expose_headers([
            HeaderName::from_static("x-boing-rpc-version"),
            HeaderName::from_static("x-boing-blob-id"),
            HeaderName::from_static("x-boing-blob-size"),
            HeaderName::from_static("x-boing-blob-publisher"),
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("retry-after"),
        ])
}

/// Build the RPC router.
/// When `rate_limit` has `requests_per_sec > 0`, applies per-IP rate limiting.
/// When `faucet_signer` is Some, enables boing_faucetRequest (testnet only).
/// When `head_broadcast` is Some, WebSocket **`GET /ws`** streams **newHeads** (see `network_info_developer_hints`).
pub fn rpc_router(
    node: NodeState,
    rate_limit: &RateLimitConfig,
    faucet_signer: Option<Arc<ed25519_dalek::SigningKey>>,
    operator_rpc_token: Option<Arc<str>>,
    head_broadcast: Option<broadcast::Sender<serde_json::Value>>,
) -> Router {
    let rate_limiter = if rate_limit.requests_per_sec > 0 {
        Some(Arc::new(IpRateLimiter::new(rate_limit.requests_per_sec)))
    } else {
        None
    };

    let (faucet_signer, faucet_cooldown, faucet_submit_lock) = if faucet_signer.is_some() {
        (
            faucet_signer,
            Some(Arc::new(std::sync::Mutex::new(HashMap::new()))),
            Some(Arc::new(TokioMutex::new(()))),
        )
    } else {
        (None, None, None)
    };

    let cors = build_rpc_cors_layer();

    let rpc_version_hdr =
        HeaderValue::try_from(format!("boing-node/{}", env!("CARGO_PKG_VERSION")))
            .expect("CARGO_PKG_VERSION produces valid header value");

    let ws_max_connections = max_ws_connections();
    let ws_active = Arc::new(AtomicUsize::new(0));

    let rate_limit_requests_per_sec = rate_limit.requests_per_sec;
    let rpc_metrics = Arc::new(RpcHttpMetrics::default());
    let blob_download_tokens = parse_blob_download_tokens_env();
    let blob_get_require_auth = blob_get_require_auth_resolved(blob_download_tokens.as_ref());
    if !blob_download_tokens.is_empty() {
        tracing::info!(
            tokens = blob_download_tokens.len(),
            "BOING_BLOB_DOWNLOAD_TOKENS is set: GET /v1/media/blob?id=… accepts X-Boing-Blob-Download / Bearer"
        );
    }
    if blob_get_require_auth {
        tracing::info!(
            "boing_getBlob requires download/operator credentials or Phase 34 proof when download auth is configured (BOING_BLOB_GET_REQUIRE_AUTH / auto)"
        );
    }

    let origin_gate_token = parse_origin_gate_token_env();
    if origin_gate_token.is_some() {
        tracing::info!(
            "BOING_ORIGIN_GATE_TOKEN is set: HTTP requires X-Boing-Origin-Gate (GET|HEAD /live exempt for Fly health checks)"
        );
    }

    let state = RpcState {
        node,
        rate_limiter,
        faucet_signer,
        faucet_cooldown,
        faucet_submit_lock,
        operator_rpc_token,
        blob_download_tokens,
        blob_get_require_auth,
        head_broadcast,
        ws_active,
        ws_max_connections,
        rate_limit_requests_per_sec,
        rpc_metrics,
        blob_download_nonce_cache: Arc::new(
            crate::blob_download_nonce_cache::BlobDownloadNonceCache::new(),
        ),
        origin_gate_token,
    };

    Router::new()
        .route(
            "/",
            get(http_root_get)
                .head(http_head_root)
                .post(handle_rpc)
                .options(http_options_root),
        )
        .route("/openapi.json", get(http_openapi_json))
        .route("/.well-known/boing-rpc", get(http_well_known_boing_rpc))
        .route("/live", get(http_live).head(http_head_live))
        .route("/live.json", get(http_live).head(http_head_live))
        .route("/ready", get(http_ready).head(http_head_ready))
        .route("/ready.json", get(http_ready).head(http_head_ready))
        .route("/v1/media/blob", get(http_media_blob_download))
        .route("/ws", get(crate::rpc_ws::ws_new_heads_upgrade))
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
                .layer(rpc_http_trace_layer())
                .layer(PropagateRequestIdLayer::x_request_id()),
        )
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("x-boing-rpc-version"),
            rpc_version_hdr,
        ))
        // Large signed-tx hex payloads (e.g. contract deploy); override with BOING_RPC_MAX_BODY_MB.
        .layer(DefaultBodyLimit::max(max_rpc_body_bytes()))
        .layer(cors)
        .layer(middleware::from_fn(map_payload_too_large_to_json))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_origin_gate,
        ))
        .with_state(state)
}
