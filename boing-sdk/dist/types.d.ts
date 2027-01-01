/**
 * Types for Boing RPC results and params.
 */
/** Effective limits advertised in `boing_health` / `boing_getNetworkInfo.rpc_surface` (mirrors node env / config). */
export interface BoingHealthRpcSurface {
    /** Max JSON-RPC batch length (`BOING_RPC_MAX_BATCH`, capped). */
    jsonrpc_batch_max: number;
    /** `BOING_RPC_WS_MAX_CONNECTIONS` (0 = unlimited). */
    websocket_max_connections: number;
    /** Node HTTP JSON-RPC rate limit RPS (0 = disabled). */
    http_rate_limit_requests_per_sec: number;
    /** `BOING_RPC_READY_MIN_PEERS` when set; otherwise `null`. */
    ready_min_peers: number | null;
    /** Effective max POST body size in MiB (`BOING_RPC_MAX_BODY_MB`). */
    http_max_body_megabytes: number;
    /** Max inclusive block span for `boing_getLogs` on this node. */
    get_logs_max_block_range: number;
    /** Max log rows returned per `boing_getLogs` call. */
    get_logs_max_results: number;
    /** Max topic filter entries for `boing_getLogs`. */
    max_log_topic_filters: number;
    /** `true` when the node accepts native atomic batch txs (`TransactionPayload::Batch`). Absent on older nodes. */
    tx_payload_batch?: boolean;
    /** Max steps per batch tx (absent on nodes without batch support). */
    tx_batch_max_calls?: number;
    /** Max summed calldata bytes per batch tx. */
    tx_batch_max_calldata_bytes?: number;
}
/** Cumulative counters since node process start (`boing_health.rpc_metrics`). */
export interface BoingRpcMetrics {
    rate_limited_total: number;
    json_parse_errors_total: number;
    batch_too_large_total: number;
    method_not_found_total: number;
    websocket_cap_rejects_total: number;
}
/** Result of `boing_health` — cheap liveness / version probe for load balancers and scripts. */
export interface BoingHealth {
    ok: boolean;
    client_version: string;
    /** From `BOING_CHAIN_ID` when set on the node process; otherwise `null`. */
    chain_id: number | null;
    /** From `BOING_CHAIN_NAME` when set; otherwise `null`. */
    chain_name: string | null;
    head_height: number;
    /** See {@link BoingChainParameters.storage_tree_v2_activation_height}. Omitted by older nodes. */
    storage_tree_v2_activation_height?: number | null;
    /** See {@link BoingChainParameters.receipt_retention_blocks}. Omitted by older nodes. */
    receipt_retention_blocks?: number | null;
    /** Advisory wallet/SDK version hints; omitted by older nodes. */
    client_hints?: BoingClientHints;
    /** Present on current `boing-node`; omit on older binaries. */
    rpc_surface?: BoingHealthRpcSurface;
    /** Present on current `boing-node`; omit on older binaries. */
    rpc_metrics?: BoingRpcMetrics;
    /** Signing rules (security fixes #2/#3); omitted by older nodes (legacy signing only). */
    tx_signing?: BoingTxSigningInfo;
}
/**
 * Additive protocol parameters returned identically by `boing_health` and `boing_getNetworkInfo`.
 * Both keys are absent on older nodes (treat as unknown) and never affect consensus.
 */
export interface BoingChainParameters {
    /**
     * `null`: not configured on the node (legacy 64-bit contract-storage key routing, roots unchanged).
     * Integer H: blocks at height >= H use 256-bit routing for contract-storage roots.
     */
    storage_tree_v2_activation_height?: number | null;
    /** Receipts served for the most recent N blocks; `null` = unbounded. */
    receipt_retention_blocks?: number | null;
}
/** Advisory version hints (`client_hints`); never enforced by the node. */
export interface BoingClientHints {
    min_wallet_version: string;
    recommended_wallet_version: string;
    recommended_sdk: string;
    sdk_npm_package: string;
    note?: string;
}
export interface BoingTxSigningInfo {
    /** Node knows its chain id and verifies v2 (chain-bound) signatures. */
    v2_supported: boolean;
    /** `"BOING_TX_V2"`. */
    domain: string;
    chain_id: number | null;
    /** Height from which legacy signatures are rejected. */
    v2_from_height: number | null;
    /** True once the next block is at/after `v2_from_height`. */
    v2_required: boolean;
    /** Height from which failed txs pay the failed-tx fee. */
    failed_tx_fee_from_height: number;
    /** Height from which blocks carry a verified signature per tx (security review #16). */
    block_signatures_from_height?: number;
    /** `"BOING_OPEN_VALIDATOR_REGISTER_V2"`. */
    registration_proof_domain?: string;
    /** Height from which only the chain-bound v2 validator registration proof is accepted (#14). */
    registration_proof_v2_from_height?: number | null;
}
/** Result of `BoingClient.preflightRpc()` — one-shot readiness for dashboards and CI. */
export interface BoingRpcPreflightResult {
    health: BoingHealth;
    supportedMethodCount: number;
    /** Length of embedded catalog `methods` when `boing_getRpcMethodCatalog` exists; otherwise `null`. */
    catalogMethodCount: number | null;
    /** True when `boing_getRpcOpenApi` returns an object with an `openapi` field. */
    openApiPresent: boolean;
    /** `GET {baseUrl}/live` returned HTTP 200 when checked. */
    httpLiveOk: boolean;
    /** `GET {baseUrl}/ready` returned HTTP 200 when checked. */
    httpReadyOk: boolean;
    /** True when a two-call JSON-RPC batch returned a well-formed array (current `boing-node`). */
    jsonrpcBatchOk: boolean;
    /** `GET {baseUrl}/openapi.json` returned HTTP 200 with JSON (current `boing-node`). */
    httpOpenApiJsonOk: boolean;
    /** `GET {baseUrl}/.well-known/boing-rpc` returned HTTP 200 with JSON. */
    wellKnownBoingRpcOk: boolean;
    /** `GET {baseUrl}/live.json` parsed as `{ ok: true }` (or compatible). */
    httpLiveJsonOk: boolean;
}
/** One row from **`boing_listDexPools`** (DEX-derived discovery). */
export interface DexPoolListRow {
    poolHex: string;
    tokenAHex: string;
    tokenBHex: string;
    /**
     * Token A decimals: the node's **`BOING_DEX_TOKEN_DECIMALS_JSON`**, else **0** when the token runs a
     * reference fungible template (v2 etc., whole units), else **`null`** (unknown; do not assume 18).
     */
    tokenADecimals: number | null;
    /** Token B decimals (same resolution as **`tokenADecimals`**). */
    tokenBDecimals: number | null;
    feeBps: number;
    reserveA: string;
    reserveB: string;
    /** Block height of a validated factory **`register_pair`** log for this pool, when known. */
    createdAtHeight: number | null;
}
/** Optional scan counters when **`includeDiagnostics: true`** was sent on the request. */
export interface DexDiscoveryPoolDiagnostics {
    receiptScans: number;
    receiptScanCapped: boolean;
}
/** Optional counters for token discovery (includes deploy metadata scan stats). */
export interface DexDiscoveryTokenDiagnostics extends DexDiscoveryPoolDiagnostics {
    deployBlocksScanned: number;
    deployMetadataMatched: number;
    deployMetadataUnmatchedWant: number;
}
/** One row from **`boing_listDexTokens`** (DEX-derived token universe). */
export interface DexTokenListRow {
    id: string;
    symbol: string;
    name: string;
    /**
     * **`BOING_DEX_TOKEN_DECIMALS_JSON`**, else **0** for reference fungible template code (v2 etc., whole
     * units), else **`null`** (unknown; older nodes sent a guessed 18).
     */
    decimals: number | null;
    /** Where **`decimals`** came from: operator map, the token's template code, or unknown (`null`). Newer nodes only. */
    decimalsSource?: 'env' | 'template' | null;
    poolCount: number;
    /** Minimum known pool registration height for this token in the directory, when known. */
    firstSeenHeight: number | null;
    /** `deploy` when **`symbol` / `name`** came from an on-chain metadata deploy scan; otherwise `abbrev`. */
    metadataSource?: 'deploy' | 'abbrev';
    /** Present on **`boing_getDexToken`** when **`includeDiagnostics: true`**. */
    diagnostics?: DexDiscoveryTokenDiagnostics;
}
/** Token implementation recognised from exact deployed code (**`boing_getTokenMetadata`**). */
export type TokenStandard = 'reference-fungible-v1' | 'reference-fungible-v2' | 'reference-fungible-v4' | 'reference-fungible-secured-v1' | 'reference-fungible-secured-v2' | 'wrapped-boing';
/**
 * Result of **`boing_getTokenMetadata`** / one row of **`boing_listTokens`**. Works for any token contract,
 * not only tokens that sit in a DEX pool. Every field except **`id`** can be **`null`**: the node reports
 * only what exists on chain and never guesses.
 */
export interface TokenMetadata {
    /** 32-byte token account id (lowercase hex with `0x`). */
    id: string;
    /** Declared at deploy (**`ContractDeployWithPurposeAndMetadata`**); **`null`** when the deploy carried none. */
    name: string | null;
    symbol: string | null;
    /** **`BOING_DEX_TOKEN_DECIMALS_JSON`**, else **0** for reference fungible templates, **18** for wBOING, else **`null`** (unknown). */
    decimals: number | null;
    decimalsSource: 'env' | 'template' | null;
    /** Decimal string (u128) or **`null`** when unknown. Wrapped BOING reads storage; reference tokens use the one-time **`mint_first`** amount. */
    totalSupply: string | null;
    totalSupplySource: 'storage' | 'mint_first' | null;
    standard: TokenStandard | null;
    /** **`deploy`** when name/symbol came from the deploy transaction, else **`null`**. */
    metadataSource: 'deploy' | null;
    deployHeight: number | null;
    deployer: string | null;
    deployTx: string | null;
}
/** Paginated **`boing_listTokens`** result. */
export interface TokenListPage {
    tokens: TokenMetadata[];
    /** Pass as **`cursor`** for the next page; **`null`** on the last page. */
    nextCursor: string | null;
    /** Number of tokens in the directory. */
    total: number;
    /** Highest block height the node has indexed. */
    indexedThroughHeight: number;
}
/** Paginated **`boing_listDexPools`** result. */
export interface DexPoolListPage {
    pools: DexPoolListRow[];
    nextCursor: string | null;
    diagnostics?: DexDiscoveryPoolDiagnostics;
}
/** Paginated **`boing_listDexTokens`** result. */
export interface DexTokenListPage {
    tokens: DexTokenListRow[];
    nextCursor: string | null;
    diagnostics?: DexDiscoveryTokenDiagnostics;
}
/** Result of `boing_getSyncState` — committed tip; `finalized_height` matches `head_height` until the node exposes pre-commit data. */
export interface SyncState {
    head_height: number;
    finalized_height: number;
    /** Tip block hash (32-byte hex with `0x`). */
    latest_block_hash: string;
}
/** Chain-wide sums from the committed account table (`boing_getNetworkInfo.chain_native`). */
export interface ChainNativeAggregates {
    account_count: number;
    /** Sum of `balance` over all accounts (u128 decimal string). */
    total_balance: string;
    /** Sum of `stake` over all accounts (u128 decimal string). */
    total_stake: string;
    /** `total_balance + total_stake` (u128 decimal string). Not “circulating” or treasury supply. */
    total_native_held: string;
    /** Committed chain height these aggregates match. */
    as_of_height: number;
}
/** Protocol treasury from `boing_getNetworkInfo.treasury`. */
export interface NetworkTreasuryInfo {
    account: string;
    balance: string;
    fee_policy: NetworkFeePolicyResult;
}
export interface NetworkFeePolicyResult {
    fee_validators_bps: number;
    fee_treasury_bps: number;
    fee_burn_bps: number;
    extra_fixed_fee: string;
    transfer_amount_bps: number;
    blob_base_fee_per_kib?: string;
    blob_forever_pin_fee_per_kib?: string;
    /** 0 = waive execution gas (free-by-default); 10000 = full historical gas fee. */
    execution_gas_fee_bps?: number;
    free_tx_min_balance?: string;
    execution_gas_waived?: boolean;
    optional_priority_tips?: boolean;
    treasury_account: string;
    fee_formula: string;
    fee_formula_base_units?: string;
    note?: string;
}
/** `boing_getNetworkInfo.developer` — links and discovery hints (env-overridable on the node). */
export interface NetworkDeveloperHints {
    repository_url: string;
    rpc_spec_url: string;
    dapp_integration_doc_url: string;
    sdk_npm_package: string;
    websocket: {
        path: string;
        handshake: {
            type: string;
            channel: string;
        };
        event_types: string[];
    };
    api_discovery_methods: string[];
    /** L1 native DEX directory RPCs (paginated pools/tokens); advertised alongside catalog entries. */
    dex_discovery_methods?: string[];
    /** Plain-HTTP probes for orchestration (Kubernetes, Docker, load balancers). */
    http: {
        live_path: string;
        ready_path: string;
        jsonrpc_post_path: string;
        response_header_rpc_version: string;
        /** Response header for request correlation (optional on request; server may generate). */
        request_id_header: string;
        /** `POST /` accepts a JSON array of JSON-RPC requests (batch). */
        supports_jsonrpc_batch: boolean;
        /** Env var on the node controlling max batch length (default 32, cap 256). */
        jsonrpc_batch_max_env: string;
        /** Env var for optional WebSocket subscriber cap (0 = unlimited). */
        websocket_max_connections_env: string;
        /** Env var for optional `/ready` minimum P2P peer count. */
        ready_min_peers_env: string;
        /** Env var for max JSON-RPC POST body size (MiB); present on current `boing-node`. */
        jsonrpc_max_body_mb_env?: string;
        /** Plain-HTTP OpenAPI (`GET`); present on current `boing-node`. */
        openapi_http_path?: string;
        /** Discovery document (`GET`); present on current `boing-node`. */
        well_known_boing_rpc_path?: string;
        live_json_path?: string;
        ready_json_path?: string;
    };
}
/** Optional wallet-facing hints from node env (`boing_getNetworkInfo.end_user`). */
export interface NetworkEndUserHints {
    chain_display_name: string | null;
    explorer_url: string | null;
    faucet_url: string | null;
    /** Set on the node via **`BOING_CANONICAL_NATIVE_CP_POOL`** — canonical native CP pool `AccountId` (32-byte hex). */
    canonical_native_cp_pool?: string | null;
    /** Set on the node via **`BOING_CANONICAL_NATIVE_DEX_FACTORY`** — pair-directory contract `AccountId`. */
    canonical_native_dex_factory?: string | null;
    /** **`BOING_CANONICAL_NATIVE_DEX_MULTIHOP_SWAP_ROUTER`** — native multihop (2–6 pool) swap router. */
    canonical_native_dex_multihop_swap_router?: string | null;
    /** **`BOING_CANONICAL_NATIVE_DEX_LEDGER_ROUTER_V2`** — ledger forwarder for 160-byte inner calldata (e.g. v5 `swap_to`). */
    canonical_native_dex_ledger_router_v2?: string | null;
    /** **`BOING_CANONICAL_NATIVE_DEX_LEDGER_ROUTER_V3`** — ledger forwarder for 192-byte inner calldata (e.g. v5 `remove_liquidity_to`). */
    canonical_native_dex_ledger_router_v3?: string | null;
    /** **`BOING_CANONICAL_NATIVE_AMM_LP_VAULT`** — optional LP vault contract `AccountId`. */
    canonical_native_amm_lp_vault?: string | null;
    /** **`BOING_CANONICAL_NATIVE_LP_SHARE_TOKEN`** — optional LP share token `AccountId`. */
    canonical_native_lp_share_token?: string | null;
}
/** Serializable snapshot for pinning “this is network X” in CI or local dev. */
export interface BoingNetworkProfile {
    captured_at_ms: number;
    base_url: string;
    health: BoingHealth;
    network_info: NetworkInfo | null;
    supported_methods: string[] | null;
    preflight: BoingRpcPreflightResult;
}
/** One entry in a JSON-RPC batch response array. */
export interface JsonRpcBatchResponseItem {
    jsonrpc?: string;
    id?: unknown;
    result?: unknown;
    error?: {
        code: number;
        message: string;
        data?: unknown;
    };
}
/** Result of `boing_getRpcMethodCatalog` — embedded JSON Schema-style entries per method. */
export interface RpcMethodCatalog {
    description?: string;
    methods: Array<{
        name: string;
        summary?: string;
        params?: unknown;
        result?: unknown;
    }>;
}
/** Result of `boing_getRpcOpenApi` — minimal OpenAPI 3.1 for `POST /`, `GET /ws`, `GET /live`, `GET /ready`. */
export type RpcOpenApiDocument = Record<string, unknown>;
/** Result of `boing_getNetworkInfo` — dApp discovery; see RPC-API-SPEC.md. */
export interface NetworkInfo extends BoingChainParameters {
    /** Node-reported activation heights. Older nodes may omit these fields. */
    account_tree_v3_activation_height?: number | null;
    blake3_opcode_activation_height?: number | null;
    bridge_activation_height?: number | null;
    equivocation_slash_activation_height?: number | null;
    execution_safety_activation_height?: number | null;
    governance_consensus_tx_activation_height?: number | null;
    liveness_slash_activation_height?: number | null;
    qa_canonical_activation_height?: number | null;
    vm_hardening_activation_height?: number | null;
    vm_jump_strict_activation_height?: number | null;
    instance_id?: string | null;
    /** Advisory wallet/SDK version hints; omitted by older nodes. */
    client_hints?: BoingClientHints;
    /** Present when the node process sets `BOING_CHAIN_ID` (decimal). */
    chain_id: number | null;
    /** Present when `BOING_CHAIN_NAME` is set. */
    chain_name: string | null;
    head_height: number;
    finalized_height: number;
    latest_block_hash: string;
    target_block_time_secs: number;
    client_version: string;
    consensus: {
        validator_count: number;
        model: string;
        finality?: string;
        consensus_v2_activation_height?: number | null;
    };
    /** Native denomination (`docs/NATIVE-DENOMINATION.md`); see `nativeDecimalsAt`. */
    native_currency: {
        symbol: string;
        /** Unit of the amounts the node returns now: 0 (whole BOING) or 18 (base units). */
        decimals: number;
        base_unit_decimals?: number;
        base_units_per_boing?: string;
        /** First height in base units (`null`: from genesis). testnet-v0.1.17+. */
        base_units_from_height?: number | null;
        gas_price_base_units?: string;
    };
    chain_native: ChainNativeAggregates;
    treasury?: NetworkTreasuryInfo;
    developer: NetworkDeveloperHints;
    /** Same shape as `boing_health.rpc_surface` on current `boing-node`; omit on older binaries. */
    rpc_surface?: BoingHealthRpcSurface;
    /** Optional display URLs / names from node env (`BOING_CHAIN_DISPLAY_NAME`, etc.). */
    end_user?: NetworkEndUserHints;
    rpc: {
        not_available: string[];
        not_available_note: string;
    };
}
/** Balance and stake are u128 decimal strings in ledger units (base units from the 18-decimals switch). */
export interface AccountBalance {
    balance: string;
    /** Same amount formatted as BOING (testnet-v0.1.17+). */
    balance_boing?: string;
    /** Ledger decimals of `balance`: 18 (base units) or 0 (whole BOING). testnet-v0.1.17+. */
    decimals?: number;
}
export interface AccountState {
    balance: string;
    nonce: number;
    stake: string;
    /** Stake waiting for unbonding delay (decimal string). */
    pending_unbond?: string;
    /** Height when pending_unbond may be claimed. */
    unbond_unlock_height?: number;
    /** Formatted BOING (testnet-v0.1.17+). */
    balance_boing?: string;
    stake_boing?: string;
    pending_unbond_boing?: string;
    /** Ledger decimals of the amounts: 18 or 0 (testnet-v0.1.17+). */
    decimals?: number;
}
export interface BlockHeader {
    parent_hash: string;
    height: number;
    timestamp: number;
    proposer: string;
    tx_root: string;
    /** Merkle root over serialized receipts (see protocol spec). */
    receipts_root: string;
    state_root: string;
    /**
     * Media blob commitment (`blobs_root_of_transactions`).
     * Zero / omitted in JSON before activation; always present in bincode headers.
     */
    blobs_root?: string;
}
/** One log entry from contract execution (`LOG0`..`LOG4`). */
export interface ExecutionLog {
    topics: string[];
    data: string;
}
/** Params for `boing_getLogs` — block numbers as JSON numbers or decimal / `0x` hex strings. */
export interface GetLogsFilter {
    fromBlock: number | string;
    toBlock: number | string;
    /** When set, only logs attributed to this contract (32-byte account id hex). */
    address?: string;
    /** Per-index topic matchers: `null` = wildcard (same topic-slot rules as typical `*_getLogs` JSON-RPC). Max 4 entries. */
    topics?: (string | null)[];
}
/** One log row from `boing_getLogs` (flattened; includes block / tx placement). */
export interface RpcLogEntry {
    block_height: number;
    tx_index: number;
    tx_id: string;
    log_index: number;
    /** Emitting contract when the node can attribute it (`ContractCall` / deploy address). */
    address: string | null;
    topics: string[];
    data: string;
}
/** On-chain execution result for an included transaction (`boing_getTransactionReceipt`). */
export interface ExecutionReceipt {
    block_hash?: string;
    block_timestamp?: number;
    sender?: string;
    nonce?: string;
    finalized?: boolean;
    contract?: string;
    attached_value?: string;
    tx_id: string;
    block_height: number;
    tx_index: number;
    success: boolean;
    gas_used: number;
    return_data: string;
    logs: ExecutionLog[];
    error?: string | null;
}
export interface Block {
    /** BLAKE3 block hash (32-byte hex); RPC includes this on `boing_getBlockByHeight` / `boing_getBlockByHash`. */
    hash?: string;
    header: BlockHeader;
    transactions: unknown[];
    /** Sender signature per transaction (64 bytes each), present from the block-signature activation. */
    signatures?: number[][];
    /** Present when fetched with `include_receipts: true` on `boing_getBlockByHeight`. */
    receipts?: (ExecutionReceipt | null)[];
}
export interface AccountProof {
    proof: string;
    root: string;
    value_hash: string;
}
export interface VerifyProofResult {
    valid: boolean;
}
/** Shape of `suggested_access_list` on `boing_simulateTransaction`. */
export interface AccessListJson {
    read: string[];
    write: string[];
}
export interface SimulateResult {
    gas_used: number;
    success: boolean;
    /** Hex-encoded contract return buffer when `success` is true. */
    return_data?: string;
    /** Emitted logs when `success` is true (contract calls). */
    logs?: ExecutionLog[];
    error?: string;
    /** Heuristic minimum accounts for parallel scheduling (Track A). */
    suggested_access_list?: AccessListJson;
    /** Whether the simulated tx’s declared access list includes every suggested account. */
    access_list_covers_suggestion?: boolean;
    /** Fee if included in the next block, ledger units (testnet-v0.1.17+, success only). */
    network_fee?: string;
    /** Ledger decimals of `network_fee` (18 = base units). */
    network_fee_decimals?: number;
    /** Protocol fee part of `network_fee` (ledger units, decimal string). */
    protocol_fee?: string;
    /** Priority tip part of `network_fee` (ledger units, decimal string). */
    priority_tip?: string;
    /** Whether the next block accepts a declared per-tx gas limit (`gasLimit`). */
    gas_limit_supported?: boolean;
    /** Gas limit to declare for this tx (VM txs only; `null` otherwise). */
    suggested_gas_limit?: number | null;
}
/** One 32-byte contract storage word (`boing_getContractStorage`). */
export interface ContractStorageWord {
    value: string;
}
/** `boing_getContractCode` result (`null` from the RPC when the account has no bytecode). */
export interface ContractCode {
    /** `0x` + deployed bytecode hex. */
    bytecode: string;
    /** `0x` + BLAKE3(bytecode), the `code_hash` folded into the account state leaf. */
    code_hash: string;
    /** Bytecode length in bytes. */
    size: number;
}
export interface SubmitTransactionResult {
    /**
     * Real tx id (`0x` + 64 hex, same as receipts' `tx_id`) on current nodes. Older nodes returned the
     * literal `"ok"`; use {@link submittedTxHash} to always get the id.
     */
    tx_hash: string;
    /** Same as `tx_hash` on current nodes (absent on older ones). */
    tx_id?: string;
}
export interface RegisterDappResult {
    registered: true;
    contract: string;
    owner: string;
}
export interface SubmitIntentResult {
    intent_id: string;
}
/** QA pre-flight result. */
export type QaCheckResult = 'allow' | 'reject' | 'unsure';
export interface QaCheckResponse {
    result: QaCheckResult;
    rule_id?: string;
    message?: string;
}
/** `boing_faucetValidatorGrant` result. `amount` is in ledger units (string). */
export interface FaucetValidatorGrantResult {
    ok: true;
    amount: string;
    target_boing: string;
    decimals: number;
    to: string;
    tip_height: number;
    message: string;
}
export interface FaucetResult {
    ok: true;
    amount: number;
    to: string;
    message: string;
    /** Tip height when the faucet tx was accepted into the mempool (when node reports it). */
    tip_height?: number;
    /** Connected P2P peers at faucet time (when node reports it). */
    connected_peers?: number;
    /**
     * Present when the node suspects the faucet tx may not commit soon
     * (e.g. tip height 0 / no peers on a non-producing full node).
     */
    warning?: string;
}
/** Row from `boing_qaPoolList`. */
export interface QaPoolItemSummary {
    tx_hash: string;
    bytecode_hash: string;
    deployer: string;
    allow_votes: number;
    reject_votes: number;
    age_secs: number;
    /** Present when the pending signed deploy declared a purpose category. */
    purpose_category?: string;
    /** Present when the pending signed deploy included asset name metadata. */
    asset_name?: string;
    /** Present when the pending signed deploy included asset symbol metadata. */
    asset_symbol?: string;
}
export interface QaPoolListResult {
    items: QaPoolItemSummary[];
}
/** Row from `boing_listSlashRecords.slashes`. */
export interface SlashRecordSummary {
    id: number;
    validator: string;
    amount: string;
    reason: string;
    block_height: number;
    appeal_deadline: number;
    reversed: boolean;
}
/** Row from `boing_listSlashRecords.appeals`. */
export interface SlashAppealSummary {
    id: number;
    slash_id: number;
    status: 'pending' | 'approved' | 'rejected' | 'expired';
    evidence_len: number;
}
/** Optional filters for `boing_listSlashRecords` (Phase 23/25). */
export interface ListSlashRecordsParams {
    reason?: string;
    slashId?: number;
    /** Filter consensus appeals by status. */
    appealStatus?: 'pending' | 'approved' | 'rejected' | 'expired';
    /** Default true (back-compat). Set false to hide Expired appeals. */
    includeExpired?: boolean;
    /** Phase 25: default true (back-compat). Set false to hide Approved/Rejected. */
    includeResolved?: boolean;
}
/** Result of `boing_listSlashRecords`. */
export interface ListSlashRecordsResult {
    slashes: SlashRecordSummary[];
    appeals: SlashAppealSummary[];
    /** `true` when the node has a data directory and persists `slash_registry.json`. */
    persisted: boolean;
    /** Hex commitment of the consensus slash-appeals registry (Phase 22). */
    registryCommitment?: string;
}
/** Optional filters for `boing_reverifySlashAppealBallots`. */
export interface ReverifySlashAppealBallotsParams {
    appealId?: number;
    slashId?: number;
    /** Default true: report `ballot_signature=None` votes as `unattested`. */
    includeUnattested?: boolean;
    /** Phase 23: default false — skip Expired appeals. */
    includeExpired?: boolean;
    /** Phase 25: default false — skip Approved/Rejected appeals. */
    includeResolved?: boolean;
    /** Optional client check against `registryCommitment`. */
    expectedRegistryCommitment?: string;
}
/** Per-vote row from `boing_reverifySlashAppealBallots`. */
export interface ReverifySlashAppealBallotVote {
    voter: string;
    approved: boolean;
    weight: string;
    status: 'ok' | 'invalid' | 'unattested';
    domain?: 'v1' | 'v2';
}
/** Per-appeal row from `boing_reverifySlashAppealBallots`. */
export interface ReverifySlashAppealBallotAppeal {
    appealId: number;
    slashId: number;
    status: string;
    electorateWSnapshot: string;
    pinSetCommitment: string;
    pinSetMatch: boolean | null;
    pinSetNote?: string;
    resolveDeadline: number;
    okCount: number;
    invalidCount: number;
    unattestedCount: number;
    allAttestedBallotsValid: boolean;
    votes: ReverifySlashAppealBallotVote[];
}
/** Result of `boing_reverifySlashAppealBallots`. */
export interface ReverifySlashAppealBallotsResult {
    chainId: number;
    registryCommitment: string;
    registryCommitmentMatch?: boolean;
    appeals: ReverifySlashAppealBallotAppeal[];
    note?: string;
}
/** Result of `boing_submitSlashAppeal`. */
export interface SubmitSlashAppealResult {
    appeal_id: number;
    slash_id: number;
}
/** Result of `boing_resolveSlashAppeal`. */
export interface ResolveSlashAppealResult {
    appeal_id: number;
    approved: boolean;
    /** Decimal string of stake restored from the burn sink (0 if rejected). */
    restored: string;
}
/** Result of `boing_qaPoolConfig`. */
/** `boing_qaStats` result. Counts are node-local and reset when the node restarts. */
export interface QaStatsResult {
    admission: {
        checked: number;
        allow: number;
        unsure: number;
        reject: number;
        /** Rejects by `rule_id`, e.g. `BLOCKLIST_MATCH`. */
        reject_by_rule: Record<string, number>;
        scope: string;
    };
    pool: {
        source: 'canonical' | 'local';
        accepts_new_pending: boolean;
        pending_count: number;
        max_pending_items: number;
        /** `pending_count / max_pending_items`; 0 when the pool is off. */
        utilization: number;
    };
}
export interface QaPoolConfigResult {
    max_pending_items: number;
    max_pending_per_deployer: number;
    review_window_secs: number;
    quorum_fraction: number;
    allow_threshold_fraction: number;
    reject_threshold_fraction: number;
    default_on_expiry: 'reject' | 'allow';
    dev_open_voting: boolean;
    public_membership: boolean;
    min_voter_stake: string;
    /** Only current consensus validators may vote (QA v2 default on open-validator chains). Absent on older nodes. */
    validators_only?: boolean;
    min_quorum_votes: number;
    reward_per_counted_vote: string;
    pay_abstain: boolean;
    administrator_count: number;
    accepts_new_pending: boolean;
    pending_count: number;
}
/** Result of `boing_qaPoolVote`. */
export interface QaPoolVoteResult {
    outcome: 'pending' | 'reject' | 'allow';
    mempool?: boolean;
    duplicate?: boolean;
    error?: string;
}
/** Result of `boing_operatorApplyQaPolicy`. */
export interface OperatorApplyQaPolicyResult {
    ok: true;
}
/**
 * Effective protocol QA rule registry from `boing_getQaRegistry` (read-only).
 * `blocklist` entries are 32-byte arrays; `scam_patterns` are byte arrays.
 */
export interface QaRegistryResult {
    max_bytecode_size: number;
    blocklist: number[][];
    scam_patterns: number[][];
    always_review_categories: string[];
    content_blocklist: string[];
}
/** JSON-RPC 2.0 response. */
export interface JsonRpcResponse<T = unknown> {
    jsonrpc: '2.0';
    id: number | string | null;
    result?: T;
    error?: {
        code: number;
        message: string;
        data?: unknown;
    };
}
//# sourceMappingURL=types.d.ts.map