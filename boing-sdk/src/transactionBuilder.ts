/**
 * High-level transaction construction + Ed25519 signing (browser/Node).
 * Produces hex `SignedTransaction` for `boing_submitTransaction`.
 */

import * as ed25519 from '@noble/ed25519';
import type { BoingClient } from './client.js';
import {
  MAX_BATCH_CALLS,
  validateBatchCalls,
  type BatchCallInput,
  encodeSignedTransaction,
  signableTransactionHash,
  signableTransactionHashV2,
  signableTransactionHashWithTip,
  signableTransactionHashFull,
  multisigActionHash,
  type TransactionInput,
} from './bincode.js';
import { bytesToHex, hexToAccountId, validateHex32 } from './hex.js';
import { blake3 } from '@noble/hashes/blake3';

/** 32-byte Ed25519 seed / secret key (same format as Rust `SigningKey::from_bytes`). */
export type Ed25519SecretKey32 = Uint8Array;

/** Derive Boing `AccountId` hex (0x + 64 hex) from a 32-byte Ed25519 secret seed. */
export async function senderHexFromSecretKey(secretKey32: Ed25519SecretKey32): Promise<string> {
  if (secretKey32.length !== 32) throw new Error('secret key must be 32 bytes');
  const pub = await ed25519.getPublicKeyAsync(secretKey32);
  return validateHex32(bytesToHex(pub));
}

/** Next tx nonce from chain (`boing_getAccount`). */
export async function fetchNextNonce(client: BoingClient, senderHex: string): Promise<bigint> {
  const acc = await client.getAccount(validateHex32(senderHex));
  return BigInt(acc.nonce);
}

function accountVec(hexList: string[]): Uint8Array[] {
  return hexList.map((h) => hexToAccountId(validateHex32(h)));
}

export interface BuildTransferInput {
  nonce: bigint;
  /** 32-byte account hex (must match public key of signer). */
  senderHex: string;
  toHex: string;
  amount: bigint;
  accessList?: { read: string[]; write: string[] };
}

export function buildTransferTransaction(input: BuildTransferInput): TransactionInput {
  const read = input.accessList?.read ?? [];
  const write = input.accessList?.write ?? [];
  return {
    nonce: input.nonce,
    sender: hexToAccountId(validateHex32(input.senderHex)),
    payload: {
      kind: 'transfer',
      to: hexToAccountId(validateHex32(input.toHex)),
      amount: input.amount,
    },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

export interface BuildContractCallInput {
  nonce: bigint;
  senderHex: string;
  contractHex: string;
  calldata: Uint8Array;
  accessList?: { read: string[]; write: string[] };
}

export function buildContractCallTransaction(input: BuildContractCallInput): TransactionInput {
  const read = input.accessList?.read ?? [];
  const write = input.accessList?.write ?? [];
  return {
    nonce: input.nonce,
    sender: hexToAccountId(validateHex32(input.senderHex)),
    payload: {
      kind: 'contractCall',
      contract: hexToAccountId(validateHex32(input.contractHex)),
      calldata: input.calldata,
    },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

export interface BuildContractCallWithValueInput extends BuildContractCallInput {
  /** Native BOING sent with the call, in base units (1 BOING = 10^18). */
  value: bigint;
}

/**
 * Contract call carrying native BOING (`TransactionPayload::ContractCallWithValue`). The value moves
 * to the contract before it runs and is refunded if the call fails. Nodes reject it before the
 * native-value activation height (testnet 1150). Default access list: sender + contract.
 */
export function buildContractCallWithValueTransaction(
  input: BuildContractCallWithValueInput,
): TransactionInput {
  const sender = validateHex32(input.senderHex).toLowerCase();
  const contract = validateHex32(input.contractHex).toLowerCase();
  const read = input.accessList?.read ?? [sender, contract];
  const write = input.accessList?.write ?? [sender, contract];
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: {
      kind: 'contractCallWithValue',
      contract: hexToAccountId(contract),
      calldata: input.calldata,
      value: input.value,
    },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

/** One step of {@link buildBatchTransaction} (hex addresses). */
export type BuildBatchCall =
  | { kind: 'transfer'; toHex: string; amount: bigint }
  | { kind: 'contractCall'; contractHex: string; calldata: Uint8Array }
  /** Native-value rules (testnet height 1150+): sends `value` base units with the call. */
  | { kind: 'contractCallWithValue'; contractHex: string; calldata: Uint8Array; value: bigint };

export interface BuildBatchInput {
  nonce: bigint;
  senderHex: string;
  /** 1..MAX_BATCH_CALLS steps, applied in order; any failure reverts all of them. */
  calls: BuildBatchCall[];
  /** Defaults to sender + every recipient / contract (read and write). */
  accessList?: { read: string[]; write: string[] };
}

/**
 * Native atomic batch (`TransactionPayload::Batch`): BOING transfers and/or contract calls
 * (e.g. token `transfer`, NFT transfer calldata) under one signature and one nonce.
 * Requires nodes running the batch-capable release.
 */
export function buildBatchTransaction(input: BuildBatchInput): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const calls: BatchCallInput[] = input.calls.map((c): BatchCallInput => {
    if (c.kind === 'transfer') {
      return { kind: 'transfer', to: hexToAccountId(validateHex32(c.toHex)), amount: c.amount };
    }
    const contract = hexToAccountId(validateHex32(c.contractHex));
    return c.kind === 'contractCallWithValue'
      ? { kind: 'contractCallWithValue', contract, calldata: c.calldata, value: c.value }
      : { kind: 'contractCall', contract, calldata: c.calldata };
  });
  validateBatchCalls(calls);
  let read: string[];
  let write: string[];
  if (input.accessList) {
    read = input.accessList.read;
    write = input.accessList.write;
  } else {
    const ids: string[] = [sender.toLowerCase()];
    for (const c of input.calls) {
      const id = validateHex32(c.kind === 'transfer' ? c.toHex : c.contractHex).toLowerCase();
      if (!ids.includes(id)) ids.push(id);
    }
    read = ids;
    write = ids;
  }
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: { kind: 'batch', calls },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

/** Domain of the keyless vesting escrow account (Rust `VESTING_ESCROW_DOMAIN`). */
export const VESTING_ESCROW_DOMAIN = 'BOING_VESTING_ESCROW_V1';

/** Keyless account holding every locked vesting balance (Rust `vesting_escrow_account`). */
export function vestingEscrowAccountHex(): string {
  return validateHex32(bytesToHex(blake3(new TextEncoder().encode(VESTING_ESCROW_DOMAIN))));
}

export interface BuildVestingCreateInput {
  nonce: bigint;
  senderHex: string;
  /** Account that alone may claim. */
  beneficiaryHex: string;
  /** Base units moved from the sender into escrow now. */
  amount: bigint;
  /** Unix seconds (block timestamp) of the first step. */
  firstUnlockTime: bigint;
  /** Seconds between steps (`VESTING_MONTH_SECS` for monthly). Ignored when `periodCount` is 1. */
  periodSecs: bigint;
  /** Equal steps, 1..=1200. */
  periodCount: number;
  /** Defaults to sender + the vesting escrow account (read and write). */
  accessList?: { read: string[]; write: string[] };
}

/** Native vesting schedule (`TransactionPayload::VestingCreate`, `docs/BOING-NATIVE-VESTING.md`). */
export function buildVestingCreateTransaction(input: BuildVestingCreateInput): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const escrow = vestingEscrowAccountHex();
  const read = input.accessList?.read ?? [sender, escrow];
  const write = input.accessList?.write ?? [sender, escrow];
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: {
      kind: 'vestingCreate',
      beneficiary: hexToAccountId(validateHex32(input.beneficiaryHex)),
      amount: input.amount,
      firstUnlockTime: input.firstUnlockTime,
      periodSecs: input.periodSecs,
      periodCount: input.periodCount,
    },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

/** Domain of multisig account ids (Rust `MULTISIG_ACCOUNT_DOMAIN`). */
export const MULTISIG_ACCOUNT_DOMAIN = 'BOING_MULTISIG_ACCOUNT_V1';

/**
 * Account id of the multisig a `multisigCreate` tx from `creatorHex` with `creatorNonce` creates
 * (Rust `multisig_account`): BLAKE3(domain || creator || nonce LE). Nobody holds a key for it.
 */
export function multisigAccountId(creatorHex: string, creatorNonce: bigint): string {
  const creator = hexToAccountId(validateHex32(creatorHex));
  const nonce = new Uint8Array(8);
  new DataView(nonce.buffer).setBigUint64(0, creatorNonce, true);
  const domain = new TextEncoder().encode(MULTISIG_ACCOUNT_DOMAIN);
  const pre = new Uint8Array(domain.length + 32 + 8);
  pre.set(domain, 0);
  pre.set(creator, domain.length);
  pre.set(nonce, domain.length + 32);
  return validateHex32(bytesToHex(blake3(pre)));
}

/** A multisig action in hex form for the builders. */
export type MultisigActionHexInput =
  | { kind: 'transfer'; toHex: string; amount: bigint }
  | { kind: 'setOwners'; ownersHex: string[]; threshold: number };

function multisigActionFromHex(a: MultisigActionHexInput) {
  return a.kind === 'transfer'
    ? { kind: 'transfer' as const, to: hexToAccountId(validateHex32(a.toHex)), amount: a.amount }
    : {
        kind: 'setOwners' as const,
        owners: a.ownersHex.map((h) => hexToAccountId(validateHex32(h))),
        threshold: a.threshold,
      };
}

/** `multisigCreate` (payload 46). Access list: sender + the new multisig account. */
export function buildMultisigCreateTransaction(input: {
  nonce: bigint;
  senderHex: string;
  ownersHex: string[];
  threshold: number;
}): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const ms = multisigAccountId(sender, input.nonce);
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: {
      kind: 'multisigCreate',
      owners: input.ownersHex.map((h) => hexToAccountId(validateHex32(h))),
      threshold: input.threshold,
    },
    accessList: { read: accountVec([sender, ms]), write: accountVec([sender, ms]) },
  };
}

/** `multisigPropose` (payload 47). Access list: sender, multisig and a transfer's recipient. */
export function buildMultisigProposeTransaction(input: {
  nonce: bigint;
  senderHex: string;
  multisigHex: string;
  action: MultisigActionHexInput;
  /** Unix seconds; after the block time and at most 90 days later. */
  expiresAt: bigint;
}): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const ms = validateHex32(input.multisigHex);
  const ids = [sender, ms];
  if (input.action.kind === 'transfer') ids.push(validateHex32(input.action.toHex));
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: {
      kind: 'multisigPropose',
      multisig: hexToAccountId(ms),
      action: multisigActionFromHex(input.action),
      expiresAt: input.expiresAt,
    },
    accessList: { read: accountVec(ids), write: accountVec(ids) },
  };
}

/** `multisigApprove` (payload 48). Access list: sender + multisig. */
export function buildMultisigApproveTransaction(input: {
  nonce: bigint;
  senderHex: string;
  multisigHex: string;
  proposalId: bigint;
  /**
   * The proposal's action, as shown to the signer. Its `multisigActionHash` goes into the payload,
   * and the chain refuses the approval if the stored proposal's action differs.
   */
  action: MultisigActionHexInput;
}): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const ms = validateHex32(input.multisigHex);
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: {
      kind: 'multisigApprove',
      multisig: hexToAccountId(ms),
      proposalId: input.proposalId,
      actionHash: multisigActionHash(multisigActionFromHex(input.action)),
    },
    accessList: { read: accountVec([sender, ms]), write: accountVec([sender, ms]) },
  };
}

/** Domain of the bridge escrow account (Rust `BRIDGE_ESCROW_DOMAIN`). */
export const BRIDGE_ESCROW_DOMAIN = 'BOING_BRIDGE_ESCROW_V1';

/** Keyless account holding escrowed BOING behind bridged supply (Rust `bridge_escrow_account`). */
export function bridgeEscrowAccountHex(): string {
  return validateHex32(bytesToHex(blake3(new TextEncoder().encode(BRIDGE_ESCROW_DOMAIN))));
}

/**
 * `BridgeSetAttestor` (tx 50): the sender (a validator, signing once with its consensus key)
 * registers the Ed25519 key that signs its bridge claims. Pass the sender's own id to go back to
 * the default.
 */
export function buildBridgeSetAttestorTransaction(input: {
  nonce: bigint;
  senderHex: string;
  attestorHex: string;
}): TransactionInput {
  const sender = validateHex32(input.senderHex);
  const escrow = bridgeEscrowAccountHex();
  return {
    nonce: input.nonce,
    sender: hexToAccountId(sender),
    payload: { kind: 'bridgeSetAttestor', attestor: hexToAccountId(validateHex32(input.attestorHex)) },
    accessList: { read: accountVec([sender, escrow]), write: accountVec([sender, escrow]) },
  };
}

/**
 * `true` when `boing_health.rpc_surface` advertises native batch support. Older nodes omit the
 * flag (→ `false`), so callers should fall back to sequential transfers.
 */
export function nodeSupportsNativeBatch(
  health: { rpc_surface?: { tx_payload_batch?: boolean } | null } | null | undefined,
): boolean {
  return health?.rpc_surface?.tx_payload_batch === true;
}

/** Batch step cap advertised by the node, else the protocol default (16). */
export function nodeBatchMaxCalls(
  health: { rpc_surface?: { tx_batch_max_calls?: number } | null } | null | undefined,
): number {
  const n = health?.rpc_surface?.tx_batch_max_calls;
  return typeof n === 'number' && n > 0 ? Math.min(n, MAX_BATCH_CALLS) : MAX_BATCH_CALLS;
}

export interface BuildDeployWithPurposeInput {
  nonce: bigint;
  senderHex: string;
  bytecode: Uint8Array;
  purposeCategory: string;
  descriptionHash?: Uint8Array | null;
  create2Salt?: Uint8Array | null;
  accessList?: { read: string[]; write: string[] };
}

export function buildDeployWithPurposeTransaction(
  input: BuildDeployWithPurposeInput,
): TransactionInput {
  const read = input.accessList?.read ?? [];
  const write = input.accessList?.write ?? [];
  return {
    nonce: input.nonce,
    sender: hexToAccountId(validateHex32(input.senderHex)),
    payload: {
      kind: 'contractDeployWithPurpose',
      bytecode: input.bytecode,
      purposeCategory: input.purposeCategory,
      descriptionHash: input.descriptionHash ?? null,
      create2Salt: input.create2Salt ?? null,
    },
    accessList: { read: accountVec(read), write: accountVec(write) },
  };
}

/**
 * Sign the Boing signable hash with Ed25519 and return bincode `SignedTransaction` as 0x-hex.
 */
function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

/** Signing options. `chainId` selects the v2 (chain-bound) domain; `null` forces the legacy format. */
export interface SignOptions {
  chainId?: bigint | number | null;
  /** Override `tx.priorityTip` for the signing digest (encoding still uses `tx.priorityTip`). */
  priorityTip?: bigint;
}

const U64_MAX = (1n << 64n) - 1n;

let defaultSigningChainId: bigint | null = null;

/**
 * Process default chain id for v2 signing (used when `SignOptions.chainId` is omitted).
 * `null` = legacy (pre-chain-id) signatures, which nodes reject after their v2 activation height.
 */
export function setDefaultSigningChainId(chainId: bigint | number | null): void {
  defaultSigningChainId = chainId == null ? null : BigInt(chainId);
}

export function getDefaultSigningChainId(): bigint | null {
  return defaultSigningChainId;
}

/** Chain id a node advertises for v2 signing (`boing_health.tx_signing`), or `null` (older node). */
export async function fetchSigningChainId(client: BoingClient): Promise<bigint | null> {
  try {
    const h = await client.health();
    const ts = h.tx_signing;
    if (ts && ts.v2_supported && ts.chain_id != null) return BigInt(ts.chain_id);
  } catch {
    /* unreachable / old node: legacy */
  }
  return null;
}

const detected = new WeakMap<object, bigint | null>();

/** Sets the default signing chain id from the node once (no-op when a default is already set). */
export async function configureSigningFromNode(client: BoingClient): Promise<bigint | null> {
  if (defaultSigningChainId != null) return defaultSigningChainId;
  if (!detected.has(client)) detected.set(client, await fetchSigningChainId(client));
  const c = detected.get(client) ?? null;
  if (c != null) defaultSigningChainId = c;
  return c;
}

/** Digest to sign for `tx` under `opts` (v2 when a chain id is known, else legacy). */
export function signingHashFor(tx: TransactionInput, opts?: SignOptions): Uint8Array {
  const cid = opts && opts.chainId !== undefined ? opts.chainId : defaultSigningChainId;
  const tip = opts?.priorityTip ?? tx.priorityTip ?? 0n;
  const gas = tx.gasLimit ?? 0n;
  if (cid == null) {
    if (tip !== 0n) {
      throw new Error('priority tip requires a chain id (v2 / BOING_TX_PRIORITY signing)');
    }
    if (gas !== 0n) {
      throw new Error('gas limit requires a chain id (BOING_TX_GAS signing)');
    }
    return signableTransactionHash(tx);
  }
  if (gas !== 0n) return signableTransactionHashFull(tx, cid, tip, gas);
  return tip === 0n
    ? signableTransactionHashV2(tx, cid)
    : signableTransactionHashWithTip(tx, cid, tip);
}

/**
 * Attach a declared gas limit (u64). The node then reserves only the fee for this much gas up
 * front, and the tx fails out of gas past it. `0n` removes it. Prefer [`withEstimatedGasLimit`].
 */
export function withGasLimit(tx: TransactionInput, gasLimit: bigint): TransactionInput {
  if (gasLimit < 0n || gasLimit > U64_MAX) throw new RangeError('gasLimit must be a u64');
  return { ...tx, gasLimit };
}

/** Payload kinds that run the VM (the only ones that may declare a gas limit). */
export function payloadRunsVm(tx: TransactionInput): boolean {
  const k = tx.payload.kind;
  return k === 'contractCall' || k === 'contractCallWithValue' || k === 'batch' || k.startsWith('contractDeploy');
}

/**
 * Gas limit to declare for `tx`, from `boing_simulateTransaction` (`suggested_gas_limit`: gas used
 * plus 25% and 10k of headroom, capped at the network budget). `null` when the tx does not run the
 * VM, the node does not support declared limits (e.g. testnet before activation, older nodes), or
 * the simulation failed. Simulation needs no signature, so no key is used here.
 */
export async function estimateGasLimit(
  client: BoingClient,
  tx: TransactionInput,
): Promise<bigint | null> {
  if (!payloadRunsVm(tx)) return null;
  const probe: TransactionInput = { ...tx, gasLimit: 0n };
  let sim;
  try {
    sim = await client.simulateTransaction(bytesToHex(encodeSignedTransaction(probe, new Uint8Array(64))));
  } catch {
    return null;
  }
  if (!sim.success || !sim.gas_limit_supported || sim.suggested_gas_limit == null) return null;
  return BigInt(sim.suggested_gas_limit);
}

/** `tx` with [`estimateGasLimit`] applied when the node supports it, else `tx` unchanged. */
export async function withEstimatedGasLimit(
  client: BoingClient,
  tx: TransactionInput,
): Promise<TransactionInput> {
  if (tx.gasLimit != null && tx.gasLimit !== 0n) return tx;
  const g = await estimateGasLimit(client, tx);
  return g == null ? tx : withGasLimit(tx, g);
}

/** Attach a priority tip (ledger units) for preferred inclusion under congestion. */
export function withPriorityTip(tx: TransactionInput, priorityTip: bigint): TransactionInput {
  if (priorityTip < 0n) throw new RangeError('priorityTip must be >= 0');
  return { ...tx, priorityTip };
}

/** Like `signTransactionInput`, but first adopts the node's advertised chain id (v2) when `client` is given. */
export async function signTransactionInputForClient(
  client: BoingClient | null | undefined,
  tx: TransactionInput,
  secretKey32: Ed25519SecretKey32,
): Promise<string> {
  if (client) await configureSigningFromNode(client);
  return signTransactionInput(tx, secretKey32);
}

export async function signTransactionInput(
  tx: TransactionInput,
  secretKey32: Ed25519SecretKey32,
  opts?: SignOptions,
): Promise<string> {
  if (secretKey32.length !== 32) throw new Error('secret key must be 32 bytes');
  const pub = await ed25519.getPublicKeyAsync(secretKey32);
  if (!bytesEqual(pub, tx.sender)) {
    throw new Error('tx.sender must equal the Ed25519 public key derived from the secret key');
  }
  const hash = signingHashFor(tx, opts);
  const sig = await ed25519.signAsync(hash, secretKey32);
  const raw = encodeSignedTransaction(tx, sig);
  return bytesToHex(raw);
}

/**
 * Sign with a custom async signer (e.g. hardware wallet or IPC to Boing Express).
 * Caller must ensure the signer corresponds to `tx.sender`; no verification here.
 */
export async function signTransactionInputWithSigner(
  tx: TransactionInput,
  signHash: (hash32: Uint8Array) => Promise<Uint8Array>,
  opts?: SignOptions,
): Promise<string> {
  const hash = signingHashFor(tx, opts);
  const sig = await signHash(hash);
  if (sig.length !== 64) throw new Error('Ed25519 signature must be 64 bytes');
  return bytesToHex(encodeSignedTransaction(tx, sig));
}
