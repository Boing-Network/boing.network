/**
 * Boing JSON-RPC client — typed methods for all node RPCs.
 */
import { BoingRpcError, isRetriableBoingRpcError } from './errors.js';
import { parseRetryAfterMs } from './retryAfter.js';
import { bytesToHex, ensureHex, validateHex32 } from './hex.js';
function proposalId(value) {
    if (!Number.isSafeInteger(value) || value < 0)
        throw new RangeError('Invalid proposal ID');
    return value;
}
const DEFAULT_RPC_ID = 1;
const DEFAULT_TIMEOUT_MS = 30000;
const DEFAULT_RETRY_BASE_MS = 250;
/**
 * Cloudflare Workers (and some other runtimes) throw "Illegal invocation" if the native `fetch`
 * is stored and called as a plain function — it must be invoked as a bound call.
 */
function defaultFetchImpl(input, init) {
    return globalThis.fetch(input, init);
}
function sleepMs(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
}
function generateClientRequestId() {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
        return crypto.randomUUID();
    }
    return `boing-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}
/** Node/CLI only — browsers forbid setting `User-Agent` on fetch. */
function isNonBrowserRuntime() {
    return typeof globalThis === 'undefined' || typeof globalThis.document === 'undefined';
}
/**
 * Default UA for Node/CLI calls to public RPC (some CDN/WAF edges return HTTP 403 for empty/bot UA).
 * Overridable via {@link BoingClientConfig.extraHeaders}.
 */
export const BOING_SDK_DEFAULT_USER_AGENT = 'boing-sdk/json-rpc';
/**
 * HTTP JSON-RPC client for a Boing node.
 * All methods return typed results; on RPC error they throw BoingRpcError (with code, message, method, and optional data).
 */
export class BoingClient {
    constructor(config) {
        this.id = DEFAULT_RPC_ID;
        if (typeof config === 'string') {
            this.baseUrl = config.replace(/\/$/, '');
            this.fetchImpl = defaultFetchImpl;
            this.timeoutMs = DEFAULT_TIMEOUT_MS;
            this.extraHeaders = {};
            this.maxRetries = 0;
            this.retryBaseDelayMs = DEFAULT_RETRY_BASE_MS;
            this.generateRequestId = false;
        }
        else {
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
    getBaseUrl() {
        return this.baseUrl;
    }
    /**
     * Correlation id from the most recent JSON-RPC **`POST /`** response (**`x-request-id`**).
     * Useful for support UI when CORS exposes this header on the response.
     */
    getLastXRequestId() {
        return this.lastXRequestId;
    }
    recordRequestIdFromResponse(res) {
        const v = res.headers.get('x-request-id')?.trim();
        this.lastXRequestId = v && v.length > 0 ? v : undefined;
    }
    rpcExtraHeaders() {
        const h = { ...this.extraHeaders };
        if (this.generateRequestId) {
            h['X-Request-Id'] = generateClientRequestId();
        }
        if (isNonBrowserRuntime() &&
            h['User-Agent'] == null &&
            h['user-agent'] == null) {
            h['User-Agent'] = BOING_SDK_DEFAULT_USER_AGENT;
        }
        return h;
    }
    async requestOnce(method, params = []) {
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
            const headers = {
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
                }
                catch {
                    /* ignore body read errors */
                }
                let msg = detail.length > 0 ? `HTTP ${res.status}: ${detail}` : `HTTP ${res.status}`;
                if (res.status === 413) {
                    msg = `HTTP 413: JSON-RPC body exceeds this node limit (operators can raise BOING_RPC_MAX_BODY_MB). ${msg}`;
                }
                if (res.status === 429 && bodyText.length > 0) {
                    try {
                        const j = JSON.parse(bodyText);
                        if (j.error != null) {
                            throw new BoingRpcError(j.error.code, j.error.message, j.error.data, method, retryAfterMs);
                        }
                    }
                    catch (e) {
                        if (e instanceof BoingRpcError)
                            throw e;
                    }
                }
                throw new BoingRpcError(-32000, msg, undefined, method, retryAfterMs);
            }
            const json = (await res.json());
            if (json.error != null) {
                throw new BoingRpcError(json.error.code, json.error.message, json.error.data, method);
            }
            if (!('result' in json)) {
                throw new BoingRpcError(-32000, 'Invalid RPC response: no result or error', undefined, method);
            }
            return json.result;
        }
        catch (err) {
            if (err instanceof BoingRpcError)
                throw err;
            if (err instanceof Error && err.name === 'AbortError') {
                throw new BoingRpcError(-32000, `Request timed out after ${this.timeoutMs}ms`, undefined, method);
            }
            throw new BoingRpcError(-32000, err instanceof Error ? err.message : String(err), undefined, method);
        }
        finally {
            if (timeoutId != null)
                clearTimeout(timeoutId);
        }
    }
    async request(method, params = []) {
        let lastErr;
        const attempts = 1 + this.maxRetries;
        for (let attempt = 0; attempt < attempts; attempt++) {
            try {
                return await this.requestOnce(method, params);
            }
            catch (e) {
                lastErr = e;
                if (attempt >= attempts - 1 || !isRetriableBoingRpcError(e)) {
                    throw e;
                }
                const backoff = this.retryBaseDelayMs * Math.pow(2, attempt);
                const ra = e instanceof BoingRpcError ? e.retryAfterMs : undefined;
                const delay = ra != null && ra > 0 ? Math.max(backoff, ra) : backoff;
                if (delay > 0)
                    await sleepMs(delay);
            }
        }
        throw lastErr;
    }
    async requestBatchOnce(calls) {
        const BATCH = 'jsonrpc.batch';
        const batchBody = calls.map((c) => ({
            jsonrpc: '2.0',
            id: this.id++,
            method: c.method,
            params: c.params ?? [],
        }));
        const controller = this.timeoutMs > 0 ? new AbortController() : null;
        const timeoutId = controller
            ? setTimeout(() => controller.abort(), this.timeoutMs)
            : null;
        try {
            const headers = {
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
                }
                catch {
                    /* ignore body read errors */
                }
                const msg = detail.length > 0 ? `HTTP ${res.status}: ${detail}` : `HTTP ${res.status}`;
                if (res.status === 429 && bodyText.length > 0) {
                    try {
                        const j = JSON.parse(bodyText);
                        if (j.error != null) {
                            throw new BoingRpcError(j.error.code, j.error.message, j.error.data, BATCH, retryAfterMs);
                        }
                    }
                    catch (e) {
                        if (e instanceof BoingRpcError)
                            throw e;
                    }
                }
                throw new BoingRpcError(-32000, msg, undefined, BATCH, retryAfterMs);
            }
            const json = await res.json();
            if (!Array.isArray(json)) {
                throw new BoingRpcError(-32000, 'Invalid RPC response: expected JSON array for batch', undefined, BATCH);
            }
            // JSON-RPC servers can return batch responses in any order.
            const responses = new Map(json.map(item => [item?.id, item]));
            if (json.length !== batchBody.length || responses.size !== batchBody.length ||
                batchBody.some(call => !responses.has(call.id))) {
                throw new BoingRpcError(-32000, 'Incomplete or duplicate batch response ids', undefined, BATCH);
            }
            return batchBody.map(call => responses.get(call.id));
        }
        catch (err) {
            if (err instanceof BoingRpcError)
                throw err;
            if (err instanceof Error && err.name === 'AbortError') {
                throw new BoingRpcError(-32000, `Request timed out after ${this.timeoutMs}ms`, undefined, BATCH);
            }
            throw new BoingRpcError(-32000, err instanceof Error ? err.message : String(err), undefined, BATCH);
        }
        finally {
            if (timeoutId != null)
                clearTimeout(timeoutId);
        }
    }
    /**
     * POST a JSON-RPC **batch** (JSON array of requests). Assigns monotonic numeric `id`s; returns the response array in order.
     */
    async requestBatch(calls) {
        let lastErr;
        const attempts = 1 + this.maxRetries;
        for (let attempt = 0; attempt < attempts; attempt++) {
            try {
                return await this.requestBatchOnce(calls);
            }
            catch (e) {
                lastErr = e;
                if (attempt >= attempts - 1 || !isRetriableBoingRpcError(e)) {
                    throw e;
                }
                const backoff = this.retryBaseDelayMs * Math.pow(2, attempt);
                const ra = e instanceof BoingRpcError ? e.retryAfterMs : undefined;
                const delay = ra != null && ra > 0 ? Math.max(backoff, ra) : backoff;
                if (delay > 0)
                    await sleepMs(delay);
            }
        }
        throw lastErr;
    }
    /**
     * `GET {baseUrl}/live` — process is up (no chain read; for orchestrator liveness).
     * Uses the same `extraHeaders` as JSON-RPC (e.g. auth in front of the node).
     */
    async checkHttpLive() {
        try {
            const res = await this.fetchImpl(`${this.baseUrl}/live`, {
                method: 'GET',
                headers: this.rpcExtraHeaders(),
            });
            return res.ok;
        }
        catch {
            return false;
        }
    }
    /**
     * `GET {baseUrl}/ready` — node can serve RPC (read lock on state). Returns false on **503** when
     * the node enforces **`BOING_RPC_READY_MIN_PEERS`** and peer count is too low.
     */
    async checkHttpReady() {
        try {
            const res = await this.fetchImpl(`${this.baseUrl}/ready`, {
                method: 'GET',
                headers: this.rpcExtraHeaders(),
            });
            return res.ok;
        }
        catch {
            return false;
        }
    }
    /**
     * One round-trip sanity check for dashboards and CI: `health`, supported method count,
     * optional catalog size, whether OpenAPI JSON is exposed, plain HTTP `/live` + `/ready`,
     * and a small JSON-RPC **batch** probe (`jsonrpcBatchOk`).
     */
    async preflightRpc() {
        const [health, supported, httpLiveOk, httpReadyOk, httpOpenApiJsonOk, wellKnownBoingRpcOk, httpLiveJsonOk,] = await Promise.all([
            this.health(),
            this.rpcSupportedMethods(),
            this.checkHttpLive(),
            this.checkHttpReady(),
            this.checkHttpOpenApiJson(),
            this.checkWellKnownBoingRpc(),
            this.checkHttpLiveJson(),
        ]);
        let catalogMethodCount = null;
        try {
            const cat = await this.getRpcMethodCatalog();
            catalogMethodCount = cat.methods?.length ?? 0;
        }
        catch {
            catalogMethodCount = null;
        }
        let openApiPresent = false;
        try {
            const oa = await this.getRpcOpenApi();
            openApiPresent = typeof oa === 'object' && oa !== null && 'openapi' in oa;
        }
        catch {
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
        }
        catch {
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
    async checkHttpOpenApiJson() {
        try {
            const res = await this.fetchImpl(`${this.baseUrl}/openapi.json`, {
                method: 'GET',
                headers: this.rpcExtraHeaders(),
            });
            if (!res.ok)
                return false;
            const ct = res.headers.get('content-type') ?? '';
            if (!ct.includes('application/json'))
                return false;
            const j = await res.json();
            return typeof j === 'object' && j !== null && 'openapi' in j;
        }
        catch {
            return false;
        }
    }
    /** `GET {baseUrl}/.well-known/boing-rpc` — path hints for HTTP discovery. */
    async checkWellKnownBoingRpc() {
        try {
            const res = await this.fetchImpl(`${this.baseUrl}/.well-known/boing-rpc`, {
                method: 'GET',
                headers: this.rpcExtraHeaders(),
            });
            if (!res.ok)
                return false;
            const j = await res.json();
            return typeof j === 'object' && j !== null && 'schema_version' in j;
        }
        catch {
            return false;
        }
    }
    /** `GET {baseUrl}/live.json` — JSON liveness probe. */
    async checkHttpLiveJson() {
        try {
            const res = await this.fetchImpl(`${this.baseUrl}/live.json`, {
                method: 'GET',
                headers: this.rpcExtraHeaders(),
            });
            if (!res.ok)
                return false;
            const j = await res.json();
            return typeof j === 'object' && j !== null && j.ok === true;
        }
        catch {
            return false;
        }
    }
    /**
     * **`GET {baseUrl}/openapi.json`** — same OpenAPI document as **`boing_getRpcOpenApi`**, without a JSON-RPC round-trip.
     * Prefer this in browser devtools panels; throws **`BoingRpcError`** when the response is not OK or not JSON.
     */
    async fetchOpenApiViaHttp() {
        const res = await this.fetchImpl(`${this.baseUrl}/openapi.json`, {
            method: 'GET',
            headers: this.rpcExtraHeaders(),
        });
        if (!res.ok) {
            throw new BoingRpcError(-32000, `HTTP ${res.status}: could not load OpenAPI from /openapi.json`, undefined, 'GET /openapi.json');
        }
        const ct = res.headers.get('content-type') ?? '';
        if (!ct.includes('application/json')) {
            throw new BoingRpcError(-32000, 'GET /openapi.json: expected application/json Content-Type', undefined, 'GET /openapi.json');
        }
        const j = await res.json();
        if (typeof j !== 'object' || j === null || !('openapi' in j)) {
            throw new BoingRpcError(-32000, 'GET /openapi.json: response is not a valid OpenAPI root object', undefined, 'GET /openapi.json');
        }
        return j;
    }
    /** Current chain height (tip block number). */
    async chainHeight() {
        return this.request('boing_chainHeight', []);
    }
    /** Build identity string for this node (e.g. `boing-node/0.1.0`). Params: `[]`. */
    async clientVersion() {
        return this.request('boing_clientVersion', []);
    }
    async governanceListProposals() {
        return this.request('boing_governanceListProposals');
    }
    async governanceGetProposal(id) {
        return this.request('boing_governanceGetProposal', [proposalId(id)]);
    }
    /** Operator writes are sent once, even when read retries are enabled. */
    async governancePropose(key, valueJson) {
        return this.requestOnce('boing_governancePropose', [key, valueJson]);
    }
    async governanceVote(id, voter, approve, weight) {
        const params = [proposalId(id), validateHex32(voter), approve];
        if (weight !== undefined) {
            if (weight < 0n || weight >= (1n << 128n))
                throw new RangeError('weight must fit u128');
            params.push(weight.toString());
        }
        return this.requestOnce('boing_governanceVote', params);
    }
    async governanceAdvanceCooling(id) {
        return this.requestOnce('boing_governanceAdvanceCooling', [proposalId(id)]);
    }
    async governanceAdvanceExecution(id) {
        return this.requestOnce('boing_governanceAdvanceExecution', [proposalId(id)]);
    }
    async governanceExecute(id) {
        return this.requestOnce('boing_governanceExecute', [proposalId(id)]);
    }
    async getBlobAccess(blobId) {
        const id = typeof blobId === 'string' ? blobId : validateHex32(bytesToHex(blobId));
        return this.request('boing_getBlobAccess', [id]);
    }
    async listBlsDualKeys() {
        return this.request('boing_listBlsDualKeys');
    }
    /** Operator only. The caller supplies an existing proof of possession. */
    async registerBlsDualKey(accountId, publicKey, proof, chainId) {
        const params = [validateHex32(accountId), publicKey, proof];
        if (chainId !== undefined) {
            if (chainId < 0n || chainId >= (1n << 64n))
                throw new RangeError('chainId must fit u64');
            params.push(chainId.toString());
        }
        return this.requestOnce('boing_registerBlsDualKey', params);
    }
    async verifyBlsAggregate(input) {
        return this.request('boing_verifyBlsAggregate', [input]);
    }
    async verifyBlsAggregateResolve(input) {
        return this.request('boing_verifyBlsAggregateResolve', [input]);
    }
    /**
     * Alphabetically sorted `boing_*` method names implemented by this binary (discovery). Params: `[]`.
     */
    async rpcSupportedMethods() {
        return this.request('boing_rpcSupportedMethods', []);
    }
    /** Embedded JSON Schema-style catalog for codegen (params `[]`). See `boing_getNetworkInfo.developer`. */
    async getRpcMethodCatalog() {
        return this.request('boing_getRpcMethodCatalog', []);
    }
    /** Minimal OpenAPI 3.1 document for `POST /` JSON-RPC and `GET /ws` (params `[]`). */
    async getRpcOpenApi() {
        return this.request('boing_getRpcOpenApi', []);
    }
    /**
     * Liveness and build identity (params `[]`). Prefer this over `boing_chainHeight` for load balancers:
     * includes `client_version`, optional `chain_id` / `chain_name` from node env, and `head_height`.
     */
    async health() {
        return this.request('boing_health', []);
    }
    /**
     * Committed chain tip: `head_height`, `finalized_height` (same as head today), and tip `latest_block_hash`.
     * See RPC-API-SPEC.md — finality semantics.
     */
    async getSyncState() {
        return this.request('boing_getSyncState', []);
    }
    /**
     * Validator set with status, proposal uptime, missed count and bond (`boing_getValidators`, params `[]`).
     * `mode` is `static`, `stake` or `open`; open-mode details are under `open`.
     */
    async getValidators() {
        return this.request('boing_getValidators', []);
    }
    /** Active record for `name` (`alice` or `alice.boing`), or null (`boing_resolveName`). */
    async resolveName(name) {
        return this.request('boing_resolveName', [name]);
    }
    /** Verified primary name of an address, or null (`boing_reverseName`). */
    async reverseName(addressHex) {
        return this.request('boing_reverseName', [addressHex]);
    }
    /** Validity, availability, rent, record (any status) and registry params (`boing_getNameInfo`). */
    async getNameInfo(name) {
        return this.request('boing_getNameInfo', [name]);
    }
    /**
     * Native vesting schedule by id (`boing_getVestingSchedule`). `schedule` is null when the id was
     * never created. Amounts are base-unit decimal strings, evaluated at the head block's timestamp.
     */
    async getVestingSchedule(scheduleId) {
        return this.request('boing_getVestingSchedule', [Number(scheduleId)]);
    }
    /**
     * Native multisig by account (`boing_getMultisig`): owners, threshold, balance and proposals
     * (newest first; open only unless `proposals: 'all'`). `multisig` is null when the account is
     * not a multisig.
     */
    async getMultisig(multisigHex, opts) {
        const params = [multisigHex];
        if (opts?.proposals)
            params.push({ proposals: opts.proposals });
        return this.request('boing_getMultisig', params);
    }
    /**
     * Boing ↔ Base bridge status (`boing_getBridgeStatus`): activation height, escrow balance, claim
     * limits with what today's UTC window has used, and the attestor key of each counting validator.
     */
    async getBridgeStatus() {
        return this.request('boing_getBridgeStatus', []);
    }
    /**
     * Staking reward pool (`boing_getStakingRewardPool`): balance, rules, the month in progress with
     * each validator's uptime and estimated payout, and the latest monthly settlement.
     */
    async getStakingRewardPool() {
        return this.request('boing_getStakingRewardPool', []);
    }
    /**
     * One monthly reward pool settlement by 0-based index (`boing_getStakingRewardPoolSettlement`).
     * `settlement` is null for an index not reached yet.
     */
    async getStakingRewardPoolSettlement(index) {
        return this.request('boing_getStakingRewardPoolSettlement', [Number(index)]);
    }
    /** MVP caps / activation for L1 media blobs (`boing_getMediaBlobParams`). */
    async getMediaBlobParams() {
        return this.request('boing_getMediaBlobParams', []);
    }
    /** Sidecar metadata for a content-addressed blob, or null (`boing_getBlobMeta`). */
    async getBlobMeta(blobId) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        return this.request('boing_getBlobMeta', [id]);
    }
    /** Bytes + meta for a media blob, or null (`boing_getBlob`). */
    async getBlob(blobId) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        return this.request('boing_getBlob', [id]);
    }
    /** Light-client DAS sample for one chunk (`boing_getBlobDasSample`), or null. */
    async getBlobDasSample(blobId, chunkIndex) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        return this.request('boing_getBlobDasSample', [id, chunkIndex]);
    }
    /**
     * DAS light-client sample batch (`boing_getBlobDasLightClientBatch`), or null.
     * Includes StubBlake3V0 succinct proof envelope (not a SNARK). Optional `vrfOutput` binds indices.
     */
    async getBlobDasLightClientBatch(blobId, sampleCount = 8, vrfOutput) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        const params = [id, sampleCount];
        if (vrfOutput !== undefined) {
            params.push(typeof vrfOutput === 'string'
                ? vrfOutput
                : `0x${Array.from(vrfOutput, (b) => b.toString(16).padStart(2, '0')).join('')}`);
        }
        return this.request('boing_getBlobDasLightClientBatch', params);
    }
    /** Upsert a node-local sample offer (`boing_putBlobSampleOffer`) — not consensus. */
    async putBlobSampleOffer(offer) {
        const blobId = typeof offer.blobId === 'string'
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
    async listBlobSampleOffers(blobId, chunkIndex) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        const params = [id];
        if (chunkIndex !== undefined)
            params.push(chunkIndex);
        return this.request('boing_listBlobSampleOffers', params);
    }
    /** Match preferring consensus-replay book, then local (`boing_matchBlobSampleOffer`). */
    async matchBlobSampleOffer(input) {
        const blobId = typeof input.blobId === 'string'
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
    async quoteBlobSampleSettle(input) {
        const blobId = typeof input.blobId === 'string'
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
    async verifyBlobDasSuccinctProof(input) {
        const blobId = typeof input.blobId === 'string'
            ? input.blobId
            : `0x${Array.from(input.blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        const hex32 = (v) => typeof v === 'string'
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
    async getLeaderVrfOutput(round) {
        return this.request('boing_getLeaderVrfOutput', round === undefined ? [] : [round]);
    }
    /** SMT-resident sample offers (`boing_listSmtBlobSampleOffers`). */
    async listSmtBlobSampleOffers(blobId, chunkIndex) {
        const id = typeof blobId === 'string'
            ? blobId
            : `0x${Array.from(blobId, (b) => b.toString(16).padStart(2, '0')).join('')}`;
        const params = [id];
        if (chunkIndex !== undefined)
            params.push(chunkIndex);
        return this.request('boing_listSmtBlobSampleOffers', params);
    }
    /**
     * Sample-serve challenges (`boing_listBlobSampleServeChallenges`).
     * Phase 24: pass string/bytes blobId, or `{ blobId?, status?, includeTerminal? }`.
     */
    async listBlobSampleServeChallenges(blobIdOrFilters = {}) {
        if (typeof blobIdOrFilters === 'string') {
            return this.request('boing_listBlobSampleServeChallenges', [blobIdOrFilters]);
        }
        if (blobIdOrFilters instanceof Uint8Array) {
            const id = `0x${Array.from(blobIdOrFilters, (b) => b.toString(16).padStart(2, '0')).join('')}`;
            return this.request('boing_listBlobSampleServeChallenges', [id]);
        }
        const hasFilters = Object.keys(blobIdOrFilters).length > 0;
        return this.request('boing_listBlobSampleServeChallenges', hasFilters ? [blobIdOrFilters] : []);
    }
    /**
     * Phase 24 get-by-key (`boing_getBlobSampleServeChallenge`).
     * Returns null when missing.
     */
    async getBlobSampleServeChallenge(params) {
        return this.request('boing_getBlobSampleServeChallenge', [params]);
    }
    /** Succinct DAS proof roadmap (`boing_getBlobDasSuccinctProofPlan`). */
    async getBlobDasSuccinctProofPlan() {
        return this.request('boing_getBlobDasSuccinctProofPlan', []);
    }
    /** Availability + yearly rent for 1-25 names (`boing_checkNames`). */
    async checkNames(names) {
        return this.request('boing_checkNames', [names]);
    }
    /** Names owned by an address (active or in grace) (`boing_namesOwnedBy`). */
    async namesOwnedBy(addressHex) {
        return this.request('boing_namesOwnedBy', [addressHex]);
    }
    /**
     * Committed transactions touching an account (sender, transfer / batch-step recipient, called contract,
     * or a log topic equal to the account), newest first (`boing_getAccountTransactions`).
     * Page with `next_cursor` (opaque `"<height>:<index>"`); `limit` 1..100 (default 25).
     */
    async getAccountTransactions(accountHex, opts = {}) {
        return this.request('boing_getAccountTransactions', [
            validateHex32(accountHex),
            { cursor: opts.cursor ?? null, limit: opts.limit ?? 25 },
        ]);
    }
    /**
     * Network + tip snapshot for dApps (params `[]`). Includes `chain_native` (sums over committed accounts) and
     * `rpc.not_available` for capabilities this surface does not expose (e.g. staking APY).
     * See RPC-API-SPEC.md — `chain_id` / `chain_name` require node env `BOING_CHAIN_ID` / `BOING_CHAIN_NAME`.
     */
    async getNetworkInfo() {
        return this.request('boing_getNetworkInfo', []);
    }
    /** Get spendable balance for an account. Params: 32-byte account ID (hex). */
    async getBalance(hexAccountId) {
        const hex = validateHex32(hexAccountId);
        return this.request('boing_getBalance', [hex]);
    }
    /** Get full account state (balance, nonce, stake). Params: 32-byte account ID (hex). */
    async getAccount(hexAccountId) {
        const hex = validateHex32(hexAccountId);
        return this.request('boing_getAccount', [hex]);
    }
    /**
     * Get block by height. Returns null if not found.
     * @param includeReceipts when true, include per-tx receipts
     * @param includeCode when false, large byte fields (bytecode/calldata/blob data) are
     *   `{ omitted, size, hash }` stubs — preferred for explorer tip windows
     */
    async getBlockByHeight(height, includeReceipts, includeCode) {
        const params = [height];
        if (includeReceipts !== undefined || includeCode !== undefined) {
            params.push(includeReceipts === true);
        }
        if (includeCode !== undefined) {
            params.push(includeCode === true);
        }
        return this.request('boing_getBlockByHeight', params);
    }
    /** Receipt for an included tx (`Transaction.id` hex), or `null` if unknown. */
    async getTransactionReceipt(hexTxId) {
        return this.request('boing_getTransactionReceipt', [validateHex32(hexTxId)]);
    }
    /**
     * Bounded log query over committed blocks (see RPC-API-SPEC — max block span and result cap on the node).
     * Optional `address` is normalized to 32-byte hex when provided.
     */
    async getLogs(filter) {
        const payload = {
            fromBlock: filter.fromBlock,
            toBlock: filter.toBlock,
        };
        if (filter.address != null && filter.address !== '') {
            payload.address = validateHex32(filter.address);
        }
        if (filter.topics != null) {
            payload.topics = filter.topics;
        }
        return this.request('boing_getLogs', [payload]);
    }
    /** Get block by hash. Params: 32-byte block hash (hex). See {@link getBlockByHeight} for flags. */
    async getBlockByHash(hexBlockHash, includeReceipts, includeCode) {
        const hex = validateHex32(hexBlockHash);
        const params = [hex];
        if (includeReceipts !== undefined || includeCode !== undefined) {
            params.push(includeReceipts === true);
        }
        if (includeCode !== undefined) {
            params.push(includeCode === true);
        }
        return this.request('boing_getBlockByHash', params);
    }
    /** Get Merkle proof for an account. Params: 32-byte account ID (hex). */
    async getAccountProof(hexAccountId) {
        const hex = validateHex32(hexAccountId);
        return this.request('boing_getAccountProof', [hex]);
    }
    /** Verify an account Merkle proof. Params: hex proof, hex state root. */
    async verifyAccountProof(hexProof, hexStateRoot) {
        return this.request('boing_verifyAccountProof', [
            ensureHex(hexProof),
            ensureHex(hexStateRoot),
        ]);
    }
    /** Read one 32-byte VM storage slot for a contract (`SLOAD` semantics; missing → zero word). */
    async getContractStorage(hexContractId, hexKey32) {
        return this.getContractStorageInner(hexContractId, hexKey32);
    }
    /** Deployed bytecode + BLAKE3 code hash (`boing_getContractCode`); `null` for accounts without code. */
    async getContractCode(hexContractId) {
        return this.request('boing_getContractCode', [validateHex32(hexContractId)]);
    }
    async getContractStorageInner(hexContractId, hexKey32) {
        return this.request('boing_getContractStorage', [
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
    async listDexPoolsPage(params) {
        return this.request('boing_listDexPools', [params ?? {}]);
    }
    /**
     * Cursor-paginated DEX-derived token universe (`boing_listDexTokens`).
     * Optional **`minReserveProduct`** / **`minLiquidityWei`** are decimal digit strings (same as node).
     * **`light`** skips receipt + deploy metadata scans (**`firstSeenHeight`** null, **`metadataSource`** abbrev-only).
     */
    async listDexTokensPage(params) {
        return this.request('boing_listDexTokens', [params ?? {}]);
    }
    /** Single-token lookup in the DEX-derived universe (`boing_getDexToken`). */
    async getDexToken(idHex32, options) {
        const id = validateHex32(idHex32);
        return this.request('boing_getDexToken', [{ id, ...options }]);
    }
    /**
     * Name, symbol, decimals and total supply for **any** token contract (`boing_getTokenMetadata`),
     * including tokens that are not in a DEX pool. Resolves to **`null`** when the id is not a contract.
     * Throws a method-not-found RPC error on nodes that predate this method; callers that must support
     * older nodes should fall back to {@link getDexToken}.
     */
    async getTokenMetadata(idHex32) {
        const id = validateHex32(idHex32);
        return this.request('boing_getTokenMetadata', [{ id }]);
    }
    /** Cursor-paginated directory of every known token (`boing_listTokens`), ordered by id. */
    async listTokensPage(params) {
        return this.request('boing_listTokens', [params ?? {}]);
    }
    /** Simulate a transaction without applying it. Params: hex-encoded signed transaction. */
    async simulateTransaction(hexSignedTx) {
        const hex = ensureHex(hexSignedTx);
        return this.request('boing_simulateTransaction', [hex]);
    }
    /**
     * Dry-run a `contract_call` without a signed transaction (`boing_simulateContractCall`).
     * Params: `[contract_hex, calldata_hex, sender_hex?, at_block?]` — see `docs/RPC-API-SPEC.md`.
     */
    async simulateContractCall(contractHex, calldataHex, options) {
        const contract = validateHex32(contractHex);
        const calldata = ensureHex(calldataHex);
        const params = [contract, calldata];
        if (options?.senderHex !== undefined || options?.atBlock !== undefined) {
            const sender = options.senderHex === undefined || options.senderHex === null
                ? null
                : validateHex32(options.senderHex);
            params.push(sender);
            if (options.atBlock !== undefined) {
                params.push(options.atBlock === 'latest' ? 'latest' : options.atBlock);
            }
        }
        return this.request('boing_simulateContractCall', params);
    }
    /**
     * Submit a signed transaction to the mempool.
     * The hex_signed_tx must be hex-encoded bincode-serialized SignedTransaction (from Rust/CLI or future signer).
     */
    async submitTransaction(hexSignedTx) {
        const hex = ensureHex(hexSignedTx);
        return this.request('boing_submitTransaction', [hex]);
    }
    /** Register a dApp for incentive tracking. Params: 32-byte hex contract id, 32-byte hex owner id. */
    async registerDappMetrics(hexContract, hexOwner) {
        return this.request('boing_registerDappMetrics', [
            validateHex32(hexContract),
            validateHex32(hexOwner),
        ]);
    }
    /** Submit a signed intent. Params: hex-encoded signed intent. */
    async submitIntent(hexSignedIntent) {
        return this.request('boing_submitIntent', [ensureHex(hexSignedIntent)]);
    }
    /** List pending governance QA pool items. */
    async qaPoolList() {
        return this.request('boing_qaPoolList', []);
    }
    /**
     * Read-only: slash/appeal registry (consensus + local mirror).
     * Phase 23/25: optional `{ reason, slashId, appealStatus, includeExpired, includeResolved }`.
     */
    async listSlashRecords(filters = {}) {
        const hasFilters = Object.keys(filters).length > 0;
        return this.request('boing_listSlashRecords', hasFilters ? [filters] : []);
    }
    /**
     * Phase 22 read-only audit: dual-verify stored Ed25519 resolve ballots,
     * pin-set match, and registry commitment (`boing_reverifySlashAppealBallots`).
     */
    async reverifySlashAppealBallots(filters = {}) {
        return this.request('boing_reverifySlashAppealBallots', [filters]);
    }
    /**
     * Submit a slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
     * `evidenceHex` is optional hex (with or without `0x`); empty string = empty evidence.
     */
    async submitSlashAppeal(slashId, evidenceHex = '') {
        return this.request('boing_submitSlashAppeal', [slashId, evidenceHex]);
    }
    /**
     * Resolve a pending slash appeal. Requires the operator header (`X-Boing-Operator`); the node rejects with `-32057` when `BOING_OPERATOR_RPC_TOKEN` is unset or does not match.
     * Approved appeals restore burned stake from the fee burn sink.
     */
    async resolveSlashAppeal(appealId, approved) {
        return this.request('boing_resolveSlashAppeal', [appealId, approved]);
    }
    /** Read effective QA pool governance config and `pending_count`. */
    async qaPoolConfig() {
        return this.request('boing_qaPoolConfig', []);
    }
    /**
     * Deploy QA outcome counts at this node's admission since it started, plus review pool fill
     * (`boing_qaStats`). Node-local, reset on restart.
     */
    async qaStats() {
        return this.request('boing_qaStats', []);
    }
    /** Read-only: effective QA rule registry JSON (same shape as `qa_registry.json`). No auth. */
    async getQaRegistry() {
        return this.request('boing_getQaRegistry', []);
    }
    /**
     * Vote on a pooled Unsure deploy.
     * With `public_membership`, pass a 4th argument: hex of a signed `QaPoolVote` transaction
     * (sender must equal `voterHex`). Admin-only nodes still accept 3 params (operator header may apply).
     */
    async qaPoolVote(txHashHex, voterHex, vote, signedVoteTxHex) {
        const params = [validateHex32(txHashHex), validateHex32(voterHex), vote];
        if (signedVoteTxHex) {
            params.push(ensureHex(signedVoteTxHex));
        }
        return this.request('boing_qaPoolVote', params);
    }
    /**
     * Apply QA registry and pool governance config on the node (operator RPC).
     * Params are full JSON documents as strings (same format as `qa_registry.json` / `qa_pool_config.json`).
     * Requires `X-Boing-Operator` matching the node's `BOING_OPERATOR_RPC_TOKEN` (rejected with `-32057` when the token is unset).
     */
    async operatorApplyQaPolicy(registryJson, qaPoolConfigJson) {
        return this.request('boing_operatorApplyQaPolicy', [registryJson, qaPoolConfigJson]);
    }
    /** Read native fee split and extra levies (`network_fee_config`). */
    async getNetworkFeePolicy() {
        return this.request('boing_getNetworkFeePolicy', []);
    }
    /** Replace native fee policy (operator RPC). */
    async operatorApplyFeePolicy(networkFeeConfigJson) {
        return this.request('boing_operatorApplyFeePolicy', [networkFeeConfigJson]);
    }
    /**
     * Pre-flight QA check for a deployment (no submit). Matches node param order:
     * [hex_bytecode, purpose_category?, description_hash?, asset_name?, asset_symbol?].
     * When passing asset_name, include description_hash (or use a 32-byte placeholder) per RPC-API-SPEC.
     * Returns allow | reject | unsure; when reject, rule_id and message are set.
     */
    async qaCheck(hexBytecode, purposeCategory, descriptionHash, assetName, assetSymbol) {
        const hex = ensureHex(hexBytecode);
        const params = [hex];
        if (purposeCategory != null) {
            params.push(purposeCategory);
            if (descriptionHash != null) {
                params.push(ensureHex(descriptionHash));
                if (assetName != null) {
                    params.push(assetName);
                    if (assetSymbol != null)
                        params.push(assetSymbol);
                }
            }
        }
        return this.request('boing_qaCheck', params);
    }
    /** Request testnet BOING (only when node is started with --faucet-enable). Params: 32-byte account ID (hex). Rate limited per account. */
    async faucetRequest(hexAccountId) {
        const hex = validateHex32(hexAccountId);
        return this.request('boing_faucetRequest', [hex]);
    }
    /**
     * Testnet one-time validator grant: tops the account up to the open-validator bond plus fees
     * (102 BOING by default), once per account. Errors with `-32016` and `data.reason`
     * `faucet_grant_used`, `faucet_grant_not_needed`, `faucet_grant_daily_budget` or `faucet_grant_ip_limit`.
     */
    async faucetValidatorGrant(hexAccountId) {
        const hex = validateHex32(hexAccountId);
        return this.request('boing_faucetValidatorGrant', [hex]);
    }
}
