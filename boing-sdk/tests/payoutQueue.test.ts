import { describe, expect, it } from 'vitest';
import { BoingRpcError } from '../src/errors.js';
import { BoingPayoutQueue } from '../src/payoutQueue.js';
import { senderHexFromSecretKey, vestingEscrowAccountHex } from '../src/transactionBuilder.js';
import { PayloadVariant } from '../src/bincode.js';

const KEY = new Uint8Array(32).fill(7);
const TO = '0x' + '0a'.repeat(32);
const CONTRACT = '0x' + '11'.repeat(32);

/** Nonce = first 8 bytes (LE) of the signed tx. */
function nonceOf(hex: string): bigint {
  const b = Buffer.from(hex.replace(/^0x/, '').slice(0, 16), 'hex');
  return b.readBigUInt64LE(0);
}

/**
 * Fake node: an account nonce, a mempool with a per-sender cap, and a `mine()` that includes pending
 * txs in nonce order. Unknown methods (chain id detection) fail, so signing falls back gracefully.
 */
function fakeNode(opts: { cap?: number; startNonce?: number; simulate?: (hex: string) => unknown } = {}) {
  const cap = opts.cap ?? 4;
  let chainNonce = BigInt(opts.startNonce ?? 0);
  const pending = new Map<bigint, string>();
  const submitted: bigint[] = [];
  const simulated: bigint[] = [];
  let failNext: Error | null = null;
  const client = {
    async getAccount() {
      return { balance: '0', nonce: Number(chainNonce), stake: '0' };
    },
    async simulateTransaction(hex: string) {
      simulated.push(nonceOf(hex));
      if (nonceOf(hex) !== chainNonce) return { success: false, gas_used: 0, return_data: '0x', error: 'Invalid nonce' };
      return (opts.simulate?.(hex) as never) ?? { success: true, gas_used: 21000, return_data: '0x', access_list_covers_suggestion: true };
    },
    async submitTransaction(hex: string) {
      if (failNext) {
        const e = failNext;
        failNext = null;
        throw e;
      }
      const n = nonceOf(hex);
      if (n < chainNonce) throw new BoingRpcError(-32000, `stale nonce: account nonce is ${chainNonce}, tx nonce is ${n}`);
      if (pending.size >= cap) throw new BoingRpcError(-32000, `Pending limit exceeded: sender has too many pending txs (max ${cap})`);
      pending.set(n, hex);
      submitted.push(n);
      return { tx_hash: '0x' + n.toString(16).padStart(64, '0') };
    },
    async getTransactionReceipt() {
      return null;
    },
    async request() {
      throw new Error('not supported');
    },
  };
  const proxy = new Proxy(client as Record<string, unknown>, {
    get(t, p) {
      if (p in t) return t[p as string];
      return async () => {
        throw new Error('unsupported ' + String(p));
      };
    },
  });
  return {
    client: proxy as never,
    submitted,
    simulated,
    mine() {
      while (pending.has(chainNonce)) {
        pending.delete(chainNonce);
        chainNonce++;
      }
    },
    setChainNonce(n: number) {
      chainNonce = BigInt(n);
    },
    failNextSubmit(e: Error) {
      failNext = e;
    },
    get pendingCount() {
      return pending.size;
    },
  };
}

/** Payload variant: u32 LE right after nonce (8) + sender (32). */
function variantOf(hex: string): number {
  return Buffer.from(hex.replace(/^0x/, '').slice(80, 88), 'hex').readUInt32LE(0);
}

describe('BoingPayoutQueue', () => {
  it('queues native batches and vesting schedules', async () => {
    const seen: string[] = [];
    const node = fakeNode({
      simulate: (hex) => {
        seen.push(hex);
        return undefined;
      },
    });
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY });
    const a = await q.batch([
      { kind: 'transfer', toHex: TO, amount: 5n },
      { kind: 'transfer', toHex: '0x' + '0b'.repeat(32), amount: 6n },
    ], { id: 'batch-1' });
    node.mine();
    const b = await q.vestingCreate({ beneficiaryHex: TO, amount: 9n, firstUnlockTime: 2_000_000_000n, periodSecs: 2_629_746n, periodCount: 6 }, { id: 'vest-1' });
    expect([a.nonce, b.nonce]).toEqual([0n, 1n]);
    expect(a.id).toBe('batch-1');
    expect(variantOf(seen[0])).toBe(PayloadVariant.Batch);
    expect(variantOf(seen[1])).toBe(PayloadVariant.VestingCreate);
  });

  it('derives the vesting escrow account like the node (blake3 of the domain)', () => {
    expect(vestingEscrowAccountHex()).toBe('0xa5a7b4e84a27097afd2d6fcb3d8832618529bb6011f5bbafce78f106dee7610e');
  });

  it('assigns consecutive nonces to concurrent jobs, in order', async () => {
    const node = fakeNode({ startNonce: 5 });
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY, simulate: false });
    const res = await Promise.all([q.transfer(TO, 1n, { id: 'a' }), q.transfer(TO, 2n, { id: 'b' }), q.contractCall(CONTRACT, new Uint8Array([1]))]);
    expect(res.map((r) => r.nonce)).toEqual([5n, 6n, 7n]);
    expect(res[0].id).toBe('a');
    expect(node.submitted).toEqual([5n, 6n, 7n]);
    expect(q.size).toBe(0);
  });

  it('waits for inclusion when maxPending txs are in flight', async () => {
    const node = fakeNode();
    let sleeps = 0;
    const q = new BoingPayoutQueue({
      client: node.client,
      secretKey32: KEY,
      simulate: false,
      maxPending: 2,
      sleep: async () => {
        sleeps++;
        node.mine();
      },
    });
    const res = await Promise.all([1n, 2n, 3n, 4n, 5n].map((a) => q.transfer(TO, a)));
    expect(res.map((r) => r.nonce)).toEqual([0n, 1n, 2n, 3n, 4n]);
    expect(sleeps).toBeGreaterThan(0);
    expect(node.pendingCount).toBeLessThanOrEqual(2);
  });

  it('a failed job does not use a nonce or block later jobs', async () => {
    const node = fakeNode();
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY, simulate: false });
    node.failNextSubmit(new BoingRpcError(-32000, 'insufficient balance for fee: have 0, need 1'));
    const a = q.transfer(TO, 1n);
    const b = q.transfer(TO, 2n);
    await expect(a).rejects.toThrow(/insufficient balance/);
    expect((await b).nonce).toBe(0n);
  });

  it('resyncs on stale nonce (key used elsewhere)', async () => {
    const node = fakeNode();
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY, simulate: false });
    expect((await q.transfer(TO, 1n)).nonce).toBe(0n);
    node.mine();
    node.setChainNonce(10); // another process sent 9 txs
    expect((await q.transfer(TO, 1n)).nonce).toBe(10n);
  });

  it('backs off on the node pending limit when it is lower than maxPending', async () => {
    const node = fakeNode({ cap: 1 });
    const q = new BoingPayoutQueue({
      client: node.client,
      secretKey32: KEY,
      simulate: false,
      maxPending: 4,
      sleep: async () => node.mine(),
    });
    const res = await Promise.all([q.transfer(TO, 1n), q.transfer(TO, 2n), q.transfer(TO, 3n)]);
    expect(res.map((r) => r.nonce)).toEqual([0n, 1n, 2n]);
  });

  it('simulates at the on-chain nonce and surfaces simulation failures without using a nonce', async () => {
    let fail = true;
    const node = fakeNode({
      startNonce: 3,
      simulate: () => (fail ? { success: false, gas_used: 0, return_data: '0x', error: 'revert: not admin' } : undefined),
    });
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY });
    await expect(q.contractCall(CONTRACT, new Uint8Array([1]))).rejects.toThrow(/not admin/);
    fail = false;
    const a = await q.transfer(TO, 1n);
    const b = await q.transfer(TO, 1n);
    expect([a.nonce, b.nonce]).toEqual([3n, 4n]);
    expect(node.simulated.every((n) => n === 3n)).toBe(true);
  });

  it('calls onSubmitted before the next job and exposes the sender', async () => {
    const node = fakeNode();
    const seen: bigint[] = [];
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY, simulate: false, onSubmitted: (p) => void seen.push(p.nonce) });
    q.transfer(TO, 1n);
    q.transfer(TO, 1n);
    await q.onIdle();
    expect(seen).toEqual([0n, 1n]);
    expect(await q.sender()).toBe(await senderHexFromSecretKey(KEY));
  });
});

describe('BoingPayoutQueue crash safety', () => {
  it('hands over the signed bytes before submitting, with the tx id the node returns', async () => {
    const node = fakeNode();
    const log: string[] = [];
    const q = new BoingPayoutQueue({
      client: node.client,
      secretKey32: KEY,
      simulate: false,
      onSigned: (p) => void log.push(`signed:${p.nonce}:${p.signedHex.length > 100}`),
      onSubmitted: (p) => void log.push(`submitted:${p.nonce}`),
    });
    await q.transfer(TO, 1n);
    expect(log).toEqual(['signed:0:true', 'submitted:0']);
  });

  it('does not submit when onSigned throws', async () => {
    const node = fakeNode();
    const q = new BoingPayoutQueue({ client: node.client, secretKey32: KEY, simulate: false, onSigned: () => { throw new Error('db down'); } });
    await expect(q.transfer(TO, 1n)).rejects.toThrow('db down');
    expect(node.submitted).toEqual([]);
  });
});
