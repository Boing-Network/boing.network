import { describe, expect, it } from 'vitest';
import { buildReferenceFungibleSecuredDeployMetaTx } from '../src/canonicalDeployArtifacts.js';
import { DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX } from '../src/defaultReferenceFungibleSecuredTemplateBytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_PINNED_DEPLOY_BYTECODE_HEX } from '../src/defaultHashedTemplatesBytecodeHex.js';
import {
  buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity,
  FLAG_DENYLIST,
  FLAG_TRANSFER_UNLOCK,
  referenceFungibleSecuredConfigFromNativeTokenSecurity,
  referenceFungibleSecuredDeployBytecodeHex,
} from '../src/referenceFungibleSecuredDeployBytecode.js';

describe('referenceFungibleSecuredDeployBytecode', () => {
  it('default wizard config matches pinned secured deploy hex', () => {
    const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity({});
    const h = referenceFungibleSecuredDeployBytecodeHex(cfg).toLowerCase();
    expect(h).toBe(DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX.toLowerCase());
  });

  it('undefined input matches pinned secured deploy hex', () => {
    const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity(undefined);
    const h = referenceFungibleSecuredDeployBytecodeHex(cfg).toLowerCase();
    expect(h).toBe(DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX.toLowerCase());
  });

  it('enableBlacklist sets denylist flag and changes bytecode', () => {
    const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity({ enableBlacklist: true });
    expect(cfg.flags & FLAG_DENYLIST).toBe(FLAG_DENYLIST);
    const h = referenceFungibleSecuredDeployBytecodeHex(cfg).toLowerCase();
    expect(h).not.toBe(DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX.toLowerCase());
  });

  it('timelock requires chainHeight', () => {
    expect(() =>
      referenceFungibleSecuredConfigFromNativeTokenSecurity({
        timelock: true,
        timelockDelay: '10',
      }),
    ).toThrow(/chainHeight/);
    const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity(
      { timelock: true, timelockDelay: '10' },
      { chainHeight: 100n },
    );
    expect(cfg.transferUnlockHeight).toBe(110n);
  });

  it('timelock is refused on the v1/v2 runtime (reversed unlock check) and built on v3', () => {
    const sec = { timelock: true, timelockDelay: '10' };
    const ctx = { chainHeight: 100n };
    expect(() => buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity(sec, ctx)).toThrow(
      /needs the secured v3 runtime/,
    );
    const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity(sec, ctx);
    expect(cfg.flags & FLAG_TRANSFER_UNLOCK).toBe(FLAG_TRANSFER_UNLOCK);
    expect(() => referenceFungibleSecuredDeployBytecodeHex(cfg)).toThrow(/v3 runtime/);
    const v3 = buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity(sec, {
      ...ctx,
      securedTemplateVersion: 'v3',
    }).toLowerCase();
    expect(v3).not.toBe(
      buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity({}, { securedTemplateVersion: 'v3' }).toLowerCase(),
    );
    // The SDK's init + v3 runtime matches the Rust pinned v3 deploy for the default config.
    expect(
      buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity({}, { securedTemplateVersion: 'v3' }).toLowerCase(),
    ).toBe(DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_PINNED_DEPLOY_BYTECODE_HEX.toLowerCase());
    expect(() =>
      buildReferenceFungibleSecuredDeployMetaTx({
        assetName: 'S',
        assetSymbol: 's',
        nativeTokenSecurity: sec,
        chainContext: ctx,
      }),
    ).toThrow(/v3 runtime/);
    const tx = buildReferenceFungibleSecuredDeployMetaTx({
      assetName: 'S',
      assetSymbol: 's',
      nativeTokenSecurity: sec,
      chainContext: ctx,
      securedTemplateVersion: 'v3',
    });
    expect(tx.bytecode.toLowerCase()).toBe(v3);
  });

  it('flags other than timelock still build on the default runtime', () => {
    const h = buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity({ antiBot: true });
    expect(h).toMatch(/^0x[0-9a-f]+$/);
  });

  it('buildReferenceFungibleSecuredDeployMetaTx uses pinned hex without nativeTokenSecurity', () => {
    const a = buildReferenceFungibleSecuredDeployMetaTx({ assetName: 'S', assetSymbol: 's' });
    expect(a.bytecode.toLowerCase()).toBe(
      DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX.toLowerCase(),
    );
    expect(a.description_hash).toBeUndefined();
  });

  it('buildReferenceFungibleSecuredDeployMetaTx encodes security in bytecode when nativeTokenSecurity set', () => {
    const tx = buildReferenceFungibleSecuredDeployMetaTx({
      assetName: 'S',
      assetSymbol: 's',
      nativeTokenSecurity: { antiBot: true },
    });
    expect(tx.description_hash).toMatch(/^0x[0-9a-f]{64}$/i);
    expect(tx.bytecode.toLowerCase()).not.toBe(
      DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX.toLowerCase(),
    );
  });
});
