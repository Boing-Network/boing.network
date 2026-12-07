/**
 * Serialized per-key submit queue for server wallets (game payouts, reward drips, item mints).
 *
 * One hot key sending many transactions at once runs into three problems: two requests read the same
 * account nonce and one fails, the mempool caps pending txs per sender, and a failed submit can leave a
 * nonce gap. `BoingPayoutQueue` owns the nonce for one key in this process: it hands out nonces in
 * order, keeps at most `maxPending` txs waiting for inclusion, resyncs on `stale nonce`, and backs off
 * on the pending-limit errors. A failed job does not consume a nonce, so later jobs are unaffected.
 *
 * Use one queue per key per process. If several processes share a key, they will fight over nonces;
 * give each process its own key instead.
 */
import { mergeAccessListWithSimulation } from './accessList.js';
import { BoingRpcError } from './errors.js';
import { submitSignedTransactionWithHash } from './submitIdempotent.js';
import { SimulationFailedError } from './submitFlow.js';
import { buildBatchTransaction, buildContractCallTransaction, buildTransferTransaction, buildVestingCreateTransaction, vestingEscrowAccountHex, senderHexFromSecretKey, signTransactionInputForClient, } from './transactionBuilder.js';
import { validateHex32 } from './hex.js';
import { transactionIdFromSignedTransactionHex } from './bincode.js';
import { waitForReceipt } from './callEffect.js';
const defaultSleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** `stale nonce: account nonce is N, tx nonce is M` from the mempool. */
export function isStaleNonceError(e) {
    return e instanceof BoingRpcError && /stale nonce/i.test(e.message);
}
/** Per-sender pending caps (`Pending limit exceeded` or `Free-tx pending limit exceeded`). */
export function isPendingLimitError(e) {
    return e instanceof BoingRpcError && /pending limit exceeded/i.test(e.message);
}
export class BoingPayoutQueue {
    constructor(opts) {
        this.senderHex = null;
        /** Next nonce this queue will use; null until first fetched or after `resync()`. */
        this.nextNonce = null;
        /** Last nonce seen on chain (txs below it are included). */
        this.chainNonce = 0n;
        this.tail = Promise.resolve();
        this.queued = 0;
        if (opts.secretKey32.length !== 32)
            throw new Error('secretKey32 must be 32 bytes');
        this.client = opts.client;
        this.secret = opts.secretKey32;
        this.maxPending = Math.max(1, opts.maxPending ?? 4);
        this.simulate = opts.simulate ?? true;
        this.maxSimRetries = Math.max(1, opts.maxSimulationRetries ?? 6);
        this.pollMs = opts.pollIntervalMs ?? 1000;
        this.maxWaitMs = opts.maxWaitMs ?? 120000;
        this.onSubmitted = opts.onSubmitted;
        this.onSigned = opts.onSigned;
        this.sleep = opts.sleep ?? defaultSleep;
        this.now = opts.now ?? Date.now;
    }
    /** Jobs waiting or running in this queue. */
    get size() {
        return this.queued;
    }
    /** The key's account id (0x + 64 hex). */
    async sender() {
        if (!this.senderHex)
            this.senderHex = await senderHexFromSecretKey(this.secret);
        return this.senderHex;
    }
    /** Queue a native BOING transfer. Resolves once the tx is accepted by the mempool. */
    transfer(toHex, amount, opts = {}) {
        return this.enqueue({ kind: 'transfer', toHex, amount, ...opts });
    }
    /** Queue a contract call (token mint, item grant, ...). Resolves once accepted by the mempool. */
    contractCall(contractHex, calldata, opts = {}) {
        return this.enqueue({ kind: 'contractCall', contractHex, calldata, ...opts });
    }
    /** Queue a native batch (up to 16 steps, all or nothing). Resolves once accepted by the mempool. */
    batch(calls, opts = {}) {
        return this.enqueue({ kind: 'batch', calls, ...opts });
    }
    /** Queue a native vesting schedule funded by this key. The receipt's `return_data` is the schedule id. */
    vestingCreate(p, opts = {}) {
        return this.enqueue({ kind: 'vestingCreate', ...p, ...opts });
    }
    /** Queue any supported request. Jobs run one at a time, in order. A failed job rejects only its own promise. */
    enqueue(req) {
        this.queued++;
        const run = this.tail.then(() => this.runJob(req));
        this.tail = run.then(() => undefined, () => undefined);
        return run.finally(() => {
            this.queued--;
        });
    }
    /** Resolves when every job queued so far has finished (submitted or failed). */
    async onIdle() {
        let t;
        do {
            t = this.tail;
            await t;
        } while (t !== this.tail);
    }
    /**
     * Forget the local nonce and read it from chain before the next job. Call this if a submitted tx was
     * dropped (for example after a node restart) and later txs are stuck behind the gap.
     */
    resync() {
        this.nextNonce = null;
    }
    /** Wait for a queued tx to be included (`waitForReceipt` from the SDK, default 60 s timeout). */
    waitForReceipt(txHash, timeoutMs = 60000) {
        return waitForReceipt(this.client, txHash, { timeoutMs, intervalMs: this.pollMs, sleep: this.sleep, now: this.now });
    }
    async refreshChainNonce() {
        const acc = await this.client.getAccount(await this.sender());
        this.chainNonce = BigInt(acc.nonce);
        return this.chainNonce;
    }
    build(req, sender, nonce, accessList) {
        if (req.kind === 'transfer') {
            return buildTransferTransaction({ nonce, senderHex: sender, toHex: req.toHex, amount: req.amount, accessList });
        }
        if (req.kind === 'batch') {
            return buildBatchTransaction({ nonce, senderHex: sender, calls: req.calls, accessList });
        }
        if (req.kind === 'vestingCreate') {
            return buildVestingCreateTransaction({
                nonce,
                senderHex: sender,
                beneficiaryHex: req.beneficiaryHex,
                amount: req.amount,
                firstUnlockTime: req.firstUnlockTime,
                periodSecs: req.periodSecs,
                periodCount: req.periodCount,
                accessList,
            });
        }
        return buildContractCallTransaction({
            nonce,
            senderHex: sender,
            contractHex: req.contractHex,
            calldata: req.calldata,
            accessList,
        });
    }
    defaultAccessList(req, sender) {
        if (req.accessList)
            return req.accessList;
        if (req.kind === 'batch') {
            const ids = [sender.toLowerCase()];
            for (const c of req.calls) {
                const id = validateHex32(c.kind === 'transfer' ? c.toHex : c.contractHex).toLowerCase();
                if (!ids.includes(id))
                    ids.push(id);
            }
            return { read: ids, write: [...ids] };
        }
        if (req.kind === 'vestingCreate') {
            const escrow = vestingEscrowAccountHex();
            return { read: [sender, escrow], write: [sender, escrow] };
        }
        const other = validateHex32(req.kind === 'transfer' ? req.toHex : req.contractHex);
        return { read: [sender, other], write: [sender, other] };
    }
    /** Simulate at the on-chain nonce (the node rejects future nonces in simulation) and widen the access list. */
    async simulateAccessList(req, sender, accessList) {
        let { read, write } = accessList;
        let last = null;
        for (let attempt = 0; attempt < this.maxSimRetries; attempt++) {
            const probe = this.build(req, sender, this.chainNonce, { read, write });
            const hex = await signTransactionInputForClient(this.client, probe, this.secret);
            last = await this.client.simulateTransaction(hex);
            if (last.success)
                return { read, write };
            if (last.access_list_covers_suggestion === false && last.suggested_access_list) {
                ({ read, write } = mergeAccessListWithSimulation(read, write, last));
                continue;
            }
            throw new SimulationFailedError(last.error ?? 'Simulation failed', last, attempt);
        }
        throw new SimulationFailedError(`Exceeded maxSimulationRetries (${this.maxSimRetries})`, last, this.maxSimRetries - 1);
    }
    /** Wait until fewer than `maxPending` of our txs are waiting for inclusion. */
    async waitForRoom(deadline) {
        while (this.nextNonce - this.chainNonce >= BigInt(this.maxPending)) {
            if (this.now() >= deadline) {
                throw new Error(`Payout queue: ${this.maxPending} txs still pending after ${this.maxWaitMs} ms`);
            }
            await this.sleep(this.pollMs);
            await this.refreshChainNonce();
        }
    }
    async runJob(req) {
        const sender = await this.sender();
        const deadline = this.now() + this.maxWaitMs;
        await this.refreshChainNonce();
        if (this.nextNonce === null || this.nextNonce < this.chainNonce)
            this.nextNonce = this.chainNonce;
        let accessList = this.defaultAccessList(req, sender);
        if (this.simulate)
            accessList = await this.simulateAccessList(req, sender, accessList);
        let staleRetries = 0;
        for (;;) {
            await this.waitForRoom(deadline);
            const nonce = this.nextNonce;
            const signed = await signTransactionInputForClient(this.client, this.build(req, sender, nonce, accessList), this.secret);
            if (this.onSigned) {
                await this.onSigned({ id: req.id, nonce, tx_hash: transactionIdFromSignedTransactionHex(signed).toLowerCase(), signedHex: signed });
            }
            try {
                const r = await submitSignedTransactionWithHash(this.client, signed);
                this.nextNonce = nonce + 1n;
                const out = { id: req.id, tx_hash: r.tx_hash, nonce, status: r.status };
                if (this.onSubmitted)
                    await this.onSubmitted(out);
                return out;
            }
            catch (e) {
                if (isStaleNonceError(e) && staleRetries < 3) {
                    // Another sender of this key moved the nonce, or a tx we thought pending was included.
                    staleRetries++;
                    const chain = await this.refreshChainNonce();
                    this.nextNonce = chain > nonce ? chain : nonce + 1n;
                    continue;
                }
                if (isPendingLimitError(e)) {
                    // The node's cap is lower than maxPending, or other txs from this key are pending.
                    if (this.now() >= deadline)
                        throw e;
                    await this.sleep(this.pollMs);
                    await this.refreshChainNonce();
                    if (this.nextNonce - this.chainNonce > 1n) {
                        // Wait for at least one of ours to land before trying again.
                        const target = this.chainNonce + 1n;
                        while (this.chainNonce < target && this.now() < deadline) {
                            await this.sleep(this.pollMs);
                            await this.refreshChainNonce();
                        }
                    }
                    continue;
                }
                throw e;
            }
        }
    }
}
/** Shorthand for `new BoingPayoutQueue(opts)`. */
export function createPayoutQueue(opts) {
    return new BoingPayoutQueue(opts);
}
