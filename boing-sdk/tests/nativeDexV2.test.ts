import { describe, expect, it } from 'vitest';
import {
  MAINNET_BETA_NO_FEE_ADMIN,
  MAINNET_BETA_POOL_V12_CODE_HASH,
  NATIVE_CP_NO_FEE_ADMIN_HEX,
  NATIVE_CP_POOL_V12_BYTECODE_HEX,
  buildCreatePoolV2BatchCalls,
  buildCreatePoolV2BatchTransaction,
  bytesToHex,
  encodeNativeDexCreatePoolV2Calldata,
  hexToBytes,
  predictNativeDexPoolFactoryV2Address,
  predictNativeDexV2PoolAddress,
} from '../src/index.js';
import { blake3 } from '@noble/hashes/blake3';

const id = (b: string) => `0x${b.repeat(32)}`;
const DEPLOYER = id('de');
const TA = id('a1');
const TB = id('b1');
const DIR = id('d1');
// From boing_execution (Rust): factory deployed by 0xde..de, pool for (0xa1.., 0xb1..).
const FACTORY = '0x6aeaa25aa12ad2b19350a3d9937cfba1276c16dd117c54b0582e470a6e9d1459';
const POOL = '0x21ed85c8eb5d1af73e9a5182fcd52ad8d03d463aebc30c577d4d2a422b99d38d';

describe('native DEX v2', () => {
  it('pool v12 bytecode matches the mainnet beta hash', () => {
    expect(bytesToHex(blake3(hexToBytes(NATIVE_CP_POOL_V12_BYTECODE_HEX)))).toBe(MAINNET_BETA_POOL_V12_CODE_HASH);
    expect(NATIVE_CP_NO_FEE_ADMIN_HEX).toBe(MAINNET_BETA_NO_FEE_ADMIN);
  });

  it('predicts the same factory and pool ids as Rust (pool id is order-independent)', () => {
    expect(predictNativeDexPoolFactoryV2Address(DEPLOYER)).toBe(FACTORY);
    expect(predictNativeDexV2PoolAddress(FACTORY, TA, TB)).toBe(POOL);
    expect(predictNativeDexV2PoolAddress(FACTORY, TB, TA)).toBe(POOL);
  });

  it('encodes create_pool like Rust', () => {
    expect(bytesToHex(encodeNativeDexCreatePoolV2Calldata(TA, TB, DIR))).toBe(
      `0x${'00'.repeat(31)}c1${'a1'.repeat(32)}${'b1'.repeat(32)}${'d1'.repeat(32)}`,
    );
  });

  it('builds approve → create_pool → add_liquidity against the predicted pool', () => {
    const { poolHex, calls } = buildCreatePoolV2BatchCalls({
      senderHex: id('11'),
      factoryHex: FACTORY,
      directoryHex: DIR,
      tokenAHex: TA,
      tokenBHex: TB,
      amountA: 1000n,
      amountB: 4000n,
    });
    expect(poolHex).toBe(POOL);
    expect(calls.map((c) => c.contractHex)).toEqual([TA, TB, FACTORY, POOL]);
    const { tx } = buildCreatePoolV2BatchTransaction({
      senderHex: id('11'),
      factoryHex: FACTORY,
      directoryHex: DIR,
      tokenAHex: TA,
      tokenBHex: TB,
      amountA: 1000n,
      amountB: 4000n,
    });
    expect(tx.accessList.write.length).toBe(6);
    expect(() =>
      buildCreatePoolV2BatchCalls({ senderHex: id('11'), factoryHex: FACTORY, directoryHex: DIR, tokenAHex: TA, tokenBHex: TA, amountA: 1n, amountB: 1n }),
    ).toThrow();
  });
});
