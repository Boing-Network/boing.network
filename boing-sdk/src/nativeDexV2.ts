/**
 * Canonical native DEX **v2**: pool factory + factory-only pair directory (security review 2026-11,
 * H4 / M2). Matches `boing_execution::native_dex_v2`; see `docs/NATIVE-DEX-FACTORY.md` § v2.
 *
 * `create_pool(token_a, token_b, directory)` CREATE2s the embedded pool **v12** at a salt derived
 * from the unordered pair, pins the fee at 30 bps, hands the fee admin to the keyless
 * {@link NATIVE_CP_NO_FEE_ADMIN_HEX} and registers the pair. Seeding stays a separate Batch step
 * with `CALLER` = tx sender: approve the predicted pool on both tokens → `create_pool` → `add_liquidity`.
 */

import type { TransactionInput } from './bincode.js';
import { encodeBoingPoolV8AddLiquidityCalldata } from './boingPool.js';
import { predictCreate2ContractAddress } from './create2.js';
import {
  DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX,
  NATIVE_CP_POOL_V12_BYTECODE_HEX,
  NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX,
} from './defaultNativeDexV2BytecodeHex.js';
import { bytesToHex, hexToBytes, validateHex32 } from './hex.js';
import { encodeReferenceApproveCalldata } from './referenceToken.js';
import { buildBatchTransaction, type BuildBatchCall } from './transactionBuilder.js';

export {
  DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX,
  NATIVE_CP_POOL_V12_BYTECODE_HEX,
  NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX,
};

/** `create_pool(token_a, token_b, directory)` selector (`0xC1`). */
export const SELECTOR_NATIVE_DEX_CREATE_POOL_V2 = 0xc1;

/** Highest swap fee a v12 pool accepts (bps). */
export const NATIVE_CP_POOL_V12_MAX_FEE_BPS = 100;

/** Swap fee every v2-factory pool is created with (bps). */
export const NATIVE_DEX_V2_POOL_FEE_BPS = 30;

const label32 = (s: string): Uint8Array => {
  const u8 = new Uint8Array(32);
  u8.set(new TextEncoder().encode(s));
  return u8;
};

/** CREATE2 salt for the v2 pool factory (`NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT`). */
export const NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT_HEX = bytesToHex(label32('BOING_NATIVEDEX_POOLFACTORY_V2'));
/** CREATE2 salt for the v2 directory (`NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT`). */
export const NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT_HEX = bytesToHex(label32('BOING_NATIVEDEX_DIRECTORY_V2'));
/** CREATE2 salt for pool v12 deployed directly (`NATIVE_CP_POOL_CREATE2_SALT_V12`). */
export const NATIVE_CP_POOL_CREATE2_SALT_V12_HEX = bytesToHex(label32('BOING_NATIVECP_C2V12'));
/** `Log3` topic0 after `create_pool` (topic1 = token_a, topic2 = token_b, data = pool). */
export const NATIVE_DEX_POOL_FACTORY_V2_TOPIC_HEX = bytesToHex(label32('BOING_NATIVE_DEX_POOL_CREATED2'));

/** Keyless fee-admin sink (`NOFEEADMIN` + zero padding + `0x01`); no key exists for it. */
export const NATIVE_CP_NO_FEE_ADMIN_HEX =
  '0x4e4f46454541444d494e00000000000000000000000000000000000000000001' as const;

const POOL_SALT_DOMAIN = label32('BOINGDEXV2POOLSALT');

/** CREATE2 salt the v2 factory uses for an unordered token pair (`token_a ^ token_b ^ domain`). */
export function nativeDexV2PoolSaltHex(tokenAHex: string, tokenBHex: string): `0x${string}` {
  const a = hexToBytes(validateHex32(tokenAHex));
  const b = hexToBytes(validateHex32(tokenBHex));
  const out = new Uint8Array(32);
  for (let i = 0; i < 32; i++) out[i] = a[i] ^ b[i] ^ POOL_SALT_DOMAIN[i];
  return bytesToHex(out) as `0x${string}`;
}

/** Canonical pool AccountId for `(token_a, token_b)` created by `factory` (order-independent). */
export function predictNativeDexV2PoolAddress(factoryHex: string, tokenAHex: string, tokenBHex: string): string {
  return predictCreate2ContractAddress(
    validateHex32(factoryHex),
    hexToBytes(nativeDexV2PoolSaltHex(tokenAHex, tokenBHex)),
    hexToBytes(NATIVE_CP_POOL_V12_BYTECODE_HEX),
  ).toLowerCase();
}

/** Keyless `PROTOCOL_TREASURY` baked into {@link NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX} as its creator. */
const KEYLESS_TREASURY_HEX = '5452454153555259000000000000000000000000000000000000000000000001';

/**
 * Pool factory v2 bytecode whose `create_pool` accepts only `creatorHex` (Rust
 * `native_dex_pool_factory_v2_bytecode_for`). {@link NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX} is the
 * build for the keyless `PROTOCOL_TREASURY`, which nobody can sign for, so a deployed factory must
 * use this with a real key (on mainnet beta: the genesis `treasury` key).
 */
export function nativeDexPoolFactoryV2BytecodeHexFor(creatorHex: string): `0x${string}` {
  const creator = validateHex32(creatorHex).slice(2).toLowerCase();
  const code = NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX.slice(2);
  const at = code.indexOf(`7f${KEYLESS_TREASURY_HEX}`);
  if (at < 0 || at % 2 !== 0 || code.indexOf(KEYLESS_TREASURY_HEX, at + 2 + 64) >= 0) {
    throw new Error('pool factory v2 bytecode: creator slot not found exactly once');
  }
  return `0x${code.slice(0, at + 2)}${creator}${code.slice(at + 2 + 64)}`;
}

/**
 * Pool factory v2 AccountId when deployed by `deployerHex` with the canonical salt. Pass
 * `creatorHex` (normally the deployer) for a usable factory; without it this predicts the
 * keyless-treasury build, which can create no pools.
 */
export function predictNativeDexPoolFactoryV2Address(deployerHex: string, creatorHex?: string): string {
  return predictCreate2ContractAddress(
    validateHex32(deployerHex),
    hexToBytes(NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT_HEX),
    hexToBytes(
      creatorHex ? nativeDexPoolFactoryV2BytecodeHexFor(creatorHex) : NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX,
    ),
  ).toLowerCase();
}

/** `create_pool(token_a, token_b, directory)` calldata (128 bytes). */
export function encodeNativeDexCreatePoolV2Calldata(tokenAHex: string, tokenBHex: string, directoryHex: string): Uint8Array {
  const out = new Uint8Array(128);
  out[31] = SELECTOR_NATIVE_DEX_CREATE_POOL_V2;
  out.set(hexToBytes(validateHex32(tokenAHex)), 32);
  out.set(hexToBytes(validateHex32(tokenBHex)), 64);
  out.set(hexToBytes(validateHex32(directoryHex)), 96);
  return out;
}

export type CreatePoolV2BatchInput = {
  senderHex: string;
  factoryHex: string;
  directoryHex: string;
  tokenAHex: string;
  tokenBHex: string;
  amountA: bigint;
  amountB: bigint;
  minLp?: bigint;
  /** Optional wrap step: contract + calldata + native value (e.g. wBOING.deposit). */
  wrap?: { contractHex: string; calldata: Uint8Array; value: bigint } | null;
  nonce?: bigint;
};

/** One-approval Batch calls: optional wrap → approve A/B to the predicted pool → create_pool → add_liquidity. */
export function buildCreatePoolV2BatchCalls(input: CreatePoolV2BatchInput): { poolHex: string; calls: BuildBatchCall[] } {
  const factory = validateHex32(input.factoryHex).toLowerCase();
  const directory = validateHex32(input.directoryHex).toLowerCase();
  const tokenA = validateHex32(input.tokenAHex).toLowerCase();
  const tokenB = validateHex32(input.tokenBHex).toLowerCase();
  if (tokenA === tokenB) throw new Error('token_a and token_b must differ');
  const poolHex = predictNativeDexV2PoolAddress(factory, tokenA, tokenB);
  const calls: BuildBatchCall[] = [];
  if (input.wrap) {
    calls.push({
      kind: 'contractCallWithValue',
      contractHex: validateHex32(input.wrap.contractHex).toLowerCase(),
      calldata: input.wrap.calldata,
      value: input.wrap.value,
    });
  }
  calls.push(
    { kind: 'contractCall', contractHex: tokenA, calldata: encodeReferenceApproveCalldata(poolHex, input.amountA) },
    { kind: 'contractCall', contractHex: tokenB, calldata: encodeReferenceApproveCalldata(poolHex, input.amountB) },
    { kind: 'contractCall', contractHex: factory, calldata: encodeNativeDexCreatePoolV2Calldata(tokenA, tokenB, directory) },
    {
      kind: 'contractCall',
      contractHex: poolHex,
      calldata: encodeBoingPoolV8AddLiquidityCalldata(input.amountA, input.amountB, input.minLp ?? 1n, 0n),
    },
  );
  return { poolHex, calls };
}

/** Full Batch transaction input for Express / signSimulateSubmit. */
export function buildCreatePoolV2BatchTransaction(input: CreatePoolV2BatchInput): { poolHex: string; tx: TransactionInput } {
  const { poolHex, calls } = buildCreatePoolV2BatchCalls(input);
  const ids = [input.senderHex, input.factoryHex, input.directoryHex, input.tokenAHex, input.tokenBHex, poolHex, input.wrap?.contractHex || null]
    .filter(Boolean)
    .map((h) => validateHex32(h as string).toLowerCase())
    .filter((v, i, a) => a.indexOf(v) === i);
  const tx = buildBatchTransaction({
    nonce: input.nonce ?? 0n,
    senderHex: input.senderHex,
    calls,
    accessList: { read: ids, write: ids },
  });
  return { poolHex, tx };
}
