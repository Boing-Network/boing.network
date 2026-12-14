/**
 * Build **`0xFD` + init** deploy payloads for the secured reference fungible, matching
 * `boing_execution::reference_fungible_secured_deploy_bytecode` / init layout.
 *
 * Runtime bytes are pinned from `defaultReferenceFungibleSecuredRuntimeBytecodeHex.ts`
 * (regenerated with `embed-reference-fungible-secured-template-hex.mjs`).
 */

import { DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX } from './defaultHashedTemplatesBytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_SECURED_RUNTIME_BYTECODE_HEX } from './defaultReferenceFungibleSecuredRuntimeBytecodeHex.js';
import { bytesToHex, hexToBytes } from './hex.js';
import {
  normalizeNativeTokenSecurity,
  type NativeTokenSecurityFeaturesInput,
} from './nativeTokenSecurity.js';

const CONTRACT_DEPLOY_INIT_CODE_MARKER = 0xfd;

const Op = {
  Stop: 0x00,
  Add: 0x01,
  Lt: 0x10,
  Eq: 0x14,
  IsZero: 0x15,
  Caller: 0x33,
  BlockHeight: 0x40,
  MLoad: 0x51,
  MStore: 0x52,
  SLoad: 0x54,
  SStore: 0x55,
  JumpI: 0x57,
  Push32: 0x7f,
  Return: 0xf3,
} as const;

/** Mirrors `reference_fungible_secured` flag words (u32). */
export const FLAG_DENYLIST = 0x01;
export const FLAG_MAX_TX = 0x02;
export const FLAG_MAX_WALLET = 0x04;
export const FLAG_ANTI_BOT = 0x08;
export const FLAG_COOLDOWN = 0x10;
export const FLAG_NO_MINT = 0x20;
export const FLAG_TRANSFER_UNLOCK = 0x40;

export type ReferenceFungibleSecuredConfigBytes = {
  flags: number;
  maxTx: bigint;
  maxWallet: bigint;
  antiBotExtraBlocks: bigint;
  antiBotMaxAmount: bigint;
  cooldownSecs: bigint;
  transferUnlockHeight: bigint;
  initialPaused: boolean;
};

const U128_MAX = (1n << 128n) - 1n;
const U64_MAX = (1n << 64n) - 1n;
const DEFAULT_ANTI_BOT_EXTRA_BLOCKS = 100n;

function keyLastByte(b: number): Uint8Array {
  const k = new Uint8Array(32);
  k[31] = b & 0xff;
  return k;
}

function wordZero(): Uint8Array {
  return new Uint8Array(32);
}

function wordOne(): Uint8Array {
  const w = new Uint8Array(32);
  w[31] = 1;
  return w;
}

function wordU32(n: number): Uint8Array {
  const w = new Uint8Array(32);
  new DataView(w.buffer).setUint32(28, n >>> 0, false);
  return w;
}

function wordU64(n: bigint): Uint8Array {
  const w = new Uint8Array(32);
  const v = n <= U64_MAX ? n : U64_MAX;
  new DataView(w.buffer).setBigUint64(24, v, false);
  return w;
}

function amountWord(amount: bigint): Uint8Array {
  const w = new Uint8Array(32);
  let v = amount <= U128_MAX ? amount : U128_MAX;
  for (let i = 31; i >= 16; i--) {
    w[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return w;
}

function push32(w: Uint8Array): Uint8Array {
  const out = new Uint8Array(33);
  out[0] = Op.Push32;
  out.set(w, 1);
  return out;
}

function u8(b: number): Uint8Array {
  return new Uint8Array([b & 0xff]);
}

function concatBytes(...parts: Uint8Array[]): Uint8Array {
  const n = parts.reduce((a, p) => a + p.length, 0);
  const out = new Uint8Array(n);
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

function emitRuntimeToMemory(runtime: Uint8Array): Uint8Array {
  const padLen = (Math.ceil(runtime.length / 32) | 0) * 32;
  const rt = new Uint8Array(padLen);
  rt.set(runtime, 0);
  const chunks: Uint8Array[] = [];
  for (let off = 0; off < padLen; off += 32) {
    chunks.push(push32(rt.subarray(off, off + 32)));
    chunks.push(push32(wordU64(BigInt(off))));
    chunks.push(u8(Op.MStore));
  }
  return concatBytes(...chunks);
}

/**
 * Init bytecode only (no `0xFD` prefix), matching `reference_fungible_secured_init_bytecode`.
 */
export function referenceFungibleSecuredInitBytecode(
  config: ReferenceFungibleSecuredConfigBytes,
  runtime: Uint8Array,
): Uint8Array {
  const refSecAdminKey = keyLastByte(0xc1);
  const refSecAntiBotEndKey = keyLastByte(0xc7);
  const refSecFlagsKey = keyLastByte(0xc3);
  const refSecMaxTxKey = keyLastByte(0xc4);
  const refSecMaxWalletKey = keyLastByte(0xc5);
  const refSecAntiBotMaxKey = keyLastByte(0xc8);
  const refSecCooldownSecsKey = keyLastByte(0xc9);
  const refSecXferUnlockKey = keyLastByte(0xca);
  const refSecPausedKey = keyLastByte(0xc6);

  const parts: Uint8Array[] = [
    u8(Op.Caller),
    push32(refSecAdminKey),
    u8(Op.SStore),
    u8(Op.BlockHeight),
    push32(wordU64(config.antiBotExtraBlocks)),
    u8(Op.Add),
    push32(refSecAntiBotEndKey),
    u8(Op.SStore),
    push32(wordU32(config.flags >>> 0)),
    push32(refSecFlagsKey),
    u8(Op.SStore),
    push32(amountWord(config.maxTx)),
    push32(refSecMaxTxKey),
    u8(Op.SStore),
    push32(amountWord(config.maxWallet)),
    push32(refSecMaxWalletKey),
    u8(Op.SStore),
    push32(amountWord(config.antiBotMaxAmount)),
    push32(refSecAntiBotMaxKey),
    u8(Op.SStore),
    push32(wordU64(config.cooldownSecs)),
    push32(refSecCooldownSecsKey),
    u8(Op.SStore),
    push32(wordU64(config.transferUnlockHeight)),
    push32(refSecXferUnlockKey),
    u8(Op.SStore),
    push32(config.initialPaused ? wordOne() : wordZero()),
    push32(refSecPausedKey),
    u8(Op.SStore),
    emitRuntimeToMemory(runtime),
    push32(wordU64(BigInt(runtime.length))),
    push32(wordZero()),
    u8(Op.Return),
    u8(Op.Stop),
  ];
  return concatBytes(...parts);
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

/**
 * Full deploy: `0xFD || init` (init `RETURN`s runtime).
 *
 * Throws when `config` sets {@link FLAG_TRANSFER_UNLOCK} with any runtime other than secured v3:
 * v1/v2 apply the unlock check the wrong way round (transfers pass only *before* the height and
 * are refused from it on), so they must not be deployed with a transfer unlock.
 */
export function referenceFungibleSecuredDeployBytecode(
  config: ReferenceFungibleSecuredConfigBytes,
  runtime?: Uint8Array,
): Uint8Array {
  const rt =
    runtime ??
    hexToBytes(DEFAULT_REFERENCE_FUNGIBLE_SECURED_RUNTIME_BYTECODE_HEX);
  if (
    (config.flags & FLAG_TRANSFER_UNLOCK) !== 0 &&
    !sameBytes(rt, hexToBytes(DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX))
  ) {
    throw new Error(
      'secured token: a transfer unlock (timelock) needs the secured v3 runtime; v1/v2 refuse transfers from the unlock height on. ' +
        'Use securedTemplateVersion: "v3" once the chain has activated Blake3 (see hashedTemplatesDeployable).',
    );
  }
  const init = referenceFungibleSecuredInitBytecode(config, rt);
  return concatBytes(u8(CONTRACT_DEPLOY_INIT_CODE_MARKER), init);
}

export function referenceFungibleSecuredDeployBytecodeHex(
  config: ReferenceFungibleSecuredConfigBytes,
  runtime?: Uint8Array,
): `0x${string}` {
  return bytesToHex(referenceFungibleSecuredDeployBytecode(config, runtime)) as `0x${string}`;
}

export type SecuredWizardBuildContext = {
  /**
   * Current height from `boing_chainHeight` — **required** when `timelock` is enabled in
   * `nativeTokenSecurity` so `transfer_unlock_height` can be set (`FLAG_TRANSFER_UNLOCK`).
   */
  chainHeight?: bigint;
  /**
   * Total supply (base units) planned for the initial `mint_first`, used with `maxWalletPercentage`
   * / anti-whale percentage to derive `max_wallet`.
   */
  mintFirstTotalSupplyWei?: bigint;
  /**
   * Runtime to deploy. Default `'v2'`. `'v3'` (hashed storage keys, correct transfer unlock) needs
   * the Blake3 opcode active on the chain: check `hashedTemplatesDeployable`. `timelock` is refused
   * on v2.
   */
  securedTemplateVersion?: 'v2' | 'v3';
};

function parseDecimalU128(label: string, s: string): bigint {
  const t = s.trim();
  if (!t) return 0n;
  if (!/^[0-9]+$/.test(t)) {
    throw new Error(`${label}: expected non-negative decimal integer, got ${JSON.stringify(s)}`);
  }
  const v = BigInt(t);
  if (v > U128_MAX) {
    throw new Error(`${label}: value exceeds uint128`);
  }
  return v;
}

function parseDecimalU64(label: string, s: string): bigint {
  const t = s.trim();
  if (!t) return 0n;
  if (!/^[0-9]+$/.test(t)) {
    throw new Error(`${label}: expected non-negative decimal integer, got ${JSON.stringify(s)}`);
  }
  const v = BigInt(t);
  if (v > U64_MAX) {
    throw new Error(`${label}: value exceeds uint64`);
  }
  return v;
}

/**
 * Map wizard / `boing.native_token_security.v1` fields to secured init storage (on-chain enforcement).
 *
 * - **renounceOwnership**: not applied at deploy (admin is deployer); use admin `0x05` after deploy.
 * - **timelock**: maps to transfer-unlock **block height** = `chainHeight + timelockDelay` (both decimals).
 */
export function referenceFungibleSecuredConfigFromNativeTokenSecurity(
  input: NativeTokenSecurityFeaturesInput | undefined,
  ctx: SecuredWizardBuildContext = {},
): ReferenceFungibleSecuredConfigBytes {
  const n = normalizeNativeTokenSecurity(input);
  let flags = 0;
  let maxTx = 0n;
  let maxWallet = 0n;
  let antiBotExtraBlocks = 0n;
  let antiBotMaxAmount = 0n;
  let cooldownSecs = 0n;
  let transferUnlockHeight = 0n;
  let initialPaused = false;

  if (n.enableBlacklist || n.enableFreezing) {
    flags |= FLAG_DENYLIST;
  }
  if (n.renounceMint) {
    flags |= FLAG_NO_MINT;
  }
  if (n.pauseFunction) {
    initialPaused = true;
  }

  const maxTxV = parseDecimalU128('maxTxAmount', n.maxTxAmount);
  if (maxTxV > 0n) {
    flags |= FLAG_MAX_TX;
    maxTx = maxTxV;
  }

  const wantWalletCap = n.maxWallet || n.antiWhale;
  const pctRaw = n.maxWalletPercentage.trim();
  const supply = ctx.mintFirstTotalSupplyWei;

  if (wantWalletCap) {
    flags |= FLAG_MAX_WALLET;
    if (pctRaw && supply !== undefined && supply > 0n) {
      const pct = parseDecimalU128('maxWalletPercentage', pctRaw);
      if (pct > 100n) {
        throw new Error('maxWalletPercentage: must be 0–100');
      }
      maxWallet = (supply * pct) / 100n;
    } else if (maxTxV > 0n) {
      maxWallet = maxTxV;
    } else {
      throw new Error(
        'maxWallet / antiWhale: set maxWalletPercentage and mintFirstTotalSupplyWei on the deploy builder, or set maxTxAmount to use as the per-wallet cap',
      );
    }
  }

  if (n.antiBot) {
    flags |= FLAG_ANTI_BOT;
    antiBotExtraBlocks = DEFAULT_ANTI_BOT_EXTRA_BLOCKS;
    antiBotMaxAmount = maxTxV > 0n ? maxTxV : U128_MAX;
  }

  const cd = parseDecimalU64('cooldownPeriod', n.cooldownPeriod);
  if (cd > 0n) {
    flags |= FLAG_COOLDOWN;
    cooldownSecs = cd;
  }

  if (n.timelock) {
    const delay = parseDecimalU64('timelockDelay', n.timelockDelay);
    if (ctx.chainHeight === undefined) {
      throw new Error(
        'nativeTokenSecurity.timelock: pass chainContext.chainHeight (from boing_chainHeight) so transfer unlock height can be set on-chain',
      );
    }
    flags |= FLAG_TRANSFER_UNLOCK;
    transferUnlockHeight = ctx.chainHeight + delay;
    if (transferUnlockHeight > U64_MAX) {
      transferUnlockHeight = U64_MAX;
    }
  }

  return {
    flags,
    maxTx,
    maxWallet,
    antiBotExtraBlocks,
    antiBotMaxAmount,
    cooldownSecs,
    transferUnlockHeight,
    initialPaused,
  };
}

export function buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity(
  input: NativeTokenSecurityFeaturesInput | undefined,
  ctx: SecuredWizardBuildContext = {},
): `0x${string}` {
  const cfg = referenceFungibleSecuredConfigFromNativeTokenSecurity(input, ctx);
  const runtime =
    ctx.securedTemplateVersion === 'v3'
      ? hexToBytes(DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX)
      : undefined;
  return referenceFungibleSecuredDeployBytecodeHex(cfg, runtime);
}
