import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  assertBoingTokenDeployable,
  boingTokenAllowanceStorageKeyForVersionHex,
  boingTokenBalanceStorageKeyForVersionHex,
  boingTokenBalanceStorageKeyHex,
  boingTokenBytecodeHex,
  recommendedBoingTokenVersion,
} from '../src/boingToken.js';
import {
  DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX,
  boingLpVaultV4DeployBytecode,
  fungibleV5AllowanceStorageKeyHex,
  fungibleV5BalanceStorageKeyHex,
  hashedTemplatesDeployable,
  lpShareV3BalanceStorageKeyHex,
  lpVaultV4ShareStorageKeyHex,
  multiTokenV2BalanceStorageKeyHex,
  predictBoingLpVaultV4Address,
  securedV3BalanceStorageKeyHex,
  securedV3CooldownStorageKeyHex,
  securedV3DenyStorageKeyHex,
} from '../src/hashedStorageTemplates.js';
import { bytesToHex } from '../src/hex.js';

const v = JSON.parse(
  readFileSync(new URL('./fixtures/hashed-storage-key-vectors.json', import.meta.url), 'utf8'),
);
const lc = (s: string) => s.toLowerCase();

describe('hashed storage keys match Rust (BOING_WRITE_POOL_VECTORS=1 cargo test -p boing-cli)', () => {
  it('fungible v5', () => {
    expect(lc(fungibleV5BalanceStorageKeyHex(v.ownerHex))).toBe(lc(v.fungibleV5.balanceKeyHex));
    expect(lc(fungibleV5AllowanceStorageKeyHex(v.ownerHex, v.spenderHex))).toBe(lc(v.fungibleV5.allowanceKeyHex));
  });
  it('secured v3', () => {
    expect(lc(securedV3BalanceStorageKeyHex(v.ownerHex))).toBe(lc(v.securedV3.balanceKeyHex));
    expect(lc(securedV3DenyStorageKeyHex(v.ownerHex))).toBe(lc(v.securedV3.denyKeyHex));
    expect(lc(securedV3CooldownStorageKeyHex(v.ownerHex))).toBe(lc(v.securedV3.cooldownKeyHex));
  });
  it('LP share v3, LP vault v4 and multi-token v2', () => {
    expect(lc(lpShareV3BalanceStorageKeyHex(v.ownerHex))).toBe(lc(v.lpShareV3.balanceKeyHex));
    expect(lc(lpVaultV4ShareStorageKeyHex(v.ownerHex))).toBe(lc(v.lpVaultV4.shareKeyHex));
    expect(lc(multiTokenV2BalanceStorageKeyHex(v.ownerHex, BigInt(v.itemId)))).toBe(lc(v.multiTokenV2.balanceKeyHex));
  });
  it('LP vault v4 deploy bytecode and CREATE2 address', () => {
    const p = { poolHex: v.lpVaultV4.poolHex, tokenAHex: v.ownerHex, tokenBHex: v.spenderHex };
    expect(lc(bytesToHex(boingLpVaultV4DeployBytecode(p)))).toBe(lc(v.lpVaultV4.deployBytecodeHex));
    expect(predictBoingLpVaultV4Address(v.lpVaultV4.deployerHex, p)).toBe(lc(v.lpVaultV4.create2AddressHex));
  });
});

describe('token version policy', () => {
  it('v5 uses hashed keys and its own bytecode', () => {
    expect(boingTokenBytecodeHex(5)).toBe(lc(DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX));
    expect(boingTokenBalanceStorageKeyForVersionHex(v.ownerHex, 5)).toBe(fungibleV5BalanceStorageKeyHex(v.ownerHex));
    expect(boingTokenBalanceStorageKeyForVersionHex(v.ownerHex, 4)).toBe(boingTokenBalanceStorageKeyHex(v.ownerHex));
    expect(boingTokenAllowanceStorageKeyForVersionHex(v.ownerHex, v.spenderHex, 5)).toBe(
      fungibleV5AllowanceStorageKeyHex(v.ownerHex, v.spenderHex),
    );
  });
  it('refuses retired v1 and v3', () => {
    expect(() => assertBoingTokenDeployable(1)).toThrow(/retired/);
    expect(() => assertBoingTokenDeployable(3)).toThrow(/GHSA-rc7f-6m44-f4j9/);
    expect(() => assertBoingTokenDeployable(4)).not.toThrow();
    expect(() => assertBoingTokenDeployable(5)).not.toThrow();
  });
  it('recommends v5 only once Blake3 is active', () => {
    expect(recommendedBoingTokenVersion(null, 300_000)).toBe(4);
    expect(recommendedBoingTokenVersion(260_000, 259_999)).toBe(4);
    expect(recommendedBoingTokenVersion(260_000n, 260_000n)).toBe(5);
    expect(hashedTemplatesDeployable(260_000, 260_001)).toBe(true);
    expect(hashedTemplatesDeployable(undefined, 1)).toBe(false);
  });
});
