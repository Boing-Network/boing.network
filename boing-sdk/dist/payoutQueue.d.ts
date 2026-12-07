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
import type { BoingClient } from './client.js';
import { type BuildBatchCall, type Ed25519SecretKey32 } from './transactionBuilder.js';
import type { ExecutionReceipt } from './types.js';
type AccessListHex = {
    read: string[];
    write: string[];
};
export type PayoutRequest = {
    kind: 'transfer';
    toHex: string;
    amount: bigint;
    accessList?: AccessListHex;
    id?: string;
} | {
    kind: 'contractCall';
    contractHex: string;
    calldata: Uint8Array;
    accessList?: AccessListHex;
    id?: string;
}
/** Native batch: up to 16 transfers / contract calls under one nonce, all or nothing. */
 | {
    kind: 'batch';
    calls: BuildBatchCall[];
    accessList?: AccessListHex;
    id?: string;
}
/** Native vesting schedule for `beneficiaryHex`, funded by the queue's key. */
 | {
    kind: 'vestingCreate';
    beneficiaryHex: string;
    amount: bigint;
    firstUnlockTime: bigint;
    periodSecs: bigint;
    periodCount: number;
    accessList?: AccessListHex;
    id?: string;
};
export interface SubmittedPayout {
    /** Your own id from the request (for example a database row id), echoed back. */
    id?: string;
    tx_hash: string;
    nonce: bigint;
    /** `already_pending` means the same signed bytes were already in the mempool (still a success). */
    status: 'submitted' | 'already_pending';
}
export interface PayoutQueueOptions {
    client: BoingClient;
    secretKey32: Ed25519SecretKey32;
    /**
     * Most txs from this key waiting for inclusion at once. Default **4**, which is the node's default
     * limit for untipped pending txs per sender. Raise it only if your node allows more.
     */
    maxPending?: number;
    /** Simulate each tx first to fix the access list and catch failures before a nonce is used. Default true. */
    simulate?: boolean;
    /** Simulation retries while widening the access list. Default 6. */
    maxSimulationRetries?: number;
    /** Poll interval while waiting for room in the mempool or for a receipt. Default 1000 ms. */
    pollIntervalMs?: number;
    /** Give up waiting for room in the mempool after this long. Default 120000 ms. */
    maxWaitMs?: number;
    /**
     * Called after each successful submit, before the next job starts. Persist `tx_hash` and `nonce` here
     * so a crash can be reconciled with `boing_getTransactionReceipt`.
     */
    onSubmitted?: (p: SubmittedPayout) => void | Promise<void>;
    /**
     * Called with the signed bytes **before** each submit. Persist them so that after a crash you can
     * resubmit the same bytes (`submitSignedTransactionIdempotent`) instead of paying twice. If this
     * throws, the job fails and nothing is submitted.
     */
    onSigned?: (p: {
        id?: string;
        nonce: bigint;
        tx_hash: string;
        signedHex: string;
    }) => void | Promise<void>;
    /** Injected for tests. */
    sleep?: (ms: number) => Promise<void>;
    /** Injected for tests. */
    now?: () => number;
}
/** `stale nonce: account nonce is N, tx nonce is M` from the mempool. */
export declare function isStaleNonceError(e: unknown): boolean;
/** Per-sender pending caps (`Pending limit exceeded` or `Free-tx pending limit exceeded`). */
export declare function isPendingLimitError(e: unknown): boolean;
export declare class BoingPayoutQueue {
    private readonly client;
    private readonly secret;
    private readonly maxPending;
    private readonly simulate;
    private readonly maxSimRetries;
    private readonly pollMs;
    private readonly maxWaitMs;
    private readonly onSubmitted?;
    private readonly onSigned?;
    private readonly sleep;
    private readonly now;
    private senderHex;
    /** Next nonce this queue will use; null until first fetched or after `resync()`. */
    private nextNonce;
    /** Last nonce seen on chain (txs below it are included). */
    private chainNonce;
    private tail;
    private queued;
    constructor(opts: PayoutQueueOptions);
    /** Jobs waiting or running in this queue. */
    get size(): number;
    /** The key's account id (0x + 64 hex). */
    sender(): Promise<string>;
    /** Queue a native BOING transfer. Resolves once the tx is accepted by the mempool. */
    transfer(toHex: string, amount: bigint, opts?: {
        id?: string;
        accessList?: AccessListHex;
    }): Promise<SubmittedPayout>;
    /** Queue a contract call (token mint, item grant, ...). Resolves once accepted by the mempool. */
    contractCall(contractHex: string, calldata: Uint8Array, opts?: {
        id?: string;
        accessList?: AccessListHex;
    }): Promise<SubmittedPayout>;
    /** Queue a native batch (up to 16 steps, all or nothing). Resolves once accepted by the mempool. */
    batch(calls: BuildBatchCall[], opts?: {
        id?: string;
        accessList?: AccessListHex;
    }): Promise<SubmittedPayout>;
    /** Queue a native vesting schedule funded by this key. The receipt's `return_data` is the schedule id. */
    vestingCreate(p: {
        beneficiaryHex: string;
        amount: bigint;
        firstUnlockTime: bigint;
        periodSecs: bigint;
        periodCount: number;
    }, opts?: {
        id?: string;
        accessList?: AccessListHex;
    }): Promise<SubmittedPayout>;
    /** Queue any supported request. Jobs run one at a time, in order. A failed job rejects only its own promise. */
    enqueue(req: PayoutRequest): Promise<SubmittedPayout>;
    /** Resolves when every job queued so far has finished (submitted or failed). */
    onIdle(): Promise<void>;
    /**
     * Forget the local nonce and read it from chain before the next job. Call this if a submitted tx was
     * dropped (for example after a node restart) and later txs are stuck behind the gap.
     */
    resync(): void;
    /** Wait for a queued tx to be included (`waitForReceipt` from the SDK, default 60 s timeout). */
    waitForReceipt(txHash: string, timeoutMs?: number): Promise<ExecutionReceipt>;
    private refreshChainNonce;
    private build;
    private defaultAccessList;
    /** Simulate at the on-chain nonce (the node rejects future nonces in simulation) and widen the access list. */
    private simulateAccessList;
    /** Wait until fewer than `maxPending` of our txs are waiting for inclusion. */
    private waitForRoom;
    private runJob;
}
/** Shorthand for `new BoingPayoutQueue(opts)`. */
export declare function createPayoutQueue(opts: PayoutQueueOptions): BoingPayoutQueue;
export {};
//# sourceMappingURL=payoutQueue.d.ts.map