import { describe, expect, it } from 'vitest';
import {
  MAINNET_BETA_NO_FEE_ADMIN,
  MAINNET_BETA_POOL_V11_CODE_HASH,
  MainnetBetaPoolError,
  assertMainnetBetaPool,
  checkMainnetBetaPoolState,
  isMainnetBetaChain,
} from '../src/index.js';
import type { BoingClient } from '../src/client.js';

const POOL = `0x${'ab'.repeat(32)}`;
const word = (n: number) => `0x${n.toString(16).padStart(64, '0')}`;

function fakeClient(codeHash: string | null, feeAdmin: string, fee: string): BoingClient {
  return {
    getContractCode: async () => (codeHash == null ? null : { bytecode: '0x00', code_hash: codeHash, size: 1 }),
    getContractStorage: async (_id: string, key: string) => ({
      value: key.endsWith('08') ? feeAdmin : fee,
    }),
  } as unknown as BoingClient;
}

describe('mainnet beta pool rails', () => {
  it('constants are 32-byte hex', () => {
    expect(MAINNET_BETA_POOL_V11_CODE_HASH).toMatch(/^0x[0-9a-f]{64}$/);
    expect(MAINNET_BETA_NO_FEE_ADMIN).toMatch(/^0x[0-9a-f]{64}$/);
    expect(Buffer.from(MAINNET_BETA_NO_FEE_ADMIN.slice(2, 22), 'hex').toString('ascii')).toBe('NOFEEADMIN');
  });

  it('accepts a v11 pool with a burned fee admin and 30 bps (or unset) fee', () => {
    for (const fee of [word(30), word(0)]) {
      expect(
        checkMainnetBetaPoolState({
          pool: POOL,
          codeHash: MAINNET_BETA_POOL_V11_CODE_HASH.toUpperCase().replace('0X', '0x'),
          feeAdminWord: MAINNET_BETA_NO_FEE_ADMIN,
          swapFeeBpsWord: fee,
        }),
      ).toBeNull();
    }
  });

  it('rejects other templates, live fee admins and other fees', () => {
    const base = { pool: POOL, codeHash: MAINNET_BETA_POOL_V11_CODE_HASH, feeAdminWord: MAINNET_BETA_NO_FEE_ADMIN, swapFeeBpsWord: word(30) };
    expect(checkMainnetBetaPoolState({ ...base, codeHash: null })).toBe('no_code');
    expect(checkMainnetBetaPoolState({ ...base, codeHash: `0x${'11'.repeat(32)}` })).toBe('not_pool_v11');
    expect(checkMainnetBetaPoolState({ ...base, feeAdminWord: `0x${'22'.repeat(32)}` })).toBe('fee_admin_not_burned');
    expect(checkMainnetBetaPoolState({ ...base, swapFeeBpsWord: word(100) })).toBe('fee_not_30_bps');
  });

  it('assertMainnetBetaPool reads code and storage over RPC', async () => {
    await expect(
      assertMainnetBetaPool(fakeClient(MAINNET_BETA_POOL_V11_CODE_HASH, MAINNET_BETA_NO_FEE_ADMIN, word(30)), POOL),
    ).resolves.toBeUndefined();
    const err = await assertMainnetBetaPool(fakeClient(`0x${'11'.repeat(32)}`, MAINNET_BETA_NO_FEE_ADMIN, word(30)), POOL).catch(
      (e) => e,
    );
    expect(err).toBeInstanceOf(MainnetBetaPoolError);
    expect(err.code).toBe('not_pool_v11');
  });

  it('isMainnetBetaChain', () => {
    expect(isMainnetBetaChain(6914)).toBe(true);
    expect(isMainnetBetaChain('0x1b02')).toBe(true);
    expect(isMainnetBetaChain('6914')).toBe(true);
    expect(isMainnetBetaChain(6913)).toBe(false);
    expect(isMainnetBetaChain('nope')).toBe(false);
  });
});
