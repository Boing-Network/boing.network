/**
 * Boing JSON-RPC client — typed methods for all node RPCs.
 */

import { BoingRpcError, isRetriableBoingRpcError } from './errors.js';
import { parseRetryAfterMs } from './retryAfter.js';
import type {
  AccountBalance,
  AccountProof,
  AccountState,
  Block,
  ExecutionReceipt,
  GetLogsFilter,
  RpcLogEntry,
  FaucetResult,
  FaucetValidatorGrantResult,
  QaCheckResponse,
  QaPoolConfigResult,
  QaStatsResult,
  QaPoolListResult,
  QaPoolVoteResult,
  ListSlashRecordsParams,
  ListSlashRecordsResult,
  ReverifySlashAppealBallotsParams,
  ReverifySlashAppealBallotsResult,
  SubmitSlashAppealResult,
  ResolveSlashAppealResult,
  RegisterDappResult,
  SimulateResult,
  SubmitIntentResult,
  SubmitTransactionResult,
  SyncState,
  NetworkInfo,
  BoingHealth,
  RpcMethodCatalog,
  RpcOpenApiDocument,
  BoingRpcPreflightResult,
  ContractStorageWord,
  ContractCode,
  DexPoolListPage,
  DexTokenListPage,
  DexTokenListRow,
  TokenListPage,
  TokenMetadata,
  VerifyProofResult,
  OperatorApplyQaPolicyResult,
  QaRegistryResult,
  NetworkFeePolicyResult,
  JsonRpcBatchResponseItem,
} from './types.js';
import { bytesToHex, ensureHex, validateHex32 } from './hex.js';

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

function proposalId(value: number): number {
  if (!Number.isSafeInteger(value) || value < 0) throw new RangeError('Invalid proposal ID');
  return value;
}

const DEFAULT_RPC_ID = 1;
const DEFAULT_TIMEOUT_MS = 30_000;
const DEFAULT_RETRY_BASE_MS = 250;

/**
 * Cloudflare Workers (and some other runtimes) throw "Illegal invocation" if the native `fetch`
 * is stored and called as a plain function — it must be invoked as a bound call.
 */
function defaultFetchImpl(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  return globalThis.fetch(input, init);
}

function sleepMs(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function generateClientRequestId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `boing-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}

/** Node/CLI only — browsers forbid setting `User-Agent` on fetch. */
function isNonBrowserRuntime(): boolean {
  return typeof globalThis === 'undefined' || typeof (globalThis as { document?: unknown }).document === 'undefined';
}

/**
 * Default UA for Node/CLI calls to public RPC (some CDN/WAF edges return HTTP 403 for empty/bot UA).
 * Overridable via {@link BoingClientConfig.extraHeaders}.
 */
export const BOING_SDK_DEFAULT_USER_AGENT = 'boing-sdk/json-rpc';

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
export class BoingClient {
  private readonly baseUrl: string;
  private readonly fetchImpl: typeof fetch;
  private readonly timeoutMs: number;
  private readonly extraHeaders: Record<string, string>;
  private readonly maxRetries: number;
  private readonly retryBaseDelayMs: number;
  private readonly generateRequestId: boolean;
  private id = DEFAULT_RPC_ID;
  /** From the last JSON-RPC **`POST /`** response header **`x-request-id`** (when present). */
  private lastXRequestId: string | undefined;

  constructor(config: string | BoingClientConfig) {
    if (typeof config === 'string') {
      this.baseUrl = config.replace(/\/$/, '');
      this.fetchImpl = defaultFetchImpl;
      this.timeoutMs = DEFAULT_TIMEOUT_MS;
      this.extraHeaders = {};
      this.maxRetries = 0;
      this.retryBaseDelayMs = DEFAULT_RETRY_BASE_MS;
      this.generateRequestId = false;
    } else {
      this.baseUrl = config.baseUrl.replace(/\/$/, '');
      this.fetchImpl = config.fetch ?? defaultFetchImpl;
      this.timeoutMs = config.timeoutMs ?? DEFAULT_TIMEOUT_MS;
      this.extraHeaders = { ...(config.extraHeaders ?? {}) };
      this.maxRetries = Math.max(0, config.maxRetries ?? 0);
      this.retryBaseDelayMs = Math.max(0, config.retryBaseDelayMs ?? DEFAULT_RETRY_BASE_MS);
      this.generateRequestId = config.generateRequestId === true;
    }
  }

  /** Normalized RPC origin (no trailing slash). */
  getBaseUrl(): string {
    return this.baseUrl;
  }

  /**
   * Correlation id from the most recent JSON-RPC **`POST /`** response (**`x-request-id`**).
   * Useful for support UI when CORS exposes this header on the response.
   */
  getLastXRequestId(): string | undefined {
    return this.lastXRequestId;
  }

  private recordRequestIdFromResponse(res: Response): void {
    const v = res.headers.get('x-request-id')?.trim();
    this.lastXRequestId = v && v.length > 0 ? v : undefined;
  }

  private rpcExtraHeaders(): Record<string, string> {
    const h: Record<string, string> = { ...this.extraHeaders };
    if (this.generateRequestId) {
      h['X-Request-Id'] = generateClientRequestId();
    }
    if (
      isNonBrowserRuntime() &&
      h['User-Agent'] == null &&
      h['user-agent'] == null
    ) {
      h['User-Agent'] = BOING_SDK_DEFAULT_USER_AGENT;
    }
    return h;
  }

  private async requestOnce<T>(method: string, params: unknown[] = []): Promise<T> {
    const body = {
      jsonrpc: '2.0',
      id: this.id++,
      method,
      params,
    };
    const controller = this.timeoutMs > 0 ? new AbortController() : null;
    const timeoutId = controller
      ? setTimeout(() => controller.abort(), this.timeoutMs)
      : null;
    try {
      const headers: Record<string, string> = {
        'Content-Type': 'application/json',
        ...this.rpcExtraHeaders(),
      };
      const res = await this.fetchImpl(this.baseUrl, {
        method: 'POST',
        headers,
        body: JSON.stringify(body),
        signal: controller?.signal,
      });
      this.recordRequestIdFromResponse(res);
      if (!res.ok) {
        const retryAfterMs = parseRetryAfterMs(res.headers.get('retry-after'));
        let detail = (res.statusText ?? '').trim();
        let bodyText = '';
        try {
          bodyText = (await res.text()).trim().slice(0, 400);
          if (bodyText.length > 0) {
            detail = detail.length > 0 ? `${detail} — ${bodyText}` : bodyText;
          }
        } catch {
          /* ignore body read errors */
        }
        let msg =
          detail.length > 0 ? `HTTP ${res.status}: ${detail}` : `HTTP ${res.status}`;
        if (res.status === 413) {
          msg = `HTTP 413: JSON-RPC body exceeds this node limit (operators can raise BOING_RPC_MAX_BODY_MB). ${msg}`;
        }
        if (res.status === 429 && bodyText.length > 0) {
          try {
            const j = JSON.parse(bodyText) as {
              error?: { code: number; message: string; data?: unknown };
            };
            if (j.error != null) {
              throw new BoingRpcError(
                j.error.code,
                j.error.message,
                j.error.data,
                method,
                retryAfterMs,
              );
            }
          } catch (e) {
            if (e instanceof BoingRpcError) throw e;
          }
        }
        throw new BoingRpcError(-32000, msg, undefined, method, retryAfterMs);
      }
      const json = (await res.json()) as {
        jsonrpc?: string;
        id?: number;
        result?: T;
        error?: { code: number; message: string; data?: unknown };
      };
      if (json.error != null) {
        throw new BoingRpcError(
          json.error.code,
          json.error.message,
          json.error.data,
          method
        );
      }
      if (!('result' in json)) {
        throw new BoingRpcError(
          -32000,
          'Invalid RPC response: no result or error',
          undefined,
          method
        );
      }
      return json.result as T;
    } catch (err) {
      if (err instanceof BoingRpcError) throw err;
      if (err instanceof Error && err.name === 'AbortError') {
        throw new BoingRpcError(
          -32000,
          `Request timed out after ${this.timeoutMs}ms`,
          undefined,
          method
        );
      }
      throw new BoingRpcError(
        -32000,
        err instanceof Error ? err.message : String(err),
        undefined,
        method
      );
    } finally {
      if (timeoutId != null) clearTimeout(timeoutId);
    }
  }

  private async request<T>(method: string, params: unknown[] = []): Promise<T> {
    let lastErr: unknown;
    const attempts = 1 + this.maxRetries;
    for (let attempt = 0; attempt < attempts; attempt++) {
      try {
        return await this.requestOnce<T>(method, params);
      } catch (e) {
        lastErr = e;
        if (attempt >= attempts - 1 || !isRetriableBoingRpcError(e)) {
          throw e;
        }
        const backoff = this.retryBaseDelayMs * Math.pow(2, attempt);
        const ra = e instanceof BoingRpcError ? e.retryAfterMs : undefined;
        const delay = ra != null && ra > 0 ? Math.max(backoff, ra) : backoff;
        if (delay > 0) await sleepMs(delay);
      }
    }
    throw lastErr;
  }

  private async requestBatchOnce(
    calls: ReadonlyArray<{ method: string; params?: unknown[] }>,
  ): Promise<JsonRpcBatchResponseItem[]> {
    const BATCH = 'jsonrpc.batch';
    const batchBody = calls.map((c) => ({
      jsonrpc: '2.0' as const,
      id: this.id++,
      method: c.method,
      params: c.params ?? [],
    }));
    const controller = this.timeoutMs > 0 ? new AbortController() : null;
    const timeoutId = controller
      ? setTimeout(() => controller.abort(), this.timeoutMs)
      : null;
    try {
      const headers: Record<string, string> = {
        'Content-Type': 'application/json',
        ...this.rpcExtraHeaders(),
      };
      const res = await this.fetchImpl(this.baseUrl, {
        method: 'POST',
        headers,
        body: JSON.stringify(batchBody),
        signal: controller?.signal,
      });
      this.recordRequestIdFromResponse(res);
      if (!res.ok) {
        const retryAfterMs = parseRetryAfterMs(res.headers.get('retry-after'));
        let detail = (res.statusText ?? '').trim();
        let bodyText = '';
        try {
          bodyText = (await res.text()).trim().slice(0, 400);
          if (bodyText.length > 0) {
            detail = detail.length > 0 ? `${detail} — ${bodyText}` : bodyText;
          }
        } catch {
          /* ignore body read errors */
        }
        const msg =
          detail.length > 0 ? `HTTP ${res.status}: ${detail}` : `HTTP ${res.status}`;
        if (res.status === 429 && bodyText.length > 0) {
          try {
            const j = JSON.parse(bodyText) as {
              error?: { code: number; message: string; data?: unknown };
            };
            if (j.error != null) {
              throw new BoingRpcError(
                j.error.code,
                j.error.message,
                j.error.data,
                BATCH,
                retryAfterMs,
              );
            }
          } catch (e) {
            if (e instanceof BoingRpcError) throw e;
          }
        }
        throw new BoingRpcError(-32000, msg, undefined, BATCH, retryAfterMs);
      }
      const json: unknown = await res.json();
      if (!Array.isArray(json)) {
        throw new BoingRpcError(
          -32000,
          'Invalid RPC response: expected JSON array for batch',
          undefined,
          BATCH,
        );
      }
      // JSON-RPC servers can return batch responses in any order.
      const responses = new Map(json.map(item => [item?.id, item]));
      if (json.length !== batchBody.length || responses.size !== batchBody.length ||
          batchBody.some(call => !responses.has(call.id))) {
        throw new BoingRpcError(-32000, 'Incomplete or duplicate batch response ids', undefined, BATCH);
      }
      return batchBody.map(call => responses.get(call.id));
    } catch (err) {
      if (err instanceof BoingRpcError) throw err;
      if (err instanceof Error && err.name === 'AbortError') {
        throw new BoingRpcError(
          -32000,
          `Request timed out after ${this.timeoutMs}ms`,
          undefined,
          BATCH,
        );
      }
      throw new BoingRpcError(
        -32000,
        err instanceof Error ? err.message : String(err),
        undefined,
        BATCH,
      );
    } finally {
      if (timeoutId != null) clearTimeout(timeoutId);
    }
  }

  /**
   * POST a JSON-RPC **batch** (JSON array of requests). Assigns monotonic numeric `id`s; returns the response array in order.
   */
  async requestBatch(
    calls: ReadonlyArray<{ method: string; params?: unknown[] }>,
  ): Promise<JsonRpcBatchResponseItem[]> {
    let lastErr: unknown;
    const attempts = 1 + this.maxRetries;
    for (let attempt = 0; attempt < attempts; attempt++) {
      try {
        return await this.requestBatchOnce(calls);
      } catch (e) {
        lastErr = e;
        if (attempt >= attempts - 1 || !isRetriableBoingRpcError(e)) {
          throw e;
        }
        const backoff = this.retryBaseDelayMs * Math.pow(2, attempt);
        const ra = e instanceof BoingRpcError ? e.retryAfterMs : undefined;
        const delay = ra != null && ra > 0 ? Math.max(backoff, ra) : backoff;
        if (delay > 0) await sleepMs(delay);
      }
    }
    throw lastErr;
  }

  /**
   * `GET {baseUrl}/live` — process is up (no chain read; for orchestrator liveness).
   * Uses the same `extraHeaders` as JSON-RPC (e.g. auth in front of the node).
   */
  async checkHttpLive(): Promise<boolean> {
    try {
      const res = await this.fetchImpl(`${this.baseUrl}/live`, {
        method: 'GET',
        headers: this.rpcExtraHeaders(),
      });
      return res.ok;
    } catch {
      return false;
    }
  }

  /**
   * `GET {baseUrl}/ready` — node can serve RPC (read lock on state). Returns false on **503** when
   * the node enforces **`BOING_RPC_READY_MIN_PEERS`** and peer count is too low.
   */
  async checkHttpReady(): Promise<boolean> {
    try {
      const res = await this.fetchImpl(`${this.baseUrl}/ready`, {
        method: 'GET',
        headers: this.rpcExtraHeaders(),
      });
      return res.ok;
    } catch {
      return false;
    }
  }

  /**
   * One round-trip sanity check for dashboards and CI: `health`, supported method count,
   * optional catalog size, whether OpenAPI JSON is exposed, plain HTTP `/live` + `/ready`,
   * and a small JSON-RPC **batch** probe (`jsonrpcBatchOk`).
   */
  async preflightRpc(): Promise<BoingRpcPreflightResult> {
    const [
      health,
      supported,
      httpLiveOk,
      httpReadyOk,
      httpOpenApiJsonOk,
      wellKnownBoingRpcOk,
      httpLiveJsonOk,
    ] = await Promise.all([
      this.health(),
      this.rpcSupportedMethods(),
      this.checkHttpLive(),
      this.checkHttpReady(),
      this.checkHttpOpenApiJson(),
      this.checkWellKnownBoingRpc(),
      this.checkHttpLiveJson(),
    ]);
    let catalogMethodCount: number | null = null;
    try {
      const cat = await this.getRpcMethodCatalog();
      catalogMethodCount = cat.methods?.length ?? 0;
    } catch {
      catalogMethodCount = null;
    }
    let openApiPresent = false;
    try {
      const oa = await this.getRpcOpenApi();
      openApiPresent = typeof oa === 'object' && oa !== null && 'openapi' in oa;
    } catch {
      openApiPresent = false;
    }
    let jsonrpcBatchOk = false;
    try {
      const batch = await this.requestBatch([
        { method: 'boing_chainHeight', params: [] },
        { method: 'boing_clientVersion', params: [] },
      ]);
      jsonrpcBatchOk =
        batch.length === 2 &&
        batch[0]?.error == null &&
        batch[1]?.error == null &&
        typeof batch[0]?.result === 'number' &&
        typeof batch[1]?.result === 'string';
    } catch {
      jsonrpcBatchOk = false;
    }
    return {
      health,
      supportedMethodCount: supported.length,
      catalogMethodCount,
      openApiPresent,
      httpLiveOk,
      httpReadyOk,
      jsonrpcBatchOk,
      httpOpenApiJsonOk,
      wellKnownBoingRpcOk,
      httpLiveJsonOk,
    };
  }

  /** `GET {baseUrl}/openapi.json` — same document as `boing_getRpcOpenApi` when the node exposes it. */
  async checkHttpOpenApiJson(): Promise<boolean> {
    try {
      const res = await this.fetchImpl(`${this.baseUrl}/openapi.json`, {
        method: 'GET',
        headers: this.rpcExtraHeaders(),
      });
      if (!res.ok) return false;
      const ct = res.headers.get('content-type') ?? '';
      if (!ct.includes('application/json')) return false;
      const j: unknown = await res.json();
      return typeof j === 'object' && j !== null && 'openapi' in j;
    } catch {
      return false;
    }
  }

  /** `GET {baseUrl}/.well-known/boing-rpc` — path hints for HTTP discovery. */
  async checkWellKnownBoingRpc(): Promise<boolean> {
    try {
      const res = await this.fetchImpl(`${this.baseUrl}/.well-known/boing-rpc`, {
        method: 'GET',
        headers: this.rpcExtraHeaders(),
      });
      if (!res.ok) return false;
      const j: unknown = await res.json();
      return typeof j === 'object' && j !== null && 'schema_version' in j;
    } catch {
      return false;
    }
  }

  /** `GET {baseUrl}/live.json` — JSON liveness probe. */
  async checkHttpLiveJson(): Promise<boolean> {
    try {
      const res = await this.fetchImpl(`${this.baseUrl}/live.json`, {
        method: 'GET',
        headers: this.rpcExtraHeaders(),
      });
      if (!res.ok) return false;
      const j: unknown = await res.json();
      return typeof j === 'object' && j !== null && (j as { ok?: boolean }).ok === true;
    } catch {
      return false;
    }
  }

  /**
   * **`GET {baseUrl}/openapi.json`** — same OpenAPI document as **`boing_getRpcOpenApi`**, without a JSON-RPC round-trip.
   * Prefer this in browser devtools panels; throws **`BoingRpcError`** when the response is not OK or not JSON.
   */
  async fetchOpenApiViaHttp(): Promise<RpcOpenApiDocument> {
    const res = await this.fetchImpl(`${this.baseUrl}/openapi.json`, {
      method: 'GET',
      headers: this.rpcExtraHeaders(),
    });
    if (!res.ok) {
      throw new BoingRpcError(
        -32000,
        `HTTP ${res.status}: could not load OpenAPI from /openapi.json`,
        undefined,
        'GET /openapi.json',
      );
    }
    const ct = res.headers.get('content-type') ?? '';
    if (!ct.includes('application/json')) {
      throw new BoingRpcError(
        -32000,
        'GET /openapi.json: expected application/json Content-Type',
        undefined,
        'GET /openapi.json',
      );
    }
    const j: unknown = await res.json();
    if (typeof j !== 'object' || j === null || !('openapi' in j)) {
      throw new BoingRpcError(
        -32000,
        'GET /openapi.json: response is not a valid OpenAPI root object',
        undefined,
        'GET /openapi.json',
      );
    }
    return j as RpcOpenApiDocument;
  }

  /** Current chain height (tip block number). */
  async chainHeight(): Promise<number> {
    return this.request<number>('boing_chainHeight', []);
  }

  /** Build identity string for this node (e.g. `boing-node/0.1.0`). Params: `[]`. */
  async clientVersion(): Promise<string> {
    return this.request<string>('boing_clientVersion', []);
  }

  async governanceListProposals(): Promise<{ proposals: GovernanceProposal[] }> {
    return this.request('boing_governanceListProposals');
  }

  async governanceGetProposal(id: number): Promise<GovernanceProposal | null> {
    return this.request('boing_governanceGetProposal', [proposalId(id)]);
  }

  /** Operator writes are sent once, even when read retries are enabled. */
  async governancePropose(key: 'qa_registry' | 'qa_pool_config' | 'network_fee_config', valueJson: string) {
    return this.requestOnce<{ ok: boolean; id: number }>('boing_governancePropose', [key, valueJson]);
  }

  async governanceVote(id: number, voter: string, approve: boolean, weight?: bigint) {
    const params: unknown[] = [proposalId(id), validateHex32(voter), approve];
    if (weight !== undefined) {
      if (weight < 0n || weight >= (1n << 128n)) throw new RangeError('weight must fit u128');
      params.push(weight.toString());
    }
    return this.requestOnce<Record<string, unknown>>('boing_governanceVote', params);
  }

  async governanceAdvanceCooling(id: number) {
    return this.requestOnce<Record<string, unknown>>('boing_governanceAdvanceCooling', [proposalId(id)]);
  }

  async governanceAdvanceExecution(id: number) {
    return this.requestOnce<Record<string, unknown>>('boing_governanceAdvanceExecution', [proposalId(id)]);
  }

  async governanceExecute(id: number) {
    return this.requestOnce<Record<string, unknown>>('boing_governanceExecute', [proposalId(id)]);
  }

  async getBlobAccess(blobId: string | Uint8Array): Promise<BlobAccess | null> {
    const id = typeof blobId === 'string' ? blobId : validateHex32(bytesToHex(blobId));
    return this.request('boing_getBlobAccess', [id]);
  }

  async listBlsDualKeys(): Promise<Record<string, unknown>> {
    return this.request('boing_listBlsDualKeys');
  }

  /** Operator only. The caller supplies an existing proof of possession. */
  async registerBlsDualKey(accountId: string, publicKey: string, proof: string, chainId?: bigint) {
    const params = [validateHex32(accountId), publicKey, proof];
    if (chainId !== undefined) {
      if (chainId < 0n || chainId >= (1n << 64n)) throw new RangeError('chainId must fit u64');
      params.push(chainId.toString());
    }
    return this.requestOnce<Record<string, unknown>>('boing_registerBlsDualKey', params);
  }

  async verifyBlsAggregate(input: { message: string; aggregate: string; accountIds: string[] }) {
    return this.request<Record<string, unknown>>('boing_verifyBlsAggregate', [input]);
  }

  async verifyBlsAggregateResolve(input: {
    appealId: number; approved: boolean; signerBitset: string; aggregate: string;
    slashId?: number; signerPubkeys?: string[]; chainId?: number; pinned?: string[];
  }) {
    return this.request<Record<string, unknown>>('boing_verifyBlsAggregateResolve', [input]);
  }

  /**
   * Alphabetically sorted `boing_*` method names implemented by this binary (discovery). Params: `[]`.
   */
  async rpcSupportedMethods(): Promise<string[]> {
    return this.request<string[]>('boing_rpcSupportedMethods', []);
  }

  /** Embedded JSON Schema-style catalog for codegen (params `[]`). See `boing_getNetworkInfo.developer`. */
  async getRpcMethodCatalog(): Promise<RpcMethodCatalog> {
    return this.request<RpcMethodCatalog>('boing_getRpcMethodCatalog', []);
  }

  /** Minimal OpenAPI 3.1 document for `POST /` JSON-RPC and `GET /ws` (params `[]`). */
  async getRpcOpenApi(): Promise<RpcOpenApiDocument> {
    return this.request<RpcOpenApiDocument>('boing_getRpcOpenApi', []);
  }

  /**
   * Liveness and build identity (params `[]`). Prefer this over `boing_chainHeight` for load balancers:
   * includes `client_version`, optional `chain_id` / `chain_name` from node env, and `head_height`.
   */
  async health(): Promise<BoingHealth> {
    return this.request<BoingHealth>('boing_health', []);
  }

  /**
   * Committed chain tip: `head_height`, `finalized_height` (same as head today), and tip `latest_block_hash`.
   * See RPC-API-SPEC.md — finality semantics.
   */
  async getSyncState(): Promise<SyncState> {
    return this.request<SyncState>('boing_getSyncState', []);
  }

  /**
   * Validator set with status, proposal uptime, missed count and bond (`boing_getValidators`, params `[]`).
   * `mode` is `static`, `stake` or `open`; open-mode details are under `open`.
   */
  async getValidators(): Promise<import('./boingOpenValidator.js').BoingValidatorsReport> {
    return this.request('boing_getValidators', []);
  }

  /** Active record for `name` (`alice` or `alice.boing`), or null (`boing_resolveName`). */
  async resolveName(name: string): Promise<import('./boingNames.js').BoingNameRecord | null> {
    return this.request('boing_resolveName', [name]);
  }

  /** Verified primary name of an address, or null (`boing_reverseName`). */
  async reverseName(addressHex: string): Promise<import('./boingNames.js').BoingReverseName | null> {
    return this.request('boing_reverseName', [addressHex]);
  }

  /** Validity, availability, rent, record (any status) and registry params (`boing_getNameInfo`). */
  async getNameInfo(name: string): Promise<import('./boingNames.js').BoingNameInfo> {
    return this.request('boing_getNameInfo', [name]);
  }

  /**
   * Native vesting schedule by id (`boing_getVestingSchedule`). `schedule` is null when the id was
   * never created. Amounts are base-unit decimal strings, evaluated at the head block's timestamp.
   */
  async getVestingSchedule(scheduleId: bigint | number): Promise<VestingScheduleResult> {
    return this.request('boing_getVestingSchedule', [Number(scheduleId)]);
  }

  /**
   * Native multisig by account (`boing_getMultisig`): owners, threshold, balance and proposals
   * (newest first; open only unless `proposals: 'all'`). `multisig` is null when the account is
   * not a multisig.
   */
  async getMultisig(
    multisigHex: string,
    opts?: { proposals?: 'open' | 'all' }
  ): Promise<MultisigResult> {
    const params: unknown[] = [multisigHex];
    if (opts?.proposals) params.push({ proposals: opts.proposals });
    return this.request('boing_getMultisig', params);
  }

  /**
   * Boing ↔ Base bridge status (`boing_getBridgeStatus`): activation height, escrow balance, claim
   * limits with what today's UTC window has used, and the attestor key of each counting validator.
   */
  async getBridgeStatus(): Promise<BridgeStatusResult> {
    return this.request('boing_getBridgeStatus', []);
  }

  /**
   * Staking reward pool (`boing_getStakingRewardPool`): balance, rules, the month in progress with
   * each validator's uptime and estimated payout, and the latest monthly settlement.
   */
  async getStakingRewardPool(): Promise<StakingRewardPoolResult> {
    return this.request('boing_getStakingRewardPool', []);
  }

  /**
   * One monthly reward pool settlement by 0-based index (`boing_getStakingRewardPoolSettlement`).
   * `settlement` is null for an index not reached yet.
   */
  async getStakingRewardPoolSettlement(
    index: bigint | number
  ): Promise<StakingRewardPoolSettlementResult> {
    return this.request('boing_getStakingRewardPoolSettlement', [Number(index)]);
  }

  /** MVP caps / activation for L1 media blobs (`boing_getMediaBlobParams`). */
  async getMediaBlobParams(): Promise<Record<string, unknown>> {
    return this.request('boing_getMediaBlobParams', []);
  }

  /** Sidecar metadata for a content-addressed blob, or null (`boing_getBlobMeta`). */
  async getBlobMeta(blobId: string | Uint8Array): Promise<Record<string, unknown> | null> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_getBlobMeta', [id]);
  }

  /** Bytes + meta for a media blob, or null (`boing_getBlob`). */
  async getBlob(
    blobId: string | Uint8Array,
  ): Promise<{ meta: Record<string, unknown>; dataHex: string } | null> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_getBlob', [id]);
  }

  /** Light-client DAS sample for one chunk (`boing_getBlobDasSample`), or null. */
  async getBlobDasSample(
    blobId: string | Uint8Array,
    chunkIndex: number,
  ): Promise<Record<string, unknown> | null> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_getBlobDasSample', [id, chunkIndex]);
  }

  /**
   * DAS light-client sample batch (`boing_getBlobDasLightClientBatch`), or null.
   * Includes StubBlake3V0 succinct proof envelope (not a SNARK). Optional `vrfOutput` binds indices.
   */
  async getBlobDasLightClientBatch(
    blobId: string | Uint8Array,
    sampleCount = 8,
    vrfOutput?: string | Uint8Array,
  ): Promise<Record<string, unknown> | null> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    const params: unknown[] = [id, sampleCount];
    if (vrfOutput !== undefined) {
      params.push(
        typeof vrfOutput === 'string'
          ? vrfOutput
          : `0x${Array.from(vrfOutput, (b) => b.toString(16).padStart(2, '0')).join('')}`,
      );
    }
    return this.request('boing_getBlobDasLightClientBatch', params);
  }

  /** Upsert a node-local sample offer (`boing_putBlobSampleOffer`) — not consensus. */
  async putBlobSampleOffer(offer: {
    blobId: string | Uint8Array;
    chunkIndex: number;
    chunkCount: number;
    provider: string;
    askFee: bigint | string | number;
    expiresAtHeight?: bigint | string | number;
  }): Promise<Record<string, unknown>> {
    const blobId =
      typeof offer.blobId === 'string'
        ? offer.blobId
        : `0x${Array.from(offer.blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_putBlobSampleOffer', [
      {
        blobId,
        chunkIndex: offer.chunkIndex,
        chunkCount: offer.chunkCount,
        provider: offer.provider,
        askFee: offer.askFee.toString(),
        expiresAtHeight: (offer.expiresAtHeight ?? 0).toString(),
      },
    ]);
  }

  /** List node-local sample offers for a blob (`boing_listBlobSampleOffers`). */
  async listBlobSampleOffers(
    blobId: string | Uint8Array,
    chunkIndex?: number,
  ): Promise<Record<string, unknown>> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    const params: unknown[] = [id];
    if (chunkIndex !== undefined) params.push(chunkIndex);
    return this.request('boing_listBlobSampleOffers', params);
  }

  /** Match preferring consensus-replay book, then local (`boing_matchBlobSampleOffer`). */
  async matchBlobSampleOffer(input: {
    blobId: string | Uint8Array;
    chunkIndex: number;
    chunkCount: number;
    payer: string;
    paidFee: bigint | string | number;
    provider?: string;
    protocolSampleFee?: bigint | string | number;
  }): Promise<Record<string, unknown>> {
    const blobId =
      typeof input.blobId === 'string'
        ? input.blobId
        : `0x${Array.from(input.blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_matchBlobSampleOffer', [
      {
        blobId,
        chunkIndex: input.chunkIndex,
        chunkCount: input.chunkCount,
        payer: input.payer,
        paidFee: input.paidFee.toString(),
        ...(input.provider ? { provider: input.provider } : {}),
        ...(input.protocolSampleFee !== undefined
          ? { protocolSampleFee: input.protocolSampleFee.toString() }
          : {}),
      },
    ]);
  }

  /** Quote settle fees against best offer (`boing_quoteBlobSampleSettle`). */
  async quoteBlobSampleSettle(input: {
    blobId: string | Uint8Array;
    chunkIndex: number;
    protocolSampleFee?: bigint | string | number;
  }): Promise<Record<string, unknown>> {
    const blobId =
      typeof input.blobId === 'string'
        ? input.blobId
        : `0x${Array.from(input.blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_quoteBlobSampleSettle', [
      {
        blobId,
        chunkIndex: input.chunkIndex,
        ...(input.protocolSampleFee !== undefined
          ? { protocolSampleFee: input.protocolSampleFee.toString() }
          : {}),
      },
    ]);
  }

  /** Verify StubBlake3V0 succinct DAS envelope (`boing_verifyBlobDasSuccinctProof`). */
  async verifyBlobDasSuccinctProof(input: {
    blobId: string | Uint8Array;
    sampleCount?: number;
    vrfOutput?: string | Uint8Array;
    commitment?: string | Uint8Array;
  }): Promise<Record<string, unknown>> {
    const blobId =
      typeof input.blobId === 'string'
        ? input.blobId
        : `0x${Array.from(input.blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    const hex32 = (v: string | Uint8Array) =>
      typeof v === 'string'
        ? v
        : `0x${Array.from(v, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    return this.request('boing_verifyBlobDasSuccinctProof', [
      {
        blobId,
        sampleCount: input.sampleCount ?? 8,
        ...(input.vrfOutput !== undefined ? { vrfOutput: hex32(input.vrfOutput) } : {}),
        ...(input.commitment !== undefined ? { commitment: hex32(input.commitment) } : {}),
      },
    ]);
  }

  /** Leader-election VRF output for DAS LC (`boing_getLeaderVrfOutput`). Null under RoundRobin. */
  async getLeaderVrfOutput(round?: number): Promise<Record<string, unknown>> {
    return this.request(
      'boing_getLeaderVrfOutput',
      round === undefined ? [] : [round],
    );
  }

  /** SMT-resident sample offers (`boing_listSmtBlobSampleOffers`). */
  async listSmtBlobSampleOffers(
    blobId: string | Uint8Array,
    chunkIndex?: number,
  ): Promise<Record<string, unknown>> {
    const id =
      typeof blobId === 'string'
        ? blobId
        : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
    const params: unknown[] = [id];
    if (chunkIndex !== undefined) params.push(chunkIndex);
    return this.request('boing_listSmtBlobSampleOffers', params);
  }

  /**
   * Sample-serve challenges (`boing_listBlobSampleServeChallenges`).
   * Phase 24: pass string/bytes blobId, or `{ blobId?, status?, includeTerminal? }`.
   */
  async listBlobSampleServeChallenges(
    blobIdOrFilters:
      | string
      | Uint8Array
      | {
          blobId?: string;
          status?: 'open' | 'responded' | 'failedServe';
          includeTerminal?: boolean;
        } = {},
  ): Promise<Record<string, unknown>> {
    if (typeof blobIdOrFilters === 'string') {
      return this.request('boing_listBlobSampleServeChallenges', [blobIdOrFilters]);
    }
    if (blobIdOrFilters instanceof Uint8Array) {
      const id = `0x${Array.from(blobIdOrFilters, (b) =>
        b.toString(16).padStart(2, '0'),
      ).join('')}`;
      return this.request('boing_listBlobSampleServeChallenges', [id]);
    }
    const hasFilters = Object.keys(blobIdOrFilters).length > 0;
    return this.request(
      'boing_listBlobSampleServeChallenges',
      hasFilters ? [blobIdOrFilters] : [],
    );
  }

  /**
   * Phase 24 get-by-key (`boing_getBlobSampleServeChallenge`).
   * Returns null when missing.
   */
  async getBlobSampleServeChallenge(params: {
    blobId: string;
    chunkIndex: number;
    provider: string;
    challenger: string;
  }): Promise<Record<string, unknown> | null> {
    return this.request('boing_getBlobSampleServeChallenge', [params]);
  }

  /** Succinct DAS proof roadmap (`boing_getBlobDasSuccinctProofPlan`). */
  async getBlobDasSuccinctProofPlan(): Promise<Record<string, unknown>> {
    return this.request('boing_getBlobDasSuccinctProofPlan', []);
  }

  /** Availability + yearly rent for 1-25 names (`boing_checkNames`). */
  async checkNames(names: string[]): Promise<import('./boingNames.js').BoingCheckNamesResult> {
    return this.request('boing_checkNames', [names]);
  }

  /** Names owned by an address (active or in grace) (`boing_namesOwnedBy`). */
  async namesOwnedBy(addressHex: string): Promise<import('./boingNames.js').BoingNameRecord[]> {
    return this.request('boing_namesOwnedBy', [addressHex]);
  }

  /**
   * Committed transactions touching an account (sender, transfer / batch-step recipient, called contract,
   * or a log topic equal to the account), newest first (`boing_getAccountTransactions`).
   * Page with `next_cursor` (opaque `"<height>:<index>"`); `limit` 1..100 (default 25).
   */
  async getAccountTransactions(
    accountHex: string,
    opts: { cursor?: string | null; limit?: number } = {}
  ): Promise<BoingAccountTransactionsPage> {
    return this.request<BoingAccountTransactionsPage>('boing_getAccountTransactions', [
      validateHex32(accountHex),
      { cursor: opts.cursor ?? null, limit: opts.limit ?? 25 },
    ]);
  }
  /**
   * Network + tip snapshot for dApps (params `[]`). Includes `chain_native` (sums over committed accounts) and
   * `rpc.not_available` for capabilities this surface does not expose (e.g. staking APY).
   * See RPC-API-SPEC.md — `chain_id` / `chain_name` require node env `BOING_CHAIN_ID` / `BOING_CHAIN_NAME`.
   */
  async getNetworkInfo(): Promise<NetworkInfo> {
    return this.request<NetworkInfo>('boing_getNetworkInfo', []);
  }

  /** Get spendable balance for an account. Params: 32-byte account ID (hex). */
  async getBalance(hexAccountId: string): Promise<AccountBalance> {
    const hex = validateHex32(hexAccountId);
    return this.request<AccountBalance>('boing_getBalance', [hex]);
  }

  /** Get full account state (balance, nonce, stake). Params: 32-byte account ID (hex). */
  async getAccount(hexAccountId: string): Promise<AccountState> {
    const hex = validateHex32(hexAccountId);
    return this.request<AccountState>('boing_getAccount', [hex]);
  }

  /**
   * Get block by height. Returns null if not found.
   * @param includeReceipts when true, include per-tx receipts
   * @param includeCode when false, large byte fields (bytecode/calldata/blob data) are
   *   `{ omitted, size, hash }` stubs — preferred for explorer tip windows
   */
  async getBlockByHeight(
    height: number,
    includeReceipts?: boolean,
    includeCode?: boolean
  ): Promise<Block | null> {
    const params: unknown[] = [height];
    if (includeReceipts !== undefined || includeCode !== undefined) {
      params.push(includeReceipts === true);
    }
    if (includeCode !== undefined) {
      params.push(includeCode === true);
    }
    return this.request<Block | null>('boing_getBlockByHeight', params);
  }

  /** Receipt for an included tx (`Transaction.id` hex), or `null` if unknown. */
  async getTransactionReceipt(hexTxId: string): Promise<ExecutionReceipt | null> {
    return this.request<ExecutionReceipt | null>('boing_getTransactionReceipt', [validateHex32(hexTxId)]);
  }

  /**
   * Bounded log query over committed blocks (see RPC-API-SPEC — max block span and result cap on the node).
   * Optional `address` is normalized to 32-byte hex when provided.
   */
  async getLogs(filter: GetLogsFilter): Promise<RpcLogEntry[]> {
    const payload: Record<string, unknown> = {
      fromBlock: filter.fromBlock,
      toBlock: filter.toBlock,
    };
    if (filter.address != null && filter.address !== '') {
      payload.address = validateHex32(filter.address);
    }
    if (filter.topics != null) {
      payload.topics = filter.topics;
    }
    return this.request<RpcLogEntry[]>('boing_getLogs', [payload]);
  }

  /** Get block by hash. Params: 32-byte block hash (hex). See {@link getBlockByHeight} for flags. */
  async getBlockByHash(
    hexBlockHash: string,
    includeReceipts?: boolean,
    includeCode?: boolean
  ): Promise<Block | null> {
    const hex = validateHex32(hexBlockHash);
    const params: unknown[] = [hex];
    if (includeReceipts !== undefined || includeCode !== undefined) {
      params.push(includeReceipts === true);
    }
    if (includeCode !== undefined) {
      params.push(includeCode === true);
    }
    return this.request<Block | null>('boing_getBlockByHash', params);
  }

  /** Get Merkle proof for an account. Params: 32-byte account ID (hex). */
  async getAccountProof(hexAccountId: string): Promise<AccountProof> {
    const hex = validateHex32(hexAccountId);
    return this.request<AccountProof>('boing_getAccountProof', [hex]);
  }

  /** Verify an account Merkle proof. Params: hex proof, hex state root. */
  async verifyAccountProof(hexProof: string, hexStateRoot: string): Promise<VerifyProofResult> {
    return this.request<VerifyProofResult>('boing_verifyAccountProof', [
      ensureHex(hexProof),
      ensureHex(hexStateRoot),
    ]);
  }

  /** Read one 32-byte VM storage slot for a contract (`SLOAD` semantics; missing → zero word). */
  async getContractStorage(hexContractId: string, hexKey32: string): Promise<ContractStorageWord> {
    return this.getContractStorageInner(hexContractId, hexKey32);
  }

  /** Deployed bytecode + BLAKE3 code hash (`boing_getContractCode`); `null` for accounts without code. */
  async getContractCode(hexContractId: string): Promise<ContractCode | null> {
    return this.request<ContractCode | null>('boing_getContractCode', [validateHex32(hexContractId)]);
  }

  private async getContractStorageInner(hexContractId: string, hexKey32: string): Promise<ContractStorageWord> {
    return this.request<ContractStorageWord>('boing_getContractStorage', [
      validateHex32(hexContractId),
      validateHex32(hexKey32),
    ]);
  }

  /**
   * Cursor-paginated native DEX pools (`boing_listDexPools`).
   * Factory: **`params.factory`** (32-byte hex) overrides **`BOING_CANONICAL_NATIVE_DEX_FACTORY`**.
   * Set **`light`** / **`enrich: false`** to skip receipt scan (**`createdAtHeight`** stays null).
   * Each pool row includes **`tokenADecimals`** / **`tokenBDecimals`** (**`BOING_DEX_TOKEN_DECIMALS_JSON`**, else **0** for reference fungible template code, else **`null`**).
   */
  async listDexPoolsPage(params?: {
    cursor?: string | null;
    limit?: number;
    factory?: string;
    /** Fast path: skip receipt scan (no **`createdAtHeight`**). */
    light?: boolean;
    /** When false, same as **`light: true`**. */
    enrich?: boolean;
    /** When true, response may include **`diagnostics`** (receipt scan counters). */
    includeDiagnostics?: boolean;
  }): Promise<DexPoolListPage> {
    return this.request<DexPoolListPage>('boing_listDexPools', [params ?? {}]);
  }

  /**
   * Cursor-paginated DEX-derived token universe (`boing_listDexTokens`).
   * Optional **`minReserveProduct`** / **`minLiquidityWei`** are decimal digit strings (same as node).
   * **`light`** skips receipt + deploy metadata scans (**`firstSeenHeight`** null, **`metadataSource`** abbrev-only).
   */
  async listDexTokensPage(params?: {
    cursor?: string | null;
    limit?: number;
    factory?: string;
    light?: boolean;
    enrich?: boolean;
    minReserveProduct?: string;
    minLiquidityWei?: string;
    includeDiagnostics?: boolean;
  }): Promise<DexTokenListPage> {
    return this.request<DexTokenListPage>('boing_listDexTokens', [params ?? {}]);
  }

  /** Single-token lookup in the DEX-derived universe (`boing_getDexToken`). */
  async getDexToken(
    idHex32: string,
    options?: { factory?: string; light?: boolean; enrich?: boolean; includeDiagnostics?: boolean },
  ): Promise<DexTokenListRow | null> {
    const id = validateHex32(idHex32);
    return this.request<DexTokenListRow | null>('boing_getDexToken', [{ id, ...options }]);
  }

  /**
   * Name, symbol, decimals and total supply for **any** token contract (`boing_getTokenMetadata`),
   * including tokens that are not in a DEX pool. Resolves to **`null`** when the id is not a contract.
   * Throws a method-not-found RPC error on nodes that predate this method; callers that must support
   * older nodes should fall back to {@link getDexToken}.
   */
  async getTokenMetadata(idHex32: string): Promise<TokenMetadata | null> {
    const id = validateHex32(idHex32);
    return this.request<TokenMetadata | null>('boing_getTokenMetadata', [{ id }]);
  }

  /** Cursor-paginated directory of every known token (`boing_listTokens`), ordered by id. */
  async listTokensPage(params?: { cursor?: string | null; limit?: number }): Promise<TokenListPage> {
    return this.request<TokenListPage>('boing_listTokens', [params ?? {}]);
  }

  /** Simulate a transaction without applying it. Params: hex-encoded signed transaction. */
  async simulateTransaction(hexSignedTx: string): Promise<SimulateResult> {
    const hex = ensureHex(hexSignedTx);
    return this.request<SimulateResult>('boing_simulateTransaction', [hex]);
  }

  /**
   * Dry-run a `contract_call` without a signed transaction (`boing_simulateContractCall`).
   * Params: `[contract_hex, calldata_hex, sender_hex?, at_block?]` — see `docs/RPC-API-SPEC.md`.
   */
  async simulateContractCall(
    contractHex: string,
    calldataHex: string,
    options?: {
      /** Omit for two-arg RPC; `null` or omit with `atBlock` → JSON `null` (zero sender). */
      senderHex?: string | null;
      /** `"latest"` or current tip height integer. */
      atBlock?: number | 'latest';
    },
  ): Promise<SimulateResult> {
    const contract = validateHex32(contractHex);
    const calldata = ensureHex(calldataHex);
    const params: unknown[] = [contract, calldata];
    if (options?.senderHex !== undefined || options?.atBlock !== undefined) {
      const sender =
        options.senderHex === undefined || options.senderHex === null
          ? null
          : validateHex32(options.senderHex);
      params.push(sender);
      if (options.atBlock !== undefined) {
        params.push(options.atBlock === 'latest' ? 'latest' : options.atBlock);
      }
    }
    return this.request<SimulateResult>('boing_simulateContractCall', params);
  }

  /**
   * Submit a signed transaction to the mempool.
   * The hex_signed_tx must be hex-encoded bincode-serialized SignedTransaction (from Rust/CLI or future signer).
   */
  async submitTransaction(hexSignedTx: string): Promise<SubmitTransactionResult> {
    const hex = ensureHex(hexSignedTx);
    return this.request<SubmitTransactionResult>('boing_submitTransaction', [hex]);
  }

  /** Register a dApp for incentive tracking. Params: 32-byte hex contract id, 32-byte hex owner id. */
  async registerDappMetrics(hexContract: string, hexOwner: string): Promise<RegisterDappResult> {
    return this.request<RegisterDappResult>('boing_registerDappMetrics', [
      validateHex32(hexContract),
      validateHex32(hexOwner),
    ]);
  }

  /** Submit a signed intent. Params: hex-encoded signed intent. */
  async submitIntent(hexSignedIntent: string): Promise<SubmitIntentResult> {
    return this.request<SubmitIntentResult>('boing_submitIntent', [ensureHex(hexSignedIntent)]);
  }

  /** List pending governance QA pool items. */
  async qaPoolList(): Promise<QaPoolListResult> {
    return this.request<QaPoolListResult>('boing_qaPoolList', []);
  }

  /**
   * Read-only: slash/appeal registry (consensus + local mirror).
   * Phase 23/25: optional `{ reason, slashId, appealStatus, includeExpired, includeResolved }`.
   */
  async listSlashRecords(
    filters: ListSlashRecordsParams = {},
  ): Promise<ListSlashRecordsResult> {
    const hasFilters = Object.keys(filters).length > 0;
    return this.request<ListSlashRecordsResult>(
      'boing_listSlashRecords',
      hasFilters ? [filters] : [],
    );
  }

  /**
   * Phase 22 read-only audit: dual-verify stored Ed25519 resolve ballots,
   * pin-set match, and registry commitment (`boing_reverifySlashAppealBallots`).
   */
  async reverifySlashAppealBallots(
    filters: ReverifySlashAppealBallotsParams = {},
  ): Promise<ReverifySlashAppealBallotsResult> {
    return this.request<ReverifySlashAppealBallotsResult>(
      'boing_reverifySlashAppealBallots',
      [filters],
    );
  }

  /**
   * Submit a slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
   * `evidenceHex` is optional hex (with or without `0x`); empty string = empty evidence.
   */
  async submitSlashAppeal(slashId: number, evidenceHex: string = ''): Promise<SubmitSlashAppealResult> {
    return this.request<SubmitSlashAppealResult>('boing_submitSlashAppeal', [slashId, evidenceHex]);
  }

  /**
   * Resolve a pending slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
   * Approved appeals restore burned stake from the fee burn sink.
   */
  async resolveSlashAppeal(appealId: number, approved: boolean): Promise<ResolveSlashAppealResult> {
    return this.request<ResolveSlashAppealResult>('boing_resolveSlashAppeal', [appealId, approved]);
  }

  /** Read effective QA pool governance config and `pending_count`. */
  async qaPoolConfig(): Promise<QaPoolConfigResult> {
    return this.request<QaPoolConfigResult>('boing_qaPoolConfig', []);
  }

  /**
   * Deploy QA outcome counts at this node's admission since it started, plus review pool fill
   * (`boing_qaStats`). Node-local, reset on restart.
   */
  async qaStats(): Promise<QaStatsResult> {
    return this.request<QaStatsResult>('boing_qaStats', []);
  }

  /** Read-only: effective QA rule registry JSON (same shape as `qa_registry.json`). No auth. */
  async getQaRegistry(): Promise<QaRegistryResult> {
    return this.request<QaRegistryResult>('boing_getQaRegistry', []);
  }

  /**
   * Vote on a pooled Unsure deploy.
   * With `public_membership`, pass a 4th argument: hex of a signed `QaPoolVote` transaction
   * (sender must equal `voterHex`). Admin-only nodes still accept 3 params (operator header may apply).
   */
  async qaPoolVote(
    txHashHex: string,
    voterHex: string,
    vote: 'allow' | 'reject' | 'abstain',
    signedVoteTxHex?: string
  ): Promise<QaPoolVoteResult> {
    const params = [validateHex32(txHashHex), validateHex32(voterHex), vote];
    if (signedVoteTxHex) {
      params.push(ensureHex(signedVoteTxHex));
    }
    return this.request<QaPoolVoteResult>('boing_qaPoolVote', params);
  }

  /**
   * Apply QA registry and pool governance config on the node (operator RPC).
   * Params are full JSON documents as strings (same format as `qa_registry.json` / `qa_pool_config.json`).
   * Requires `X-Boing-Operator` matching the node's `BOING_OPERATOR_RPC_TOKEN` (rejected with `-32057` when the token is unset).
   */
  async operatorApplyQaPolicy(registryJson: string, qaPoolConfigJson: string): Promise<OperatorApplyQaPolicyResult> {
    return this.request<OperatorApplyQaPolicyResult>('boing_operatorApplyQaPolicy', [registryJson, qaPoolConfigJson]);
  }

  /** Read native fee split and extra levies (`network_fee_config`). */
  async getNetworkFeePolicy(): Promise<NetworkFeePolicyResult> {
    return this.request<NetworkFeePolicyResult>('boing_getNetworkFeePolicy', []);
  }

  /** Replace native fee policy (operator RPC). */
  async operatorApplyFeePolicy(networkFeeConfigJson: string): Promise<OperatorApplyQaPolicyResult> {
    return this.request<OperatorApplyQaPolicyResult>('boing_operatorApplyFeePolicy', [networkFeeConfigJson]);
  }

  /**
   * Pre-flight QA check for a deployment (no submit). Matches node param order:
   * [hex_bytecode, purpose_category?, description_hash?, asset_name?, asset_symbol?].
   * When passing asset_name, include description_hash (or use a 32-byte placeholder) per RPC-API-SPEC.
   * Returns allow | reject | unsure; when reject, rule_id and message are set.
   */
  async qaCheck(
    hexBytecode: string,
    purposeCategory?: string,
    descriptionHash?: string,
    assetName?: string,
    assetSymbol?: string
  ): Promise<QaCheckResponse> {
    const hex = ensureHex(hexBytecode);
    const params: string[] = [hex];
    if (purposeCategory != null) {
      params.push(purposeCategory);
      if (descriptionHash != null) {
        params.push(ensureHex(descriptionHash));
        if (assetName != null) {
          params.push(assetName);
          if (assetSymbol != null) params.push(assetSymbol);
        }
      }
    }
    return this.request<QaCheckResponse>('boing_qaCheck', params);
  }

  /** Request testnet BOING (only when node is started with --faucet-enable). Params: 32-byte account ID (hex). Rate limited per account. */
  async faucetRequest(hexAccountId: string): Promise<FaucetResult> {
    const hex = validateHex32(hexAccountId);
    return this.request<FaucetResult>('boing_faucetRequest', [hex]);
  }

  /**
   * Testnet one-time validator grant: tops the account up to the open-validator bond plus fees
   * (102 BOING by default), once per account. Errors with `-32016` and `data.reason`
   * `faucet_grant_used`, `faucet_grant_not_needed`, `faucet_grant_daily_budget` or `faucet_grant_ip_limit`.
   */
  async faucetValidatorGrant(hexAccountId: string): Promise<FaucetValidatorGrantResult> {
    const hex = validateHex32(hexAccountId);
    return this.request<FaucetValidatorGrantResult>('boing_faucetValidatorGrant', [hex]);
  }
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
  payload: { kind: string; to?: string; amount?: string; contract?: string; calldata_len?: number; node_id?: string; steps?: Array<{ kind: string; to?: string; amount?: string; contract?: string; calldata_len?: number }> };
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
    attestors: { validator: string; attestor: string; registered: boolean }[];
  };
}

/** One multisig proposal in `boing_getMultisig`. */
export interface MultisigProposalInfo {
  id: number;
  /** `open`, `executed`, `expired`, or `voided` (the owners changed after it was proposed). */
  status: 'open' | 'executed' | 'expired' | 'voided';
  action:
    | { type: 'transfer'; to: string; amount: string; amount_boing: string }
    | { type: 'set_owners'; owners: string[]; threshold: number };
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