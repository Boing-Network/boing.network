/**
 * First-class reference fungible token helpers -- the TypeScript twin of the `boing token` CLI
 * (`crates/boing-cli/src/token.rs`). Transactions are byte-identical to the CLI for the same
 * signer, nonce and arguments (cross-checked in `tests/boingToken.test.ts` against CLI `--dry-run`
 * vectors): Boing VM template bytecode, bincode `SignedTransaction`, Ed25519, nonce-derived token
 * address, access list = Rust `Transaction::suggested_parallel_access_list()`.
 *
 * See `docs/BOING-REFERENCE-TOKEN.md`. The template allows exactly one `mint_first` (fixed supply).
 * New deploys use template **v4** (v2 layout; every rejected call fails the transaction instead of
 * reporting success with nothing moved), or **v5** once Blake3 is active.
 *
 * Deploys of v2, v4 and v5 wrap the runtime in a `0xFD` init that makes the **deployer the admin inside
 * the deploy transaction** and, with an initial supply, mints it in that same transaction (audit
 * 2026-12-13, M1). v2/v4 runtimes make the first caller admin, and v5 has no admin without the init,
 * so a deploy followed by a separate `mint_first` could be front-run by anyone calling the
 * predictable token address first.
 */

import type { BoingClient } from './client.js';
import type { TransactionInput } from './bincode.js';
import { transactionIdFromSignedTransactionHex } from './bincode.js';
import { predictNonceDerivedContractAddress } from './create2.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX } from './defaultReferenceFungibleTemplateBytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V2_BYTECODE_HEX } from './defaultReferenceFungibleTemplateV2BytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V3_BYTECODE_HEX } from './defaultReferenceFungibleTemplateV3BytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX } from './defaultNativeDexV2BytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX } from './defaultHashedTemplatesBytecodeHex.js';
import { fungibleV5AllowanceStorageKeyHex, fungibleV5BalanceStorageKeyHex } from './hashedStorageTemplates.js';
import { blake3 } from '@noble/hashes/blake3';
import { bytesToHex, hexToAccountId, hexToBytes, validateHex32 } from './hex.js';
import {
  encodeReferenceApproveCalldata,
  encodeReferenceMintFirstCalldata,
  encodeReferenceTransferCalldata,
} from './referenceToken.js';
import {
  fetchNextNonce,
  senderHexFromSecretKey,
  signTransactionInputForClient,
  type Ed25519SecretKey32,
} from './transactionBuilder.js';
import { submitSignedTransactionIdempotent } from './submitIdempotent.js';

/** QA purpose category for fungible deploys (same as CLI `TOKEN_PURPOSE`). */
export const BOING_TOKEN_PURPOSE = 'token';
/** `TransactionPayload::MAX_ASSET_NAME_LEN` (UTF-8 bytes). */
export const BOING_TOKEN_MAX_NAME_BYTES = 256;
/** `TransactionPayload::MAX_ASSET_SYMBOL_LEN` (UTF-8 bytes). */
export const BOING_TOKEN_MAX_SYMBOL_BYTES = 32;

/** `REF_FUNGIBLE_BALANCE_XOR`: ASCII `BOING_REFFUNGIBLE_BAL1` zero-padded to 32 bytes. */
export const REFERENCE_FUNGIBLE_BALANCE_XOR: Uint8Array = (() => {
  const out = new Uint8Array(32);
  out.set(new TextEncoder().encode('BOING_REFFUNGIBLE_BAL1'));
  return out;
})();

/**
 * Template version:
 * - `5`: v4 semantics with hashed balance and allowance keys (security review 2026-12, GHSA-rc7f-6m44-f4j9).
 *   Needs the Blake3 opcode (public testnet block 260,000). Use it as soon as the chain allows.
 * - `4` (default until Blake3 is active): v2 that faults on every rejected call. Its balance slot is
 *   `holder ^ MASK`, so a transfer to a crafted recipient can add to someone's allowance. Same for `2`.
 * - `3`: retired. Blake3 allowance keys but XOR balance keys, so the same forgery works once Blake3 is
 *   live, and it needs Blake3 anyway. Deploy v5 instead.
 * - `1`: retired (self-transfer mint bug).
 * `bytecode` helpers accept every version for forensics; deploy builders refuse 1 and 3.
 */
export type BoingTokenVersion = 1 | 2 | 3 | 4 | 5;
export const BOING_TOKEN_DEFAULT_VERSION: BoingTokenVersion = 4;

/**
 * The version to deploy on a chain: `5` once the Blake3 opcode is active at `currentHeight`, else `4`.
 * Pass `boing_getNetworkInfo`'s `blake3_opcode_activation_height` (null = not scheduled).
 */
export function recommendedBoingTokenVersion(
  blake3ActivationHeight: bigint | number | null | undefined,
  currentHeight: bigint | number,
): BoingTokenVersion {
  return blake3ActivationHeight != null && BigInt(currentHeight) >= BigInt(blake3ActivationHeight) ? 5 : 4;
}

/** Refuse retired versions (v1 mint bug, v3 balance-key collision) for new deploys. */
export function assertBoingTokenDeployable(version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION): void {
  if (version === 1) {
    throw new Error(
      'token template v1 is retired (known self-transfer mint bug); deploy with version 5 (after Blake3 activation) or 4',
    );
  }
  if (version === 3) {
    throw new Error(
      'token template v3 is retired (XOR balance keys can forge allowances, GHSA-rc7f-6m44-f4j9); deploy with version 5',
    );
  }
}

/** `REF_FUNGIBLE_ALLOWANCE_XOR`: ASCII `BOING_REFFUNGIBLE_ALW2` zero-padded to 32 bytes. */
export const REFERENCE_FUNGIBLE_ALLOWANCE_XOR: Uint8Array = (() => {
  const out = new Uint8Array(32);
  out.set(new TextEncoder().encode('BOING_REFFUNGIBLE_ALW2'));
  return out;
})();

/** Domain ASCII `BOING_REF_FUNGIBLE_ALLOWANCE_V3` left-aligned, zero-padded to 32. */
export const REFERENCE_FUNGIBLE_ALLOWANCE_V3_DOMAIN_WORD: Uint8Array = (() => {
  const out = new Uint8Array(32);
  out.set(new TextEncoder().encode('BOING_REF_FUNGIBLE_ALLOWANCE_V3'));
  return out;
})();

/** v2 storage key of `allowance[owner][spender]`: `(owner[0..16] ‖ spender[0..16]) ^ ALLOWANCE_XOR`. */
export function boingTokenAllowanceStorageKeyHex(ownerHex: string, spenderHex: string): string {
  const o = hexToAccountId(validateHex32(ownerHex));
  const s = hexToAccountId(validateHex32(spenderHex));
  const k = new Uint8Array(32);
  k.set(o.subarray(0, 16), 0);
  k.set(s.subarray(0, 16), 16);
  for (let i = 0; i < 32; i++) k[i] = k[i]! ^ REFERENCE_FUNGIBLE_ALLOWANCE_XOR[i]!;
  return bytesToHex(k);
}

/** v3 allowance key: BLAKE3(pad32(domain) ‖ owner ‖ spender). Needs `@noble/hashes/blake3`. */
export function boingTokenAllowanceStorageKeyV3Hex(ownerHex: string, spenderHex: string): string {
  const o = hexToAccountId(validateHex32(ownerHex));
  const s = hexToAccountId(validateHex32(spenderHex));
  const pre = new Uint8Array(96);
  pre.set(REFERENCE_FUNGIBLE_ALLOWANCE_V3_DOMAIN_WORD, 0);
  pre.set(o, 32);
  pre.set(s, 64);
  return bytesToHex(blake3(pre));
}

/** Reference fungible template bytecode hex (what `boing token bytecode --version vN` prints). */
export function boingTokenBytecodeHex(version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION): `0x${string}` {
  const src =
    version === 1
      ? DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX
      : version === 3
        ? DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V3_BYTECODE_HEX
        : version === 4
          ? DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX
          : version === 5
            ? DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX
            : DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V2_BYTECODE_HEX;
  const h = src.trim().toLowerCase();
  return (h.startsWith('0x') ? h : `0x${h}`) as `0x${string}`;
}

/** `boing_getContractStorage` key for `holder`'s balance (`holder ^ REF_FUNGIBLE_BALANCE_XOR`). */
export function boingTokenBalanceStorageKeyHex(holderHex: string): string {
  const h = hexToAccountId(validateHex32(holderHex));
  const k = new Uint8Array(32);
  for (let i = 0; i < 32; i++) k[i] = h[i]! ^ REFERENCE_FUNGIBLE_BALANCE_XOR[i]!;
  return bytesToHex(k);
}

/** Balance slot for the token's template version (v5 hashes it; v1 to v4 use `holder ^ MASK`). */
export function boingTokenBalanceStorageKeyForVersionHex(
  holderHex: string,
  version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION,
): string {
  return version === 5 ? fungibleV5BalanceStorageKeyHex(holderHex) : boingTokenBalanceStorageKeyHex(holderHex);
}

/** Decode a 32-byte big-endian storage word to a balance (throws if it exceeds u128). */
export function decodeBoingTokenBalanceWord(wordHex: string): bigint {
  const b = hexToBytes(wordHex.trim().startsWith('0x') ? wordHex.trim() : `0x${wordHex.trim()}`);
  if (b.length !== 32) throw new Error(`storage word must be 32 bytes, got ${b.length}`);
  if (b.subarray(0, 16).some((x) => x !== 0)) throw new Error('balance exceeds u128');
  let v = 0n;
  for (let i = 16; i < 32; i++) v = (v << 8n) | BigInt(b[i]!);
  return v;
}

// Boing VM opcodes used by the deploy init (crates/boing-execution/src/bytecode.rs).
const OP_PUSH32 = 0x7f;
const OP_MLOAD = 0x51;
const OP_MSTORE = 0x52;
const OP_SSTORE = 0x55;
const OP_JUMP = 0x56;
const OP_JUMPI = 0x57;
const OP_ISZERO = 0x15;
const OP_XOR = 0x18;
const OP_BLAKE3 = 0x20;
const OP_CALLER = 0x33;
const OP_RETURN = 0xf3;
/** Init scratch (same words as the Rust template: M_TO, M_AMT, M_HASH). */
const INIT_M_TO = 544n;
const INIT_M_AMT = 576n;
const INIT_M_HASH = 1024n;
/** Admin slot `0x…f0` and mint-once slot `0x…f1` (v1/v2/v4/v5). */
const REFERENCE_FUNGIBLE_ADMIN_SLOT = (() => {
  const w = new Uint8Array(32);
  w[31] = 0xf0;
  return w;
})();
const REFERENCE_FUNGIBLE_MINT_ONCE_SLOT = (() => {
  const w = new Uint8Array(32);
  w[31] = 0xf1;
  return w;
})();
const FUNGIBLE_V5_BALANCE_TAG_WORD = (() => {
  const w = new Uint8Array(32);
  w.set(new TextEncoder().encode('BOING_REF_FUNGIBLE_BAL_V5'));
  return w;
})();
/** `PUSH32 mint_to ‖ PUSH32 amount`: bytes of the init before its fixed tail (`REF_FUNGIBLE_DEPLOY_INIT_PREFIX_LEN`). */
export const BOING_TOKEN_DEPLOY_INIT_PREFIX_LEN = 66;

function wordOf(n: bigint): Uint8Array {
  const w = new Uint8Array(32);
  let v = n;
  for (let i = 31; i >= 0 && v > 0n; i--) {
    w[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return w;
}

export interface BoingTokenDeployBytecodeInput {
  version?: BoingTokenVersion;
  /** Initial supply minted inside the deploy (default 0: admin only, mint later with `mint_first`). */
  initialSupply?: bigint;
  /** Recipient of the initial supply (required when `initialSupply > 0`). */
  mintToHex?: string | null;
}

/**
 * Deploy payload, byte-identical to Rust `reference_fungible_deploy_bytecode` (CLI `boing token deploy`).
 *
 * v2, v4 and v5: `0xFD ‖ PUSH32 mint_to ‖ PUSH32 amount ‖ tail`. The init (CALLER = deployer) stores
 * admin = deployer, and with `amount > 0` credits `balance[mint_to]` and marks `mint_first` as used;
 * then it returns the unchanged runtime ({@link boingTokenBytecodeHex}). Nobody else can become admin or
 * mint, whatever they send after the deploy. Retired v1/v3 return the raw runtime (forensics only).
 */
export function boingTokenDeployBytecodeHex(input: BoingTokenDeployBytecodeInput = {}): `0x${string}` {
  const version = input.version ?? BOING_TOKEN_DEFAULT_VERSION;
  const runtimeHex = boingTokenBytecodeHex(version);
  if (version !== 2 && version !== 4 && version !== 5) return runtimeHex;
  const amount = input.initialSupply ?? 0n;
  checkU128(amount, 'initialSupply');
  let to: Uint8Array = new Uint8Array(32);
  if (amount > 0n) {
    if (!input.mintToHex) throw new Error('mintToHex is required with an initial supply');
    to = hexToAccountId(validateHex32(input.mintToHex));
    if (to.every((b) => b === 0)) throw new Error('mintToHex must not be the zero account');
  }
  const runtime = hexToBytes(runtimeHex);
  const hashed = version === 5;
  const c: number[] = [];
  const push = (w: Uint8Array) => {
    c.push(OP_PUSH32, ...w);
  };
  const pushU = (n: bigint) => push(wordOf(n));
  const mstore = (off: bigint) => {
    pushU(off);
    c.push(OP_MSTORE);
  };
  const mload = (off: bigint) => {
    pushU(off);
    c.push(OP_MLOAD);
  };
  const fixups: { at: number; label: 'fail' | 'copy' }[] = [];
  const jumpTo = (label: 'fail' | 'copy', op: number) => {
    fixups.push({ at: c.length, label });
    pushU(0n);
    c.push(op);
  };
  push(to);
  push(wordOf(amount));
  mstore(INIT_M_AMT);
  mstore(INIT_M_TO);
  c.push(OP_CALLER);
  push(REFERENCE_FUNGIBLE_ADMIN_SLOT);
  c.push(OP_SSTORE);
  mload(INIT_M_AMT);
  c.push(OP_ISZERO);
  jumpTo('copy', OP_JUMPI);
  mload(INIT_M_TO);
  c.push(OP_ISZERO);
  jumpTo('fail', OP_JUMPI);
  mload(INIT_M_AMT);
  mload(INIT_M_TO);
  if (hashed) {
    // emit_hashed_key(tag, 1, M_HASH): mem[M_HASH+32] = holder; mem[M_HASH] = tag; BLAKE3(64 bytes)
    mstore(INIT_M_HASH + 32n);
    push(FUNGIBLE_V5_BALANCE_TAG_WORD);
    mstore(INIT_M_HASH);
    pushU(64n);
    pushU(INIT_M_HASH);
    c.push(OP_BLAKE3);
  } else {
    push(REFERENCE_FUNGIBLE_BALANCE_XOR);
    c.push(OP_XOR);
  }
  c.push(OP_SSTORE);
  pushU(1n);
  push(REFERENCE_FUNGIBLE_MINT_ONCE_SLOT);
  c.push(OP_SSTORE);
  jumpTo('copy', OP_JUMP);
  const failAt = c.length;
  pushU((1n << 64n) - 1n);
  c.push(OP_JUMP);
  const copyAt = c.length;
  const padded = new Uint8Array(Math.ceil(runtime.length / 32) * 32);
  padded.set(runtime);
  for (let i = 0; i < padded.length; i += 32) {
    push(padded.subarray(i, i + 32));
    mstore(BigInt(i));
  }
  pushU(BigInt(runtime.length));
  pushU(0n);
  c.push(OP_RETURN);
  for (const f of fixups) {
    const dest = wordOf(BigInt(f.label === 'fail' ? failAt : copyAt));
    for (let i = 0; i < 32; i++) c[f.at + 1 + i] = dest[i]!;
  }
  const out = new Uint8Array(c.length + 1);
  out[0] = 0xfd;
  out.set(c, 1);
  return bytesToHex(out) as `0x${string}`;
}

function utf8Len(s: string): number {
  return new TextEncoder().encode(s).length;
}

/** Same checks as CLI `validate_metadata`. */
export function validateBoingTokenMetadata(name?: string | null, symbol?: string | null): void {
  if (name != null && utf8Len(name) > BOING_TOKEN_MAX_NAME_BYTES) {
    throw new Error(`name exceeds ${BOING_TOKEN_MAX_NAME_BYTES} bytes`);
  }
  if (symbol != null && utf8Len(symbol) > BOING_TOKEN_MAX_SYMBOL_BYTES) {
    throw new Error(`symbol exceeds ${BOING_TOKEN_MAX_SYMBOL_BYTES} bytes`);
  }
}

function checkU128(amount: bigint, what: string): void {
  if (amount < 0n || amount >= 1n << 128n) throw new Error(`${what} must fit in u128`);
}

export interface BuildBoingTokenDeployInput {
  nonce: bigint;
  senderHex: string;
  name?: string | null;
  symbol?: string | null;
  version?: BoingTokenVersion;
  /** Minted inside the deploy (v2/v4/v5). Default 0: admin = deployer only. */
  initialSupply?: bigint;
  /** Supply recipient (default: sender). */
  mintToHex?: string;
}

/**
 * Unsigned `ContractDeployWithPurposeAndMetadata` (purpose `token`) for the reference template, with the
 * admin fixed to the sender inside the deploy ({@link boingTokenDeployBytecodeHex}).
 */
export function buildBoingTokenDeployTransaction(input: BuildBoingTokenDeployInput): TransactionInput {
  validateBoingTokenMetadata(input.name, input.symbol);
  const sender = hexToAccountId(validateHex32(input.senderHex));
  const bytecode = hexToBytes(
    boingTokenDeployBytecodeHex({
      version: input.version ?? BOING_TOKEN_DEFAULT_VERSION,
      initialSupply: input.initialSupply ?? 0n,
      mintToHex: input.mintToHex ?? input.senderHex,
    }),
  );
  return {
    nonce: input.nonce,
    sender,
    payload: {
      kind: 'contractDeployWithPurposeAndMetadata',
      bytecode,
      purposeCategory: BOING_TOKEN_PURPOSE,
      descriptionHash: null,
      assetName: input.name ?? null,
      assetSymbol: input.symbol ?? null,
      create2Salt: null,
    },
    // suggested_parallel_access_list for a nonce-derived deploy: [sender] / [sender]
    accessList: { read: [sender], write: [sender] },
  };
}

export interface BuildBoingTokenCallInput {
  nonce: bigint;
  senderHex: string;
  tokenHex: string;
  toHex: string;
  amount: bigint;
}

function buildCall(input: BuildBoingTokenCallInput, calldata: Uint8Array): TransactionInput {
  const sender = hexToAccountId(validateHex32(input.senderHex));
  const contract = hexToAccountId(validateHex32(input.tokenHex));
  return {
    nonce: input.nonce,
    sender,
    payload: { kind: 'contractCall', contract, calldata },
    // suggested_parallel_access_list for ContractCall: [sender, contract] / [sender, contract]
    accessList: { read: [sender, contract], write: [sender, contract] },
  };
}

/** Unsigned one-time `mint_first(to, amount)` call. */
export function buildBoingTokenMintTransaction(input: BuildBoingTokenCallInput): TransactionInput {
  checkU128(input.amount, 'amount');
  return buildCall(input, encodeReferenceMintFirstCalldata(validateHex32(input.toHex), input.amount));
}

/** Unsigned `transfer(to, amount)` call. */
export function buildBoingTokenTransferTransaction(input: BuildBoingTokenCallInput): TransactionInput {
  checkU128(input.amount, 'amount');
  if (input.amount === 0n) throw new Error('amount must be > 0');
  if (validateHex32(input.toHex).toLowerCase() === validateHex32(input.senderHex).toLowerCase()) {
    throw new Error('refusing self-transfer: v1 reference tokens double the balance on self-transfer (known bug); it is a no-op on v2');
  }
  return buildCall(input, encodeReferenceTransferCalldata(validateHex32(input.toHex), input.amount));
}

/** v2: unsigned `approve(spender = toHex, amount)` call (overwrites the allowance). */
export function buildBoingTokenApproveTransaction(input: BuildBoingTokenCallInput): TransactionInput {
  checkU128(input.amount, 'amount');
  return buildCall(input, encodeReferenceApproveCalldata(validateHex32(input.toHex), input.amount));
}

/** A signed token transaction (and whether it was submitted). */
export interface BoingTokenSignedTx {
  txId: string;
  signedHex: string;
  submitted: boolean;
}

export interface BoingTokenSendOptions {
  /** Override the sender nonce (default: `boing_getAccount`). */
  nonce?: bigint;
  /** Sign only; don't submit (CLI `--dry-run`). A `client` is still needed unless `nonce` is set. */
  dryRun?: boolean;
}

async function signAndMaybeSubmit(
  client: BoingClient | null,
  tx: TransactionInput,
  secretKey32: Ed25519SecretKey32,
  dryRun: boolean,
): Promise<BoingTokenSignedTx> {
  const signedHex = await signTransactionInputForClient(client, tx, secretKey32);
  const txId = transactionIdFromSignedTransactionHex(signedHex);
  if (!dryRun) {
    if (!client) throw new Error('a BoingClient is required to submit');
    await submitSignedTransactionIdempotent(client, signedHex);
  }
  return { txId, signedHex, submitted: !dryRun };
}

async function resolveNonce(client: BoingClient | null, senderHex: string, nonce?: bigint): Promise<bigint> {
  if (nonce != null) return nonce;
  if (!client) throw new Error('pass a nonce or a BoingClient to fetch it');
  return fetchNextNonce(client, senderHex);
}

export interface DeployBoingTokenInput extends BoingTokenSendOptions {
  name?: string | null;
  symbol?: string | null;
  /**
   * If > 0, minted inside the deploy transaction (v2/v4/v5), so there is no window in which another
   * account could call the token first. Retired v1/v3 (`allowRetired`) still send a `mint_first` at nonce + 1.
   */
  initialSupply?: bigint;
  /** Mint recipient (default: deployer). */
  mintToHex?: string;
  /** Template version (default 2, like `boing token deploy`). */
  version?: BoingTokenVersion;
  /**
   * Opt-in for historical v1 signing vectors / forensics. Default deploys refuse v1
   * (self-transfer mint bug; audit #61 item 24).
   */
  allowRetired?: boolean;
}

export interface DeployBoingTokenResult {
  deployerHex: string;
  /** Nonce-derived token address. */
  tokenHex: string;
  deployTx: BoingTokenSignedTx;
  /** Always `null` for v2/v4/v5 (the supply is minted inside `deployTx`); retired v1/v3 only. */
  mintTx: BoingTokenSignedTx | null;
}

/** `boing token deploy`: deploy the reference template (admin = deployer), optionally minting the fixed supply in the same transaction. */
export async function deployBoingToken(
  client: BoingClient | null,
  secretKey32: Ed25519SecretKey32,
  input: DeployBoingTokenInput = {},
): Promise<DeployBoingTokenResult> {
  if (!input.allowRetired) {
    assertBoingTokenDeployable(input.version ?? BOING_TOKEN_DEFAULT_VERSION);
  }
  validateBoingTokenMetadata(input.name, input.symbol);
  const deployerHex = await senderHexFromSecretKey(secretKey32);
  const nonce = await resolveNonce(client, deployerHex, input.nonce);
  const tokenHex = predictNonceDerivedContractAddress(deployerHex, nonce);
  const dryRun = !!input.dryRun;
  const version = input.version ?? BOING_TOKEN_DEFAULT_VERSION;
  const supply = input.initialSupply ?? 0n;
  checkU128(supply, 'initialSupply');
  const mintAtDeploy = version === 2 || version === 4 || version === 5;
  const deployTx = await signAndMaybeSubmit(
    client,
    buildBoingTokenDeployTransaction({
      nonce,
      senderHex: deployerHex,
      name: input.name,
      symbol: input.symbol,
      version,
      initialSupply: mintAtDeploy ? supply : 0n,
      mintToHex: input.mintToHex ?? deployerHex,
    }),
    secretKey32,
    dryRun,
  );
  let mintTx: BoingTokenSignedTx | null = null;
  if (!mintAtDeploy && supply > 0n) {
    mintTx = await signAndMaybeSubmit(
      client,
      buildBoingTokenMintTransaction({
        nonce: nonce + 1n,
        senderHex: deployerHex,
        tokenHex,
        toHex: input.mintToHex ?? deployerHex,
        amount: supply,
      }),
      secretKey32,
      dryRun,
    );
  }
  return { deployerHex, tokenHex, deployTx, mintTx };
}

/** `boing token mint`: one-time `mint_first` (admin = deployer only). `toHex` defaults to the signer. */
export async function mintBoingToken(
  client: BoingClient | null,
  secretKey32: Ed25519SecretKey32,
  input: { tokenHex: string; toHex?: string; amount: bigint } & BoingTokenSendOptions,
): Promise<BoingTokenSignedTx> {
  const senderHex = await senderHexFromSecretKey(secretKey32);
  const nonce = await resolveNonce(client, senderHex, input.nonce);
  return signAndMaybeSubmit(
    client,
    buildBoingTokenMintTransaction({ nonce, senderHex, tokenHex: input.tokenHex, toHex: input.toHex ?? senderHex, amount: input.amount }),
    secretKey32,
    !!input.dryRun,
  );
}

/** `boing token transfer`. */
export async function transferBoingToken(
  client: BoingClient | null,
  secretKey32: Ed25519SecretKey32,
  input: { tokenHex: string; toHex: string; amount: bigint } & BoingTokenSendOptions,
): Promise<BoingTokenSignedTx> {
  const senderHex = await senderHexFromSecretKey(secretKey32);
  const tx = buildBoingTokenTransferTransaction({ nonce: 0n, senderHex, tokenHex: input.tokenHex, toHex: input.toHex, amount: input.amount });
  tx.nonce = await resolveNonce(client, senderHex, input.nonce);
  return signAndMaybeSubmit(client, tx, secretKey32, !!input.dryRun);
}

/** `boing token balance`: read a holder's balance via `boing_getContractStorage` (pass `5` for v5 tokens). */
export async function getBoingTokenBalance(
  client: BoingClient,
  tokenHex: string,
  holderHex: string,
  version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION,
): Promise<bigint> {
  const word = await client.getContractStorage(
    validateHex32(tokenHex),
    boingTokenBalanceStorageKeyForVersionHex(holderHex, version),
  );
  if (typeof word?.value !== 'string') throw new Error('unexpected boing_getContractStorage result');
  return decodeBoingTokenBalanceWord(word.value);
}

/**
 * Balance for a token whose template you don't know: reads the hashed v5 slot (fungible v5, wBOING v2)
 * and falls back to the XOR slot (v2 / v4, wBOING v1). For display; pass the version to
 * {@link getBoingTokenBalance} when you know it.
 */
export async function getBoingTokenBalanceAnyLayout(
  client: BoingClient,
  tokenHex: string,
  holderHex: string,
): Promise<bigint> {
  const v5 = await getBoingTokenBalance(client, tokenHex, holderHex, 5);
  if (v5 > 0n) return v5;
  return getBoingTokenBalance(client, tokenHex, holderHex, 4);
}

/** `boing token approve` (v2): let `spenderHex` pull up to `amount` (overwrites). */
export async function approveBoingToken(
  client: BoingClient | null,
  secretKey32: Ed25519SecretKey32,
  input: { tokenHex: string; spenderHex: string; amount: bigint } & BoingTokenSendOptions,
): Promise<BoingTokenSignedTx> {
  const senderHex = await senderHexFromSecretKey(secretKey32);
  const nonce = await resolveNonce(client, senderHex, input.nonce);
  return signAndMaybeSubmit(
    client,
    buildBoingTokenApproveTransaction({ nonce, senderHex, tokenHex: input.tokenHex, toHex: input.spenderHex, amount: input.amount }),
    secretKey32,
    !!input.dryRun,
  );
}

/** Allowance storage key for the token's template version (v3 uses Blake3 keys). */
export function boingTokenAllowanceStorageKeyForVersionHex(
  ownerHex: string,
  spenderHex: string,
  version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION,
): string {
  return version === 5
    ? fungibleV5AllowanceStorageKeyHex(ownerHex, spenderHex)
    : version === 3
      ? boingTokenAllowanceStorageKeyV3Hex(ownerHex, spenderHex)
      : boingTokenAllowanceStorageKeyHex(ownerHex, spenderHex);
}

/** `boing token allowance [--version v3]`: read `allowance[owner][spender]` via `boing_getContractStorage`. */
export async function getBoingTokenAllowance(
  client: BoingClient,
  tokenHex: string,
  ownerHex: string,
  spenderHex: string,
  version: BoingTokenVersion = BOING_TOKEN_DEFAULT_VERSION,
): Promise<bigint> {
  const word = await client.getContractStorage(
    validateHex32(tokenHex),
    boingTokenAllowanceStorageKeyForVersionHex(ownerHex, spenderHex, version),
  );
  if (typeof word?.value !== 'string') throw new Error('unexpected boing_getContractStorage result');
  return decodeBoingTokenBalanceWord(word.value);
}
