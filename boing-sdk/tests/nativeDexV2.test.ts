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
const FACTORY = '0x4398fc65067cf32b9bf9d1afb8d5ca3e3405a2411d25a20866e168cd28f934ef';
// Same, built for creator = deployer (`native_dex_v2_deploy 0xde..de`).
const FACTORY_FOR_DEPLOYER = '0x269fc9aec4b389cd9bde863185bed7bc38bfbc607160e2c53379236bba300c8d';
const POOL = '0xac4aec88a60e84a479903f5dd59f6e9d4d00bb1e9ebacd9667c03bbd211835d3';

describe('native DEX v2', () => {
  it('pool v12 bytecode matches the mainnet beta hash', () => {
    expect(bytesToHex(blake3(hexToBytes(NATIVE_CP_POOL_V12_BYTECODE_HEX)))).toBe(MAINNET_BETA_POOL_V12_CODE_HASH);
    expect(NATIVE_CP_NO_FEE_ADMIN_HEX).toBe(MAINNET_BETA_NO_FEE_ADMIN);
  });

  it('predicts the same factory and pool ids as Rust (pool id is order-independent)', () => {
    expect(predictNativeDexPoolFactoryV2Address(DEPLOYER)).toBe(FACTORY);
    expect(predictNativeDexPoolFactoryV2Address(DEPLOYER, DEPLOYER)).toBe(FACTORY_FOR_DEPLOYER);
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
