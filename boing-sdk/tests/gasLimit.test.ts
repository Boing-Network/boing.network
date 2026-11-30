import { describe, expect, it } from 'vitest';
import type { BoingClient } from '../src/client.js';
import { encodeSignedTransaction, type TransactionInput } from '../src/bincode.js';
import {
  estimateGasLimit,
  payloadRunsVm,
  signingHashFor,
  withEstimatedGasLimit,
  withGasLimit,
} from '../src/transactionBuilder.js';
import { bytesToHex } from '../src/hex.js';

const sender = new Uint8Array(32).fill(7);
const call: TransactionInput = {
  nonce: 0n,
  sender,
  payload: { kind: 'contractCall', contract: new Uint8Array(32).fill(2), calldata: new Uint8Array([1]) },
  accessList: { read: [sender], write: [sender] },
};
const transfer: TransactionInput = {
  ...call,
  payload: { kind: 'transfer', to: new Uint8Array(32).fill(3), amount: 1n },
};

function mockClient(result: Record<string, unknown>, seen: string[] = []): BoingClient {
  return {
    simulateTransaction: async (hex: string) => {
      seen.push(hex);
      return result;
    },
  } as unknown as BoingClient;
}

describe('declared gas limit', () => {
  it('appends tip and gas limit to the signed encoding only when set', () => {
    const sig = new Uint8Array(64);
    const plain = encodeSignedTransaction(call, sig);
    expect(encodeSignedTransaction(withGasLimit(call, 0n), sig)).toEqual(plain);
    const g = encodeSignedTransaction(withGasLimit(call, 300_000n), sig);
    expect(g.length).toBe(plain.length + 16 + 8);
    expect(Array.from(g.slice(plain.length, plain.length + 16))).toEqual(new Array(16).fill(0));
    expect(new DataView(g.buffer, g.byteOffset + plain.length + 16, 8).getBigUint64(0, true)).toBe(300_000n);
  });

  it('binds the gas limit into the digest and needs a chain id', () => {
    const a = signingHashFor(withGasLimit(call, 300_000n), { chainId: 6914 });
    const b = signingHashFor(withGasLimit(call, 300_001n), { chainId: 6914 });
    const none = signingHashFor(call, { chainId: 6914 });
    expect(bytesToHex(a)).not.toBe(bytesToHex(b));
    expect(bytesToHex(a)).not.toBe(bytesToHex(none));
    expect(() => signingHashFor(withGasLimit(call, 1n), { chainId: null })).toThrow(/chain id/);
  });

  it('rejects values outside u64', () => {
    expect(() => withGasLimit(call, -1n)).toThrow(RangeError);
    expect(() => withGasLimit(call, 1n << 64n)).toThrow(RangeError);
  });

  it('only VM payloads take a gas limit', () => {
    expect(payloadRunsVm(call)).toBe(true);
    expect(payloadRunsVm(transfer)).toBe(false);
  });

  it('estimates from the node suggestion, simulating without a gas limit', async () => {
    const seen: string[] = [];
    const c = mockClient({ success: true, gas_used: 270_000, gas_limit_supported: true, suggested_gas_limit: 347_500 }, seen);
    expect(await estimateGasLimit(c, withGasLimit(call, 5n))).toBe(347_500n);
    expect(seen[0]).toBe(bytesToHex(encodeSignedTransaction(call, new Uint8Array(64))));
    const tx = await withEstimatedGasLimit(c, call);
    expect(tx.gasLimit).toBe(347_500n);
  });

  it('leaves the tx unchanged when the node does not support it or the call fails', async () => {
    const unsupported = mockClient({ success: true, gas_used: 1, gas_limit_supported: false, suggested_gas_limit: 10_001 });
    expect(await estimateGasLimit(unsupported, call)).toBeNull();
    const old = mockClient({ success: true, gas_used: 1 });
    expect((await withEstimatedGasLimit(old, call)).gasLimit).toBeUndefined();
    const failed = mockClient({ success: false, gas_used: 0, gas_limit_supported: true, suggested_gas_limit: null });
    expect(await estimateGasLimit(failed, call)).toBeNull();
    const seen: string[] = [];
    expect(await estimateGasLimit(mockClient({}, seen), transfer)).toBeNull();
    expect(seen).toHaveLength(0);
  });
});
