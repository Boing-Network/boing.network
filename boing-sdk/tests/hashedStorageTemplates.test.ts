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
import {
  referenceNftV5ApprovedStorageKey,
  referenceNftV5FrozenStorageKey,
  referenceNftV5MetadataStorageKey,
  referenceNftV5OperatorStorageKey,
  referenceNftV5OwnerStorageKey,
} from '../src/hashedStorageTemplates.js';
import {
  DEFAULT_REFERENCE_NFT_V4_RUNTIME_BYTECODE_HEX,
  buildReferenceNftV5DeployMetaTx,
  referenceNftV4LayoutOfBytecode,
} from '../src/referenceNftV4.js';
import { DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX } from '../src/defaultHashedTemplatesBytecodeHex.js';
import {
  CANONICAL_BOING_TESTNET_INTERFACE_REGISTRY_V2_HEX,
  DEFAULT_INTERFACE_REGISTRY_V2_BYTECODE_HEX,
  interfaceRegistryClaimerStorageKeyHex,
  interfaceRegistryFieldStorageKeyHex,
  interfaceRegistryLayoutOfBytecode,
  predictInterfaceRegistryV2Create2Address,
} from '../src/interfaceRegistry.js';
import { DEFAULT_INTERFACE_REGISTRY_BYTECODE_HEX } from '../src/defaultInterfaceRegistryBytecodeHex.js';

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

describe('interface registry v2', () => {
  const r = v.interfaceRegistryV2;
  it('keys match Rust', () => {
    expect(lc(interfaceRegistryClaimerStorageKeyHex(v.ownerHex, 'v2'))).toBe(lc(r.claimerKeyHex));
    expect(lc(interfaceRegistryFieldStorageKeyHex(v.ownerHex, 0, 'v2'))).toBe(lc(r.hashFieldKeyHex));
    expect(lc(interfaceRegistryFieldStorageKeyHex(v.ownerHex, 8, 'v2'))).toBe(lc(r.publisherFieldKeyHex));
    expect(interfaceRegistryClaimerStorageKeyHex(v.ownerHex)).not.toBe(interfaceRegistryClaimerStorageKeyHex(v.ownerHex, 'v2'));
  });
  it('canonical v2 address and layout detection', () => {
    expect(lc(predictInterfaceRegistryV2Create2Address(r.canonicalDeployerHex))).toBe(lc(r.canonicalAddressHex));
    expect(lc(CANONICAL_BOING_TESTNET_INTERFACE_REGISTRY_V2_HEX)).toBe(lc(r.canonicalAddressHex));
    expect(interfaceRegistryLayoutOfBytecode(DEFAULT_INTERFACE_REGISTRY_V2_BYTECODE_HEX)).toBe('v2');
    expect(interfaceRegistryLayoutOfBytecode(DEFAULT_INTERFACE_REGISTRY_BYTECODE_HEX)).toBe('v1');
    expect(interfaceRegistryLayoutOfBytecode('0x00')).toBe(null);
  });
});

describe('builder attestation registry v2', () => {
  it('deploys v2 bytecode with the v2 salt', async () => {
    const m = await import('../src/builderAttestationRegistry.js');
    const tx = m.buildBuilderAttestationRegistryV2DeployMetaTx();
    const j = JSON.stringify(tx).toLowerCase();
    expect(j).toContain(m.BUILDER_ATTESTATION_REGISTRY_CREATE2_SALT_V2_HEX.slice(2).toLowerCase());
    expect(j).toContain(m.DEFAULT_BUILDER_ATTESTATION_REGISTRY_V2_BYTECODE_HEX.slice(2, 200).toLowerCase());
  });
});

describe('reference NFT v5', () => {
  it('keys match Rust', () => {
    const t = v.nftV5.tokenIdHex;
    expect(lc(referenceNftV5OwnerStorageKey(t))).toBe(lc(v.nftV5.ownerKeyHex));
    expect(lc(referenceNftV5MetadataStorageKey(t))).toBe(lc(v.nftV5.metadataKeyHex));
    expect(lc(referenceNftV5ApprovedStorageKey(t))).toBe(lc(v.nftV5.approvedKeyHex));
    expect(lc(referenceNftV5FrozenStorageKey(t))).toBe(lc(v.nftV5.frozenKeyHex));
    expect(lc(referenceNftV5OperatorStorageKey(v.ownerHex, v.spenderHex))).toBe(lc(v.nftV5.operatorKeyHex));
  });
  it('tells v4 and v5 code apart and deploys v5', () => {
    expect(referenceNftV4LayoutOfBytecode(DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX)).toBe(5);
    expect(referenceNftV4LayoutOfBytecode(DEFAULT_REFERENCE_NFT_V4_RUNTIME_BYTECODE_HEX)).toBe(4);
    expect(referenceNftV4LayoutOfBytecode('0x00')).toBe(null);
    const tx = buildReferenceNftV5DeployMetaTx({ name: 'Test', symbol: 'TST' });
    expect(JSON.stringify(tx)).toContain('nft');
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
