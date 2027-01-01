/**
 * Boing JSON-RPC client — typed methods for all node RPCs.
 */
import type { AccountBalance, AccountProof, AccountState, Block, ExecutionReceipt, GetLogsFilter, RpcLogEntry, FaucetResult, FaucetValidatorGrantResult, QaCheckResponse, QaPoolConfigResult, QaStatsResult, QaPoolListResult, QaPoolVoteResult, ListSlashRecordsParams, ListSlashRecordsResult, ReverifySlashAppealBallotsParams, ReverifySlashAppealBallotsResult, SubmitSlashAppealResult, ResolveSlashAppealResult, RegisterDappResult, SimulateResult, SubmitIntentResult, SubmitTransactionResult, SyncState, NetworkInfo, BoingHealth, RpcMethodCatalog, RpcOpenApiDocument, BoingRpcPreflightResult, ContractStorageWord, ContractCode, DexPoolListPage, DexTokenListPage, DexTokenListRow, TokenListPage, TokenMetadata, VerifyProofResult, OperatorApplyQaPolicyResult, QaRegistryResult, NetworkFeePolicyResult, JsonRpcBatchResponseItem } from './types.js';
export interface GovernanceProposal {
    id: number;
    phase: 'proposal' | 'cooling' | 'execution';
    target_key: string;
    target_value_utf8: string;
    proposed_at_unix: number;
    cooling_ends_at_unix: number | null;
    execution_ends_at_unix: number | null;
    vote_count: number;
    approve_weight: string;
    reject_weight: string;
    cast_weight: string;
}
export interface BlobAccess {
    blobId: string;
    publisher: string;
    grantees: string[];
    epoch: number;
    aclActive: boolean;
    aclActivationHeight: number | null;
    note: unknown;
}
/**
 * Default UA for Node/CLI calls to public RPC (some CDN/WAF edges return HTTP 403 for empty/bot UA).
 * Overridable via {@link BoingClientConfig.extraHeaders}.
 */
export declare const BOING_SDK_DEFAULT_USER_AGENT = "boing-sdk/json-rpc";
export interface BoingClientConfig {
    baseUrl: string;
    /** Optional fetch implementation (e.g. for Node or custom headers). */
    fetch?: typeof fetch;
    /** Request timeout in ms. Default 30000. Set 0 to disable. */
    timeoutMs?: number;
    /** Merged into every JSON-RPC request (e.g. `{ 'X-Boing-Operator': token }`). */
    extraHeaders?: Record<string, string>;
    /**
     * Extra attempts after the first failure for transient errors (HTTP 429/502/503/504, RPC -32016,
     * timeouts, network). Default **0** (no retries).
     */
    maxRetries?: number;
    /** Backoff base in ms before each retry: wait `retryBaseDelayMs * 2^attempt`. Default 250. */
    retryBaseDelayMs?: number;
    /**
     * When true, sends **`X-Request-Id`** on each HTTP call (fresh UUID per request). Nodes echo it for log correlation.
     */
    generateRequestId?: boolean;
}
/**
 * HTTP JSON-RPC client for a Boing node.
 * All methods return typed results; on RPC error they throw BoingRpcError (with code, message, method, and optional data).
 */
export declare class BoingClient {
    private readonly baseUrl;
    private readonly fetchImpl;
    private readonly timeoutMs;
    private readonly extraHeaders;
    private readonly maxRetries;
    private readonly retryBaseDelayMs;
    private readonly generateRequestId;
    private id;
    /** From the last JSON-RPC **`POST /`** response header **`x-request-id`** (when present). */
    private lastXRequestId;
    constructor(config: string | BoingClientConfig);
    /** Normalized RPC origin (no trailing slash). */
    getBaseUrl(): string;
    /**
     * Correlation id from the most recent JSON-RPC **`POST /`** response (**`x-request-id`**).
     * Useful for support UI when CORS exposes this header on the response.
     */
    getLastXRequestId(): string | undefined;
    private recordRequestIdFromResponse;
    private rpcExtraHeaders;
    private requestOnce;
    private request;
    private requestBatchOnce;
    /**
     * POST a JSON-RPC **batch** (JSON array of requests). Assigns monotonic numeric `id`s; returns the response array in order.
     */
    requestBatch(calls: ReadonlyArray<{
        method: string;
        params?: unknown[];
    }>): Promise<JsonRpcBatchResponseItem[]>;
    /**
     * `GET {baseUrl}/live` — process is up (no chain read; for orchestrator liveness).
     * Uses the same `extraHeaders` as JSON-RPC (e.g. auth in front of the node).
     */
    checkHttpLive(): Promise<boolean>;
    /**
     * `GET {baseUrl}/ready` — node can serve RPC (read lock on state). Returns false on **503** when
     * the node enforces **`BOING_RPC_READY_MIN_PEERS`** and peer count is too low.
     */
    checkHttpReady(): Promise<boolean>;
    /**
     * One round-trip sanity check for dashboards and CI: `health`, supported method count,
     * optional catalog size, whether OpenAPI JSON is exposed, plain HTTP `/live` + `/ready`,
     * and a small JSON-RPC **batch** probe (`jsonrpcBatchOk`).
     */
    preflightRpc(): Promise<BoingRpcPreflightResult>;
    /** `GET {baseUrl}/openapi.json` — same document as `boing_getRpcOpenApi` when the node exposes it. */
    checkHttpOpenApiJson(): Promise<boolean>;
    /** `GET {baseUrl}/.well-known/boing-rpc` — path hints for HTTP discovery. */
    checkWellKnownBoingRpc(): Promise<boolean>;
    /** `GET {baseUrl}/live.json` — JSON liveness probe. */
    checkHttpLiveJson(): Promise<boolean>;
    /**
     * **`GET {baseUrl}/openapi.json`** — same OpenAPI document as **`boing_getRpcOpenApi`**, without a JSON-RPC round-trip.
     * Prefer this in browser devtools panels; throws **`BoingRpcError`** when the response is not OK or not JSON.
     */
    fetchOpenApiViaHttp(): Promise<RpcOpenApiDocument>;
    /** Current chain height (tip block number). */
    chainHeight(): Promise<number>;
    /** Build identity string for this node (e.g. `boing-node/0.1.0`). Params: `[]`. */
    clientVersion(): Promise<string>;
    governanceListProposals(): Promise<{
        proposals: GovernanceProposal[];
    }>;
    governanceGetProposal(id: number): Promise<GovernanceProposal | null>;
    /** Operator writes are sent once, even when read retries are enabled. */
    governancePropose(key: 'qa_registry' | 'qa_pool_config' | 'network_fee_config', valueJson: string): Promise<{
        ok: boolean;
        id: number;
    }>;
    governanceVote(id: number, voter: string, approve: boolean, weight?: bigint): Promise<Record<string, unknown>>;
    governanceAdvanceCooling(id: number): Promise<Record<string, unknown>>;
    governanceAdvanceExecution(id: number): Promise<Record<string, unknown>>;
    governanceExecute(id: number): Promise<Record<string, unknown>>;
    getBlobAccess(blobId: string | Uint8Array): Promise<BlobAccess | null>;
    listBlsDualKeys(): Promise<Record<string, unknown>>;
    /** Operator only. The caller supplies an existing proof of possession. */
    registerBlsDualKey(accountId: string, publicKey: string, proof: string, chainId?: bigint): Promise<Record<string, unknown>>;
    verifyBlsAggregate(input: {
        message: string;
        aggregate: string;
        accountIds: string[];
    }): Promise<Record<string, unknown>>;
    verifyBlsAggregateResolve(input: {
        appealId: number;
        approved: boolean;
        signerBitset: string;
        aggregate: string;
        slashId?: number;
        signerPubkeys?: string[];
        chainId?: number;
        pinned?: string[];
    }): Promise<Record<string, unknown>>;
    /**
     * Alphabetically sorted `boing_*` method names implemented by this binary (discovery). Params: `[]`.
     */
    rpcSupportedMethods(): Promise<string[]>;
    /** Embedded JSON Schema-style catalog for codegen (params `[]`). See `boing_getNetworkInfo.developer`. */
    getRpcMethodCatalog(): Promise<RpcMethodCatalog>;
    /** Minimal OpenAPI 3.1 document for `POST /` JSON-RPC and `GET /ws` (params `[]`). */
    getRpcOpenApi(): Promise<RpcOpenApiDocument>;
    /**
     * Liveness and build identity (params `[]`). Prefer this over `boing_chainHeight` for load balancers:
     * includes `client_version`, optional `chain_id` / `chain_name` from node env, and `head_height`.
     */
    health(): Promise<BoingHealth>;
    /**
     * Committed chain tip: `head_height`, `finalized_height` (same as head today), and tip `latest_block_hash`.
     * See RPC-API-SPEC.md — finality semantics.
     */
    getSyncState(): Promise<SyncState>;
    /**
     * Validator set with status, proposal uptime, missed count and bond (`boing_getValidators`, params `[]`).
     * `mode` is `static`, `stake` or `open`; open-mode details are under `open`.
     */
    getValidators(): Promise<import('./boingOpenValidator.js').BoingValidatorsReport>;
    /** Active record for `name` (`alice` or `alice.boing`), or null (`boing_resolveName`). */
    resolveName(name: string): Promise<import('./boingNames.js').BoingNameRecord | null>;
    /** Verified primary name of an address, or null (`boing_reverseName`). */
    reverseName(addressHex: string): Promise<import('./boingNames.js').BoingReverseName | null>;
    /** Validity, availability, rent, record (any status) and registry params (`boing_getNameInfo`). */
    getNameInfo(name: string): Promise<import('./boingNames.js').BoingNameInfo>;
    /**
     * Native vesting schedule by id (`boing_getVestingSchedule`). `schedule` is null when the id was
     * never created. Amounts are base-unit decimal strings, evaluated at the head block's timestamp.
     */
    getVestingSchedule(scheduleId: bigint | number): Promise<VestingScheduleResult>;
    /**
     * Native multisig by account (`boing_getMultisig`): owners, threshold, balance and proposals
     * (newest first; open only unless `proposals: 'all'`). `multisig` is null when the account is
     * not a multisig.
     */
    getMultisig(multisigHex: string, opts?: {
        proposals?: 'open' | 'all';
    }): Promise<MultisigResult>;
    /**
     * Boing ↔ Base bridge status (`boing_getBridgeStatus`): activation height, escrow balance, claim
     * limits with what today's UTC window has used, and the attestor key of each counting validator.
     */
    getBridgeStatus(): Promise<BridgeStatusResult>;
    /**
     * Staking reward pool (`boing_getStakingRewardPool`): balance, rules, the month in progress with
     * each validator's uptime and estimated payout, and the latest monthly settlement.
     */
    getStakingRewardPool(): Promise<StakingRewardPoolResult>;
    /**
     * One monthly reward pool settlement by 0-based index (`boing_getStakingRewardPoolSettlement`).
     * `settlement` is null for an index not reached yet.
     */
    getStakingRewardPoolSettlement(index: bigint | number): Promise<StakingRewardPoolSettlementResult>;
    /** MVP caps / activation for L1 media blobs (`boing_getMediaBlobParams`). */
    getMediaBlobParams(): Promise<Record<string, unknown>>;
    /** Sidecar metadata for a content-addressed blob, or null (`boing_getBlobMeta`). */
    getBlobMeta(blobId: string | Uint8Array): Promise<Record<string, unknown> | null>;
    /** Bytes + meta for a media blob, or null (`boing_getBlob`). */
    getBlob(blobId: string | Uint8Array): Promise<{
        meta: Record<string, unknown>;
        dataHex: string;
    } | null>;
    /** Light-client DAS sample for one chunk (`boing_getBlobDasSample`), or null. */
    getBlobDasSample(blobId: string | Uint8Array, chunkIndex: number): Promise<Record<string, unknown> | null>;
    /**
     * DAS light-client sample batch (`boing_getBlobDasLightClientBatch`), or null.
     * Includes StubBlake3V0 succinct proof envelope (not a SNARK). Optional `vrfOutput` binds indices.
     */
    getBlobDasLightClientBatch(blobId: string | Uint8Array, sampleCount?: number, vrfOutput?: string | Uint8Array): Promise<Record<string, unknown> | null>;
    /** Upsert a node-local sample offer (`boing_putBlobSampleOffer`) — not consensus. */
    putBlobSampleOffer(offer: {
        blobId: string | Uint8Array;
        chunkIndex: number;
        chunkCount: number;
        provider: string;
        askFee: bigint | string | number;
        expiresAtHeight?: bigint | string | number;
    }): Promise<Record<string, unknown>>;
    /** List node-local sample offers for a blob (`boing_listBlobSampleOffers`). */
    listBlobSampleOffers(blobId: string | Uint8Array, chunkIndex?: number): Promise<Record<string, unknown>>;
    /** Match preferring consensus-replay book, then local (`boing_matchBlobSampleOffer`). */
    matchBlobSampleOffer(input: {
        blobId: string | Uint8Array;
        chunkIndex: number;
        chunkCount: number;
        payer: string;
        paidFee: bigint | string | number;
        provider?: string;
        protocolSampleFee?: bigint | string | number;
    }): Promise<Record<string, unknown>>;
    /** Quote settle fees against best offer (`boing_quoteBlobSampleSettle`). */
    quoteBlobSampleSettle(input: {
        blobId: string | Uint8Array;
        chunkIndex: number;
        protocolSampleFee?: bigint | string | number;
    }): Promise<Record<string, unknown>>;
    /** Verify StubBlake3V0 succinct DAS envelope (`boing_verifyBlobDasSuccinctProof`). */
    verifyBlobDasSuccinctProof(input: {
        blobId: string | Uint8Array;
        sampleCount?: number;
        vrfOutput?: string | Uint8Array;
        commitment?: string | Uint8Array;
    }): Promise<Record<string, unknown>>;
    /** Leader-election VRF output for DAS LC (`boing_getLeaderVrfOutput`). Null under RoundRobin. */
    getLeaderVrfOutput(round?: number): Promise<Record<string, unknown>>;
    /** SMT-resident sample offers (`boing_listSmtBlobSampleOffers`). */
    listSmtBlobSampleOffers(blobId: string | Uint8Array, chunkIndex?: number): Promise<Record<string, unknown>>;
    /**
     * Sample-serve challenges (`boing_listBlobSampleServeChallenges`).
     * Phase 24: pass string/bytes blobId, or `{ blobId?, status?, includeTerminal? }`.
     */
    listBlobSampleServeChallenges(blobIdOrFilters?: string | Uint8Array | {
        blobId?: string;
        status?: 'open' | 'responded' | 'failedServe';
        includeTerminal?: boolean;
    }): Promise<Record<string, unknown>>;
    /**
     * Phase 24 get-by-key (`boing_getBlobSampleServeChallenge`).
     * Returns null when missing.
     */
    getBlobSampleServeChallenge(params: {
        blobId: string;
        chunkIndex: number;
        provider: string;
        challenger: string;
    }): Promise<Record<string, unknown> | null>;
    /** Succinct DAS proof roadmap (`boing_getBlobDasSuccinctProofPlan`). */
    getBlobDasSuccinctProofPlan(): Promise<Record<string, unknown>>;
    /** Availability + yearly rent for 1-25 names (`boing_checkNames`). */
    checkNames(names: string[]): Promise<import('./boingNames.js').BoingCheckNamesResult>;
    /** Names owned by an address (active or in grace) (`boing_namesOwnedBy`). */
    namesOwnedBy(addressHex: string): Promise<import('./boingNames.js').BoingNameRecord[]>;
    /**
     * Committed transactions touching an account (sender, transfer / batch-step recipient, called contract,
     * or a log topic equal to the account), newest first (`boing_getAccountTransactions`).
     * Page with `next_cursor` (opaque `"<height>:<index>"`); `limit` 1..100 (default 25).
     */
    getAccountTransactions(accountHex: string, opts?: {
        cursor?: string | null;
        limit?: number;
    }): Promise<BoingAccountTransactionsPage>;
    /**
     * Network + tip snapshot for dApps (params `[]`). Includes `chain_native` (sums over committed accounts) and
     * `rpc.not_available` for capabilities this surface does not expose (e.g. staking APY).
     * See RPC-API-SPEC.md — `chain_id` / `chain_name` require node env `BOING_CHAIN_ID` / `BOING_CHAIN_NAME`.
     */
    getNetworkInfo(): Promise<NetworkInfo>;
    /** Get spendable balance for an account. Params: 32-byte account ID (hex). */
    getBalance(hexAccountId: string): Promise<AccountBalance>;
    /** Get full account state (balance, nonce, stake). Params: 32-byte account ID (hex). */
    getAccount(hexAccountId: string): Promise<AccountState>;
    /**
     * Get block by height. Returns null if not found.
     * @param includeReceipts when true, include per-tx receipts
     * @param includeCode when false, large byte fields (bytecode/calldata/blob data) are
     *   `{ omitted, size, hash }` stubs — preferred for explorer tip windows
     */
    getBlockByHeight(height: number, includeReceipts?: boolean, includeCode?: boolean): Promise<Block | null>;
    /** Receipt for an included tx (`Transaction.id` hex), or `null` if unknown. */
    getTransactionReceipt(hexTxId: string): Promise<ExecutionReceipt | null>;
    /**
     * Bounded log query over committed blocks (see RPC-API-SPEC — max block span and result cap on the node).
     * Optional `address` is normalized to 32-byte hex when provided.
     */
    getLogs(filter: GetLogsFilter): Promise<RpcLogEntry[]>;
    /** Get block by hash. Params: 32-byte block hash (hex). See {@link getBlockByHeight} for flags. */
    getBlockByHash(hexBlockHash: string, includeReceipts?: boolean, includeCode?: boolean): Promise<Block | null>;
    /** Get Merkle proof for an account. Params: 32-byte account ID (hex). */
    getAccountProof(hexAccountId: string): Promise<AccountProof>;
    /** Verify an account Merkle proof. Params: hex proof, hex state root. */
    verifyAccountProof(hexProof: string, hexStateRoot: string): Promise<VerifyProofResult>;
    /** Read one 32-byte VM storage slot for a contract (`SLOAD` semantics; missing → zero word). */
    getContractStorage(hexContractId: string, hexKey32: string): Promise<ContractStorageWord>;
    /** Deployed bytecode + BLAKE3 code hash (`boing_getContractCode`); `null` for accounts without code. */
    getContractCode(hexContractId: string): Promise<ContractCode | null>;
    private getContractStorageInner;
    /**
     * Cursor-paginated native DEX pools (`boing_listDexPools`).
     * Factory: **`params.factory`** (32-byte hex) overrides **`BOING_CANONICAL_NATIVE_DEX_FACTORY`**.
     * Set **`light`** / **`enrich: false`** to skip receipt scan (**`createdAtHeight`** stays null).
     * Each pool row includes **`tokenADecimals`** / **`tokenBDecimals`** (**`BOING_DEX_TOKEN_DECIMALS_JSON`**, else **0** for reference fungible template code, else **`null`**).
     */
    listDexPoolsPage(params?: {
        cursor?: string | null;
        limit?: number;
        factory?: string;
        /** Fast path: skip receipt scan (no **`createdAtHeight`**). */
        light?: boolean;
        /** When false, same as **`light: true`**. */
        enrich?: boolean;
        /** When true, response may include **`diagnostics`** (receipt scan counters). */
        includeDiagnostics?: boolean;
    }): Promise<DexPoolListPage>;
    /**
     * Cursor-paginated DEX-derived token universe (`boing_listDexTokens`).
     * Optional **`minReserveProduct`** / **`minLiquidityWei`** are decimal digit strings (same as node).
     * **`light`** skips receipt + deploy metadata scans (**`firstSeenHeight`** null, **`metadataSource`** abbrev-only).
     */
    listDexTokensPage(params?: {
        cursor?: string | null;
        limit?: number;
        factory?: string;
        light?: boolean;
        enrich?: boolean;
        minReserveProduct?: string;
        minLiquidityWei?: string;
        includeDiagnostics?: boolean;
    }): Promise<DexTokenListPage>;
    /** Single-token lookup in the DEX-derived universe (`boing_getDexToken`). */
    getDexToken(idHex32: string, options?: {
        factory?: string;
        light?: boolean;
        enrich?: boolean;
        includeDiagnostics?: boolean;
    }): Promise<DexTokenListRow | null>;
    /**
     * Name, symbol, decimals and total supply for **any** token contract (`boing_getTokenMetadata`),
     * including tokens that are not in a DEX pool. Resolves to **`null`** when the id is not a contract.
     * Throws a method-not-found RPC error on nodes that predate this method; callers that must support
     * older nodes should fall back to {@link getDexToken}.
     */
    getTokenMetadata(idHex32: string): Promise<TokenMetadata | null>;
    /** Cursor-paginated directory of every known token (`boing_listTokens`), ordered by id. */
    listTokensPage(params?: {
        cursor?: string | null;
        limit?: number;
    }): Promise<TokenListPage>;
    /** Simulate a transaction without applying it. Params: hex-encoded signed transaction. */
    simulateTransaction(hexSignedTx: string): Promise<SimulateResult>;
    /**
     * Dry-run a `contract_call` without a signed transaction (`boing_simulateContractCall`).
     * Params: `[contract_hex, calldata_hex, sender_hex?, at_block?]` — see `docs/RPC-API-SPEC.md`.
     */
    simulateContractCall(contractHex: string, calldataHex: string, options?: {
        /** Omit for two-arg RPC; `null` or omit with `atBlock` → JSON `null` (zero sender). */
        senderHex?: string | null;
        /** `"latest"` or current tip height integer. */
        atBlock?: number | 'latest';
    }): Promise<SimulateResult>;
    /**
     * Submit a signed transaction to the mempool.
     * The hex_signed_tx must be hex-encoded bincode-serialized SignedTransaction (from Rust/CLI or future signer).
     */
    submitTransaction(hexSignedTx: string): Promise<SubmitTransactionResult>;
    /** Register a dApp for incentive tracking. Params: 32-byte hex contract id, 32-byte hex owner id. */
    registerDappMetrics(hexContract: string, hexOwner: string): Promise<RegisterDappResult>;
    /** Submit a signed intent. Params: hex-encoded signed intent. */
    submitIntent(hexSignedIntent: string): Promise<SubmitIntentResult>;
    /** List pending governance QA pool items. */
    qaPoolList(): Promise<QaPoolListResult>;
    /**
     * Read-only: slash/appeal registry (consensus + local mirror).
     * Phase 23/25: optional `{ reason, slashId, appealStatus, includeExpired, includeResolved }`.
     */
    listSlashRecords(filters?: ListSlashRecordsParams): Promise<ListSlashRecordsResult>;
    /**
     * Phase 22 read-only audit: dual-verify stored Ed25519 resolve ballots,
     * pin-set match, and registry commitment (`boing_reverifySlashAppealBallots`).
     */
    reverifySlashAppealBallots(filters?: ReverifySlashAppealBallotsParams): Promise<ReverifySlashAppealBallotsResult>;
    /**
     * Submit a slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
     * `evidenceHex` is optional hex (with or without `0x`); empty string = empty evidence.
     */
    submitSlashAppeal(slashId: number, evidenceHex?: string): Promise<SubmitSlashAppealResult>;
    /**
     * Resolve a pending slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
     * Approved appeals restore burned stake from the fee burn sink.
     */
    resolveSlashAppeal(appealId: number, approved: boolean): Promise<ResolveSlashAppealResult>;
    /** Read effective QA pool governance config and `pending_count`. */
    qaPoolConfig(): Promise<QaPoolConfigResult>;
    /**
     * Deploy QA outcome counts at this node's admission since it started, plus review pool fill
     * (`boing_qaStats`). Node-local, reset on restart.
     */
    qaStats(): Promise<QaStatsResult>;
    /** Read-only: effective QA rule registry JSON (same shape as `qa_registry.json`). No auth. */
    getQaRegistry(): Promise<QaRegistryResult>;
    /**
     * Vote on a pooled Unsure deploy.
     * With `public_membership`, pass a 4th argument: hex of a signed `QaPoolVote` transaction
     * (sender must equal `voterHex`). Admin-only nodes still accept 3 params (operator header may apply).
     */
    qaPoolVote(txHashHex: string, voterHex: string, vote: 'allow' | 'reject' | 'abstain', signedVoteTxHex?: string): Promise<QaPoolVoteResult>;
    /**
     * Apply QA registry and pool governance config on the node (operator RPC).
     * Params are full JSON documents as strings (same format as `qa_registry.json` / `qa_pool_config.json`).
     * Requires `X-Boing-Operator` matching the node's `BOING_OPERATOR_RPC_TOKEN` (rejected with `-32057` when the token is unset).
     */
    operatorApplyQaPolicy(registryJson: string, qaPoolConfigJson: string): Promise<OperatorApplyQaPolicyResult>;
    /** Read native fee split and extra levies (`network_fee_config`). */
    getNetworkFeePolicy(): Promise<NetworkFeePolicyResult>;
    /** Replace native fee policy (operator RPC). */
    operatorApplyFeePolicy(networkFeeConfigJson: string): Promise<OperatorApplyQaPolicyResult>;
    /**
     * Pre-flight QA check for a deployment (no submit). Matches node param order:
     * [hex_bytecode, purpose_category?, description_hash?, asset_name?, asset_symbol?].
     * When passing asset_name, include description_hash (or use a 32-byte placeholder) per RPC-API-SPEC.
     * Returns allow | reject | unsure; when reject, rule_id and message are set.
     */
    qaCheck(hexBytecode: string, purposeCategory?: string, descriptionHash?: string, assetName?: string, assetSymbol?: string): Promise<QaCheckResponse>;
    /** Request testnet BOING (only when node is started with --faucet-enable). Params: 32-byte account ID (hex). Rate limited per account. */
    faucetRequest(hexAccountId: string): Promise<FaucetResult>;
    /**
     * Testnet one-time validator grant: tops the account up to the open-validator bond plus fees
     * (102 BOING by default), once per account. Errors with `-32016` and `data.reason`
     * `faucet_grant_used`, `faucet_grant_not_needed`, `faucet_grant_daily_budget` or `faucet_grant_ip_limit`.
     */
    faucetValidatorGrant(hexAccountId: string): Promise<FaucetValidatorGrantResult>;
}
/** One row of `boing_getAccountTransactions`. */
export interface BoingAccountTransaction {
    tx_id: string;
    block_height: number;
    tx_index: number;
    timestamp: number;
    sender: string;
    nonce: number;
    direction: 'in' | 'out';
    roles: string[];
    payload: {
        kind: string;
        to?: string;
        amount?: string;
        contract?: string;
        calldata_len?: number;
        node_id?: string;
        steps?: Array<{
            kind: string;
            to?: string;
            amount?: string;
            contract?: string;
            calldata_len?: number;
        }>;
    };
    success: boolean | null;
    error: string | null;
    gas_used: number | null;
}
/** `boing_getBridgeStatus` result. Amounts are base-unit decimal strings. */
export interface BridgeStatusResult {
    active_from_height: number | null;
    as_of_height: number;
    as_of_timestamp: number;
    boing_chain_id: number | null;
    paired_base_chain_id: number | null;
    escrow: string;
    escrow_balance: string;
    claim_limits: {
        per_claim: string;
        per_day: string;
        window_secs: number;
        window: number;
        claimed_in_window: string;
        remaining_in_window: string;
    } | null;
    claim_quorum: {
        counting: number;
        needed: number;
        attestors: {
            validator: string;
            attestor: string;
            registered: boolean;
        }[];
    };
}
/** One multisig proposal in `boing_getMultisig`. */
export interface MultisigProposalInfo {
    id: number;
    /** `open`, `executed`, `expired`, or `voided` (the owners changed after it was proposed). */
    status: 'open' | 'executed' | 'expired' | 'voided';
    action: {
        type: 'transfer';
        to: string;
        amount: string;
        amount_boing: string;
    } | {
        type: 'set_owners';
        owners: string[];
        threshold: number;
    };
    /**
     * `multisigActionHash(action)` (`0x` hex). Convenience only: compute the hash from the action you
     * show the signer, so a lying node can't get an approval for a different action.
     */
    action_hash?: string;
    approvals: number;
    approved_by: string[];
    expires_at: number;
    epoch: number;
}
/** `boing_getMultisig` result. Amounts are base-unit decimal strings. */
export interface MultisigResult {
    multisig: {
        account: string;
        threshold: number;
        owners: string[];
        epoch: number;
        balance: string;
        balance_boing: string;
        proposal_count: number;
        /** Oldest proposal id the node read (it reads the newest 4,096 ids at most). */
        scanned_from_id?: number;
        proposals: MultisigProposalInfo[];
    } | null;
    as_of_height: number;
    as_of_timestamp: number;
    /** `null` when multisig is off on this node. */
    active_from_height: number | null;
}
/** One native vesting schedule (`boing_getVestingSchedule`). Amounts are base-unit decimal strings. */
export interface VestingSchedule {
    id: number;
    beneficiary: string;
    creator: string;
    amount: string;
    amount_boing: string;
    claimed: string;
    unlocked: string;
    claimable: string;
    locked: string;
    first_unlock_time: number;
    period_secs: number;
    period_count: number;
    steps_unlocked: number;
    next_unlock_time: number | null;
    end_time: number;
}
export interface VestingScheduleResult {
    schedule: VestingSchedule | null;
    schedule_count: number;
    escrow: string;
    as_of_height: number;
    as_of_timestamp: number;
    /** Height from which vesting txs execute on this node; null = never. */
    active_from_height: number | null;
}
/** One paid validator in a monthly reward pool settlement. Amounts are base-unit decimal strings. */
export interface StakingRewardPoolPayout {
    validator: string;
    amount: string;
    amount_boing: string;
    uptime_bps: number;
}
/** Monthly reward pool settlement (`boing_getStakingRewardPoolSettlement`). */
export interface StakingRewardPoolSettlement {
    index: number;
    month: number;
    settled_at: number;
    budget: string;
    budget_boing: string;
    paid: string;
    paid_boing: string;
    validators_tracked: number;
    payouts: StakingRewardPoolPayout[];
}
export interface StakingRewardPoolSettlementResult {
    settlement: StakingRewardPoolSettlement | null;
    settlement_count: number;
    as_of_height: number;
}
/** A validator's record for the reward pool month in progress. */
export interface StakingRewardPoolValidator {
    validator: string;
    /** Decimal string, 3 decimals. */
    produced_blocks: string;
    /** Decimal string, 3 decimals (each block counts 1/n per validator in the set). */
    expected_blocks: string;
    present_blocks: string;
    uptime_bps: number;
    qualifies: boolean;
    /** What it would receive if the month ended at the head block. */
    estimated_payout: string;
    estimated_payout_boing: string;
}
export interface StakingRewardPoolResult {
    pool: string;
    balance: string;
    balance_boing: string;
    /** Height from which the pool runs on this node; null = off. */
    active_from_height: number | null;
    /** Validators never paid from the pool (mainnet beta: the team validator). */
    excluded: string[];
    rules: {
        month_secs: number;
        monthly_budget: string;
        monthly_budget_boing: string;
        uptime_threshold_bps: number;
        min_shares: number;
    };
    current_month: {
        started: boolean;
        start_time: number | null;
        month: number;
        month_start_time: number | null;
        settles_after: number | null;
        total_blocks: string;
        budget: string;
        budget_boing: string;
        validators: StakingRewardPoolValidator[];
    };
    settlement_count: number;
    latest_settlement: StakingRewardPoolSettlement | null;
    as_of_height: number;
    as_of_timestamp: number;
}
export interface BoingAccountTransactionsPage {
    account: string;
    head_height: number;
    transactions: BoingAccountTransaction[];
    next_cursor: string | null;
}
//# sourceMappingURL=client.d.ts.map