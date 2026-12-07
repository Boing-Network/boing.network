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
import type { BoingClient } from './client.js';
import { BoingRpcError } from './errors.js';
import { submitSignedTransactionWithHash } from './submitIdempotent.js';
import { SimulationFailedError } from './submitFlow.js';
import {
  buildBatchTransaction,
  buildContractCallTransaction,
  buildTransferTransaction,
  buildVestingCreateTransaction,
  vestingEscrowAccountHex,
  type BuildBatchCall,
  senderHexFromSecretKey,
  signTransactionInputForClient,
  type Ed25519SecretKey32,
} from './transactionBuilder.js';
import type { ExecutionReceipt, SimulateResult } from './types.js';
import type { TransactionInput } from './bincode.js';
import { validateHex32 } from './hex.js';
import { transactionIdFromSignedTransactionHex } from './bincode.js';
import { waitForReceipt } from './callEffect.js';

type AccessListHex = { read: string[]; write: string[] };

export type PayoutRequest =
  | { kind: 'transfer'; toHex: string; amount: bigint; accessList?: AccessListHex; id?: string }
  | { kind: 'contractCall'; contractHex: string; calldata: Uint8Array; accessList?: AccessListHex; id?: string }
  /** Native batch: up to 16 transfers / contract calls under one nonce, all or nothing. */
  | { kind: 'batch'; calls: BuildBatchCall[]; accessList?: AccessListHex; id?: string }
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
  onSigned?: (p: { id?: string; nonce: bigint; tx_hash: string; signedHex: string }) => void | Promise<void>;
  /** Injected for tests. */
  sleep?: (ms: number) => Promise<void>;
  /** Injected for tests. */
  now?: () => number;
}

const defaultSleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** `stale nonce: account nonce is N, tx nonce is M` from the mempool. */
export function isStaleNonceError(e: unknown): boolean {
  return e instanceof BoingRpcError && /stale nonce/i.test(e.message);
}

/** Per-sender pending caps (`Pending limit exceeded` or `Free-tx pending limit exceeded`). */
export function isPendingLimitError(e: unknown): boolean {
  return e instanceof BoingRpcError && /pending limit exceeded/i.test(e.message);
}

export class BoingPayoutQueue {
  private readonly client: BoingClient;
  private readonly secret: Ed25519SecretKey32;
  private readonly maxPending: number;
  private readonly simulate: boolean;
  private readonly maxSimRetries: number;
  private readonly pollMs: number;
  private readonly maxWaitMs: number;
  private readonly onSubmitted?: PayoutQueueOptions['onSubmitted'];
  private readonly onSigned?: PayoutQueueOptions['onSigned'];
  private readonly sleep: (ms: number) => Promise<void>;
  private readonly now: () => number;

  private senderHex: string | null = null;
  /** Next nonce this queue will use; null until first fetched or after `resync()`. */
  private nextNonce: bigint | null = null;
  /** Last nonce seen on chain (txs below it are included). */
  private chainNonce = 0n;
  private tail: Promise<unknown> = Promise.resolve();
  private queued = 0;

  constructor(opts: PayoutQueueOptions) {
    if (opts.secretKey32.length !== 32) throw new Error('secretKey32 must be 32 bytes');
    this.client = opts.client;
    this.secret = opts.secretKey32;
    this.maxPending = Math.max(1, opts.maxPending ?? 4);
    this.simulate = opts.simulate ?? true;
    this.maxSimRetries = Math.max(1, opts.maxSimulationRetries ?? 6);
    this.pollMs = opts.pollIntervalMs ?? 1000;
    this.maxWaitMs = opts.maxWaitMs ?? 120_000;
    this.onSubmitted = opts.onSubmitted;
    this.onSigned = opts.onSigned;
    this.sleep = opts.sleep ?? defaultSleep;
    this.now = opts.now ?? Date.now;
  }

  /** Jobs waiting or running in this queue. */
  get size(): number {
    return this.queued;
  }

  /** The key's account id (0x + 64 hex). */
  async sender(): Promise<string> {
    if (!this.senderHex) this.senderHex = await senderHexFromSecretKey(this.secret);
    return this.senderHex;
  }

  /** Queue a native BOING transfer. Resolves once the tx is accepted by the mempool. */
  transfer(toHex: string, amount: bigint, opts: { id?: string; accessList?: AccessListHex } = {}): Promise<SubmittedPayout> {
    return this.enqueue({ kind: 'transfer', toHex, amount, ...opts });
  }

  /** Queue a contract call (token mint, item grant, ...). Resolves once accepted by the mempool. */
  contractCall(
    contractHex: string,
    calldata: Uint8Array,
    opts: { id?: string; accessList?: AccessListHex } = {},
  ): Promise<SubmittedPayout> {
    return this.enqueue({ kind: 'contractCall', contractHex, calldata, ...opts });
  }

  /** Queue a native batch (up to 16 steps, all or nothing). Resolves once accepted by the mempool. */
  batch(calls: BuildBatchCall[], opts: { id?: string; accessList?: AccessListHex } = {}): Promise<SubmittedPayout> {
    return this.enqueue({ kind: 'batch', calls, ...opts });
  }

  /** Queue a native vesting schedule funded by this key. The receipt's `return_data` is the schedule id. */
  vestingCreate(
    p: { beneficiaryHex: string; amount: bigint; firstUnlockTime: bigint; periodSecs: bigint; periodCount: number },
    opts: { id?: string; accessList?: AccessListHex } = {},
  ): Promise<SubmittedPayout> {
    return this.enqueue({ kind: 'vestingCreate', ...p, ...opts });
  }

  /** Queue any supported request. Jobs run one at a time, in order. A failed job rejects only its own promise. */
  enqueue(req: PayoutRequest): Promise<SubmittedPayout> {
    this.queued++;
    const run = this.tail.then(() => this.runJob(req));
    this.tail = run.then(
      () => undefined,
      () => undefined,
    );
    return run.finally(() => {
      this.queued--;
    });
  }

  /** Resolves when every job queued so far has finished (submitted or failed). */
  async onIdle(): Promise<void> {
    let t: Promise<unknown>;
    do {
      t = this.tail;
      await t;
    } while (t !== this.tail);
  }

  /**
   * Forget the local nonce and read it from chain before the next job. Call this if a submitted tx was
   * dropped (for example after a node restart) and later txs are stuck behind the gap.
   */
  resync(): void {
    this.nextNonce = null;
  }

  /** Wait for a queued tx to be included (`waitForReceipt` from the SDK, default 60 s timeout). */
  waitForReceipt(txHash: string, timeoutMs = 60_000): Promise<ExecutionReceipt> {
    return waitForReceipt(this.client, txHash, { timeoutMs, intervalMs: this.pollMs, sleep: this.sleep, now: this.now });
  }

  private async refreshChainNonce(): Promise<bigint> {
    const acc = await this.client.getAccount(await this.sender());
    this.chainNonce = BigInt(acc.nonce);
    return this.chainNonce;
  }

  private build(req: PayoutRequest, sender: string, nonce: bigint, accessList: AccessListHex): TransactionInput {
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

  private defaultAccessList(req: PayoutRequest, sender: string): AccessListHex {
    if (req.accessList) return req.accessList;
    if (req.kind === 'batch') {
      const ids = [sender.toLowerCase()];
      for (const c of req.calls) {
        const id = validateHex32(c.kind === 'transfer' ? c.toHex : c.contractHex).toLowerCase();
        if (!ids.includes(id)) ids.push(id);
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
  private async simulateAccessList(req: PayoutRequest, sender: string, accessList: AccessListHex): Promise<AccessListHex> {
    let { read, write } = accessList;
    let last: SimulateResult | null = null;
    for (let attempt = 0; attempt < this.maxSimRetries; attempt++) {
      const probe = this.build(req, sender, this.chainNonce, { read, write });
      const hex = await signTransactionInputForClient(this.client, probe, this.secret);
      last = await this.client.simulateTransaction(hex);
      if (last.success) return { read, write };
      if (last.access_list_covers_suggestion === false && last.suggested_access_list) {
        ({ read, write } = mergeAccessListWithSimulation(read, write, last));
        continue;
      }
      throw new SimulationFailedError(last.error ?? 'Simulation failed', last, attempt);
    }
    throw new SimulationFailedError(`Exceeded maxSimulationRetries (${this.maxSimRetries})`, last!, this.maxSimRetries - 1);
  }

  /** Wait until fewer than `maxPending` of our txs are waiting for inclusion. */
  private async waitForRoom(deadline: number): Promise<void> {
    while (this.nextNonce! - this.chainNonce >= BigInt(this.maxPending)) {
      if (this.now() >= deadline) {
        throw new Error(`Payout queue: ${this.maxPending} txs still pending after ${this.maxWaitMs} ms`);
      }
      await this.sleep(this.pollMs);
      await this.refreshChainNonce();
    }
  }

  private async runJob(req: PayoutRequest): Promise<SubmittedPayout> {
    const sender = await this.sender();
    const deadline = this.now() + this.maxWaitMs;

    await this.refreshChainNonce();
    if (this.nextNonce === null || this.nextNonce < this.chainNonce) this.nextNonce = this.chainNonce;

    let accessList = this.defaultAccessList(req, sender);
    if (this.simulate) accessList = await this.simulateAccessList(req, sender, accessList);

    let staleRetries = 0;
    for (;;) {
      await this.waitForRoom(deadline);
      const nonce: bigint = this.nextNonce!;
      const signed = await signTransactionInputForClient(this.client, this.build(req, sender, nonce, accessList), this.secret);
      if (this.onSigned) {
        await this.onSigned({ id: req.id, nonce, tx_hash: transactionIdFromSignedTransactionHex(signed).toLowerCase(), signedHex: signed });
      }
      try {
        const r = await submitSignedTransactionWithHash(this.client, signed);
        this.nextNonce = nonce + 1n;
        const out: SubmittedPayout = { id: req.id, tx_hash: r.tx_hash, nonce, status: r.status };
        if (this.onSubmitted) await this.onSubmitted(out);
        return out;
      } catch (e) {
        if (isStaleNonceError(e) && staleRetries < 3) {
          // Another sender of this key moved the nonce, or a tx we thought pending was included.
          staleRetries++;
          const chain = await this.refreshChainNonce();
          this.nextNonce = chain > nonce ? chain : nonce + 1n;
          continue;
        }
        if (isPendingLimitError(e)) {
          // The node's cap is lower than maxPending, or other txs from this key are pending.
          if (this.now() >= deadline) throw e;
          await this.sleep(this.pollMs);
          await this.refreshChainNonce();
          if (this.nextNonce! - this.chainNonce > 1n) {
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
export function createPayoutQueue(opts: PayoutQueueOptions): BoingPayoutQueue {
  return new BoingPayoutQueue(opts);
}
