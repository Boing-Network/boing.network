/**
 * Hashed-key templates (security review 2026-12: GHSA-rc7f-6m44-f4j9, GHSA-2774-c9f3-w5xh,
 * GHSA-93wf-cgv7-7rw6).
 *
 * Older templates key a per-account slot as `account ^ MASK`. That map covers the whole key space, so
 * a caller who picks a transfer recipient can make the credited slot land on any other slot of the
 * contract (an allowance, the admin, a pool pointer, a minter) and add to it. The templates here key
 * every per-account slot as `BLAKE3(pad32(tag) ‖ account …)`, one tag per mapping.
 *
 * They all need the Blake3 opcode (public testnet block 260,000). Before that height, keep the older
 * template and warn users; after it, deploy these. Mirrors `crates/boing-execution/src/hashed_keys.rs`
 * (see `tests/hashedStorageTemplates.test.ts` for the Rust cross-check vectors).
 */
import { blake3 } from '@noble/hashes/blake3';
import type { TransactionInput } from './bincode.js';
import { predictCreate2ContractAddress } from './create2.js';
import {
  NATIVE_LP_VAULT_V4_CREATE2_SALT_HEX,
  NATIVE_LP_VAULT_V4_INIT_TAIL_HEX,
} from './defaultHashedTemplatesBytecodeHex.js';
import { bytesToHex, hexToAccountId, hexToBytes, validateHex32 } from './hex.js';
import { BOING_POOL_PURPOSE } from './boingPool.js';

export {
  DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX,
  WRAPPED_BOING_V2_BYTECODE_HEX,
  DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX,
  DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_PINNED_DEPLOY_BYTECODE_HEX,
  NATIVE_LP_SHARE_TOKEN_V3_BYTECODE_HEX,
  NATIVE_LP_VAULT_V4_INIT_TAIL_HEX,
  NATIVE_LP_VAULT_V4_CREATE2_SALT_HEX,
  REFERENCE_MULTI_TOKEN_V2_DEPLOY_BYTECODE_HEX,
  REFERENCE_SOULBOUND_ITEMS_V2_DEPLOY_BYTECODE_HEX,
  DEFAULT_REFERENCE_NFT_V5_DEPLOY_BYTECODE_HEX,
  DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX,
} from './defaultHashedTemplatesBytecodeHex.js';

/** ASCII tag left-aligned in a zero-padded 32-byte word (`hashed_keys::tag_word`). */
export function hashedKeyTagWord(tag: string): Uint8Array {
  const b = new TextEncoder().encode(tag);
  if (b.length > 32) throw new Error('tag longer than 32 bytes');
  const w = new Uint8Array(32);
  w.set(b);
  return w;
}

/** `BLAKE3(tag_word ‖ parts[0] ‖ parts[1] …)` as 0x-hex (`hashed_keys::hashed_key`). */
export function hashedStorageKeyHex(tag: string, parts: Uint8Array[]): string {
  const pre = new Uint8Array(32 * (1 + parts.length));
  pre.set(hashedKeyTagWord(tag), 0);
  parts.forEach((p, i) => {
    if (p.length !== 32) throw new Error('hashed key parts must be 32 bytes');
    pre.set(p, 32 * (i + 1));
  });
  return bytesToHex(blake3(pre));
}

const acct = (h: string): Uint8Array => hexToAccountId(validateHex32(h));

export const REF_FUNGIBLE_V5_BALANCE_TAG = 'BOING_REF_FUNGIBLE_BAL_V5';
export const REF_FUNGIBLE_V5_ALLOWANCE_TAG = 'BOING_REF_FUNGIBLE_ALW_V5';
export const REF_SECURED_V3_BALANCE_TAG = 'BOING_REF_SECURED_BAL_V3';
export const REF_SECURED_V3_DENY_TAG = 'BOING_REF_SECURED_DENY_V3';
export const REF_SECURED_V3_COOLDOWN_TAG = 'BOING_REF_SECURED_COOLDOWN_V3';
export const LP_SHARE_V3_BALANCE_TAG = 'BOING_LP_SHARE_BAL_V3';
export const LP_VAULT_V4_SHARE_TAG = 'BOING_LP_VAULT_SHARES_V4';
export const REF_MT_V2_BALANCE_TAG = 'BOING_REFMT_BAL_V2';
export const REF_NFT_V5_OWNER_TAG = 'BOING_REFNFT_OWNER_V5';
export const REF_NFT_V5_METADATA_TAG = 'BOING_REFNFT_METADATA_V5';
export const REF_NFT_V5_APPROVED_TAG = 'BOING_REFNFT_APPROVED_V5';
export const REF_NFT_V5_FROZEN_TAG = 'BOING_REFNFT_FROZEN_V5';
export const REF_NFT_V5_OPERATOR_TAG = 'BOING_REFNFT_OPERATOR_V5';

/** Fungible v5 and wBOING v2 balance slot. */
export const fungibleV5BalanceStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(REF_FUNGIBLE_V5_BALANCE_TAG, [acct(holderHex)]);
/** Fungible v5 and wBOING v2 `allowance[owner][spender]` slot. */
export const fungibleV5AllowanceStorageKeyHex = (ownerHex: string, spenderHex: string): string =>
  hashedStorageKeyHex(REF_FUNGIBLE_V5_ALLOWANCE_TAG, [acct(ownerHex), acct(spenderHex)]);
/** Secured token v3 balance slot. */
export const securedV3BalanceStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(REF_SECURED_V3_BALANCE_TAG, [acct(holderHex)]);
/** Secured token v3 denylist slot. */
export const securedV3DenyStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(REF_SECURED_V3_DENY_TAG, [acct(holderHex)]);
/** Secured token v3 cooldown slot. */
export const securedV3CooldownStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(REF_SECURED_V3_COOLDOWN_TAG, [acct(holderHex)]);
/** LP share token v3 balance slot. */
export const lpShareV3BalanceStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(LP_SHARE_V3_BALANCE_TAG, [acct(holderHex)]);
/** LP vault v4 share slot. */
export const lpVaultV4ShareStorageKeyHex = (holderHex: string): string =>
  hashedStorageKeyHex(LP_VAULT_V4_SHARE_TAG, [acct(holderHex)]);

/** Multi-token / soulbound items v2 balance slot (`item_id` as a big-endian u64 word). */
export function multiTokenV2BalanceStorageKeyHex(accountHex: string, itemId: bigint): string {
  if (itemId < 0n || itemId > 0xffff_ffff_ffff_ffffn) throw new Error('item id must be a u64');
  const w = new Uint8Array(32);
  for (let i = 0; i < 8; i++) w[31 - i] = Number((itemId >> BigInt(8 * i)) & 0xffn);
  return hashedStorageKeyHex(REF_MT_V2_BALANCE_TAG, [acct(accountHex), w]);
}

const tokenWord = (h: string): Uint8Array => hexToBytes(validateHex32(h));

/** Reference NFT v5 owner slot of `tokenId`. */
export const referenceNftV5OwnerStorageKey = (tokenIdHex32: string): string =>
  hashedStorageKeyHex(REF_NFT_V5_OWNER_TAG, [tokenWord(tokenIdHex32)]);
/** Reference NFT v5 metadata slot of `tokenId`. */
export const referenceNftV5MetadataStorageKey = (tokenIdHex32: string): string =>
  hashedStorageKeyHex(REF_NFT_V5_METADATA_TAG, [tokenWord(tokenIdHex32)]);
/** Reference NFT v5 approval slot of `tokenId`. */
export const referenceNftV5ApprovedStorageKey = (tokenIdHex32: string): string =>
  hashedStorageKeyHex(REF_NFT_V5_APPROVED_TAG, [tokenWord(tokenIdHex32)]);
/** Reference NFT v5 per-token freeze slot of `tokenId`. */
export const referenceNftV5FrozenStorageKey = (tokenIdHex32: string): string =>
  hashedStorageKeyHex(REF_NFT_V5_FROZEN_TAG, [tokenWord(tokenIdHex32)]);
/** Reference NFT v5 operator slot of `(owner, operator)`. */
export const referenceNftV5OperatorStorageKey = (ownerHex32: string, operatorHex32: string): string =>
  hashedStorageKeyHex(REF_NFT_V5_OPERATOR_TAG, [acct(ownerHex32), acct(operatorHex32)]);

/** Same bytes as `NATIVE_LP_VAULT_V4_CREATE2_SALT`. */
export const BOING_LP_VAULT_V4_CREATE2_SALT: Uint8Array = hexToBytes(NATIVE_LP_VAULT_V4_CREATE2_SALT_HEX);

export type BoingLpVaultV4Pairing = { poolHex: string; tokenAHex: string; tokenBHex: string };

/** LP vault v4 deploy payload, same layout as v3: `0xfd ‖ 0x7f pool ‖ 0x7f token_a ‖ 0x7f token_b ‖ tail`. */
export function boingLpVaultV4DeployBytecode(p: BoingLpVaultV4Pairing): Uint8Array {
  const words = [p.poolHex, p.tokenAHex, p.tokenBHex].map((h) => hexToBytes(validateHex32(h)));
  if (words.some((b) => b.every((x) => x === 0))) throw new Error('pool and tokens must be non-zero');
  if (bytesToHex(words[1]!) === bytesToHex(words[2]!)) throw new Error('token_a and token_b must differ');
  const tail = hexToBytes(NATIVE_LP_VAULT_V4_INIT_TAIL_HEX);
  const out = new Uint8Array(1 + 3 * 33 + tail.length);
  out[0] = 0xfd;
  words.forEach((w, i) => {
    out[1 + 33 * i] = 0x7f;
    out.set(w, 2 + 33 * i);
  });
  out.set(tail, 1 + 3 * 33);
  return out;
}

/** v4 vault address for `deployerHex` (unique per deployer and pairing). */
export function predictBoingLpVaultV4Address(deployerHex: string, p: BoingLpVaultV4Pairing): string {
  return predictCreate2ContractAddress(
    validateHex32(deployerHex),
    BOING_LP_VAULT_V4_CREATE2_SALT,
    boingLpVaultV4DeployBytecode(p),
  ).toLowerCase();
}

/** CREATE2 deploy of an LP vault v4 paired at deploy time. Needs the Blake3 opcode. */
export function buildBoingLpVaultV4DeployTransaction(
  input: BoingLpVaultV4Pairing & { nonce: bigint; senderHex: string },
): { tx: TransactionInput; vaultHex: string } {
  const senderHex = validateHex32(input.senderHex);
  const sender = hexToAccountId(senderHex);
  const vaultHex = predictBoingLpVaultV4Address(senderHex, input);
  const vault = hexToAccountId(vaultHex);
  return {
    vaultHex,
    tx: {
      nonce: input.nonce,
      sender,
      payload: {
        kind: 'contractDeployWithPurpose',
        bytecode: boingLpVaultV4DeployBytecode(input),
        purposeCategory: BOING_POOL_PURPOSE,
        descriptionHash: null,
        create2Salt: BOING_LP_VAULT_V4_CREATE2_SALT,
      },
      accessList: { read: [sender, vault], write: [sender, vault] },
    },
  };
}

/**
 * `true` once the hashed templates can deploy: the chain has activated the Blake3 opcode at or below
 * `currentHeight`. Pass `boing_getNetworkInfo`'s `blake3_opcode_activation_height` (null = not scheduled).
 */
export function hashedTemplatesDeployable(
  blake3ActivationHeight: bigint | number | null | undefined,
  currentHeight: bigint | number,
): boolean {
  if (blake3ActivationHeight == null) return false;
  return BigInt(currentHeight) >= BigInt(blake3ActivationHeight);
}
