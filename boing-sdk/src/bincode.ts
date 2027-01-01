/**
 * bincode 1.3 layout matching `crates/boing-primitives` (serde derive).
 * Used for `Transaction`, `SignedTransaction`, and signable hash preimage.
 * @see docs/BOING-SIGNED-TRANSACTION-ENCODING.md
 */

import { blake3 } from '@noble/hashes/blake3';
import { bytesToHex, ensureHex, hexToBytes } from './hex.js';

/** Payload variants — discriminant u32 LE must match Rust enum declaration order. */
export const PayloadVariant = {
  Transfer: 0,
  ContractCall: 1,
  ContractDeploy: 2,
  ContractDeployWithPurpose: 3,
  ContractDeployWithPurposeAndMetadata: 4,
  Bond: 5,
  Unbond: 6,
  ClaimUnbond: 7,
  QaPoolVote: 8,
  /** Atomic batch of transfers / contract calls under one signature + nonce (node ≥ batch release). */
  Batch: 9,
  /** Open validator registration (owner signs tx; node key signs the registration proof). */
  ValidatorRegister: 10,
  ValidatorDeregister: 11,
  ValidatorUnjail: 12,
  /** Name registry (`label.boing`), see `boingNames.ts`. */
  NameCommit: 13,
  NameRegister: 14,
  NameRenew: 15,
  NameTransfer: 16,
  NameSetTarget: 17,
  NameSetPrimary: 18,
  NameRelease: 19,
  /** Contract call carrying native BOING (`value`, base units). Testnet: from height 1150. */
  ContractCallWithValue: 20,
  /** L1 media blob publish (`docs/BOING-L1-MEDIA-BLOBS.md`). Phase 2 cap 1 MiB. */
  PutBlob: 21,
  /** Announce blob id + size without inline bytes (P2P / sidecar data plane). */
  BlobAnnounce: 22,
  /** Extend media blob pin horizon (Phase 5). */
  RenewMediaBlobPin: 23,
  /** Pay for one DAS chunk sample (Phase 5 market scaffold). */
  PayBlobSample: 24,
  /** Register on-chain sample offer (Phase 7). */
  RegisterBlobSampleOffer: 25,
  /** Settle sample match against a registered provider (Phase 7). */
  SettleBlobSampleMatch: 26,
  /** Cancel sample offer and refund escrow (Phase 9). */
  CancelBlobSampleOffer: 27,
  /** Challenge sample serve availability (Phase 10). */
  ChallengeBlobSampleServe: 28,
  /** Respond to serve challenge with DAS sample (Phase 10). */
  RespondBlobSampleServe: 29,
  /** Submit consensus slash appeal (Phase 14). */
  SubmitSlashAppeal: 30,
  /** Resolve consensus slash appeal (Phase 14; unattested). */
  ResolveSlashAppeal: 31,
  /** Attested resolve with Ed25519 ballot (Phase 18). */
  ResolveSlashAppealAttested: 32,
  /** BLS aggregate resolve with self-contained pubkeys (Phase 30; not consensus-admitted). */
  ResolveSlashAppealBlsAggregate: 33,
  /** Grant media-blob download ACL (Phase 34; publisher-only). */
  GrantBlobDownload: 34,
  /** Revoke media-blob download ACL (Phase 34; publisher-only). */
  RevokeBlobDownload: 35,
  /** Report verified equivocation evidence (consensus-ordered slash). */
  ReportEquivocation: 36,
  /** On-chain governance propose (activation-gated). */
  GovernancePropose: 37,
  /** Stake-weighted governance vote (activation-gated). */
  GovernanceVote: 38,
  /** Advance governance proposal to cooling (activation-gated). */
  GovernanceAdvanceCooling: 39,
  /** Consensus-ordered liveness slash report (activation-gated). */
  ReportLiveness: 40,
  /** Lock native BOING for Base mint (activation-gated bridge). */
  BridgeLockToBase: 41,
  /** Claim native BOING after Base burn + stake attestations. */
  BridgeClaimFromBase: 42,
  /** Consensus v2 equivocation report (encode the evidence yourself; not built by this SDK). */
  ReportEquivocationV2: 43,
  /**
   * Lock the sender's BOING into a native vesting schedule for a beneficiary
   * (`docs/BOING-NATIVE-VESTING.md`). Mainnet: from genesis. Cannot be cancelled.
   */
  VestingCreate: 44,
  /** Beneficiary releases the unlocked part of a vesting schedule. */
  VestingClaim: 45,
  /**
   * Create an M-of-N native multisig account at `multisigAccountId(sender, nonce)`
   * (`docs/BOING-NATIVE-MULTISIG.md`). Off until the network sets an activation height.
   */
  MultisigCreate: 46,
  /** An owner proposes an action for a multisig (counts as their approval). */
  MultisigPropose: 47,
  /**
   * Another owner approves; the action runs when approvals reach the threshold. Carries
   * `multisigActionHash(action)` of the proposal (testnet-v0.1.36).
   */
  MultisigApprove: 48,
  /** Consensus v2 liveness report (encode the evidence yourself; not built by this SDK). */
  ReportLivenessV2: 49,
  /** A validator registers the separate Ed25519 key that signs its bridge claims (testnet-v0.1.36). */
  BridgeSetAttestor: 50,
} as const;

/** Domain of `multisigActionHash` (Rust `MULTISIG_ACTION_HASH_DOMAIN`). */
export const MULTISIG_ACTION_HASH_DOMAIN = 'boing.multisig.action.v1\0';

/** Most owners of one multisig (Rust `MULTISIG_MAX_OWNERS`). */
export const MULTISIG_MAX_OWNERS = 16;
/** Longest a multisig proposal may stay open, in seconds (Rust `MULTISIG_MAX_PROPOSAL_LIFETIME_SECS`). */
export const MULTISIG_MAX_PROPOSAL_LIFETIME_SECS = 90n * 86_400n;

/** What a multisig does once enough owners approve (Rust `boing_primitives::MultisigAction`). */
export type MultisigActionInput =
  | { kind: 'transfer'; to: Uint8Array; amount: bigint }
  | { kind: 'setOwners'; owners: Uint8Array[]; threshold: number };

/** Average Gregorian month in seconds (Rust `VESTING_MONTH_SECS`); use as `periodSecs` for monthly steps. */
export const VESTING_MONTH_SECS = 2_629_746n;
/** Most steps one vesting schedule may have (Rust `VESTING_MAX_PERIODS`). */
export const VESTING_MAX_PERIODS = 1_200;

/** `BlobRetention` discriminants (Rust `boing_primitives::BlobRetention`). */
export const BlobRetentionVariant = {
  Prunable: 0,
  Forever: 1,
} as const;

/** `BatchCall` discriminants (Rust `boing_primitives::BatchCall`). */
export const BatchCallVariant = {
  Transfer: 0,
  ContractCall: 1,
  /** Contract call step carrying native BOING (testnet height 1150+). */
  ContractCallWithValue: 2,
} as const;

/** Protocol cap on steps in one batch (`boing_primitives::MAX_BATCH_CALLS`). */
export const MAX_BATCH_CALLS = 16;
/** Protocol cap on summed contract-call calldata in one batch (`MAX_BATCH_CALLDATA_BYTES`). */
export const MAX_BATCH_CALLDATA_BYTES = 64 * 1024;

export type BatchCallInput =
  | { kind: 'transfer'; to: Uint8Array; amount: bigint }
  | { kind: 'contractCall'; contract: Uint8Array; calldata: Uint8Array }
  | { kind: 'contractCallWithValue'; contract: Uint8Array; calldata: Uint8Array; value: bigint };

const U128_LIMIT = 1n << 128n;

function checkValue(v: bigint): void {
  if (v < 0n || v >= U128_LIMIT) throw new Error('value must fit u128');
}

/** Throws with the same reasons the node uses (`BatchValidationError`). */
export function validateBatchCalls(calls: BatchCallInput[]): void {
  if (calls.length === 0) throw new Error('batch has no calls');
  if (calls.length > MAX_BATCH_CALLS) {
    throw new Error(`batch has ${calls.length} calls (max ${MAX_BATCH_CALLS})`);
  }
  let calldata = 0;
  let total = 0n;
  for (const c of calls) {
    if (c.kind === 'transfer') {
      if (c.amount < 0n) throw new Error('batch transfer amount must be >= 0');
      total += c.amount;
    } else {
      calldata += c.calldata.length;
      if (c.kind === 'contractCallWithValue') {
        checkValue(c.value);
        total += c.value;
      }
    }
  }
  if (total >= U128_LIMIT) throw new Error('batch transfer total overflows u128');
  if (calldata > MAX_BATCH_CALLDATA_BYTES) {
    throw new Error(`batch calldata is ${calldata} bytes (max ${MAX_BATCH_CALLDATA_BYTES})`);
  }
}

function encodeBatchCall(c: BatchCallInput): Uint8Array {
  if (c.kind === 'transfer') {
    if (c.to.length !== 32) throw new Error('batch transfer `to` must be 32 bytes');
    return concatBytes(writeU32Le(BatchCallVariant.Transfer), c.to, writeU128Le(c.amount));
  }
  if (c.contract.length !== 32) throw new Error('batch contract must be 32 bytes');
  if (c.kind === 'contractCallWithValue') {
    checkValue(c.value);
    return concatBytes(
      writeU32Le(BatchCallVariant.ContractCallWithValue),
      c.contract,
      encodeByteVec(c.calldata),
      writeU128Le(c.value),
    );
  }
  return concatBytes(
    writeU32Le(BatchCallVariant.ContractCall),
    c.contract,
    encodeByteVec(c.calldata),
  );
}

export function concatBytes(...parts: Uint8Array[]): Uint8Array {
  const n = parts.reduce((a, p) => a + p.length, 0);
  const out = new Uint8Array(n);
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

export function writeU32Le(n: number): Uint8Array {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, n >>> 0, true);
  return b;
}

export function writeU64Le(n: bigint): Uint8Array {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, n, true);
  return b;
}

export function writeU128Le(n: bigint): Uint8Array {
  const b = new Uint8Array(16);
  let x = n;
  for (let i = 0; i < 16; i++) {
    b[i] = Number(x & 0xffn);
    x >>= 8n;
  }
  return b;
}

function encodeVecAccountIds(ids: Uint8Array[]): Uint8Array {
  const parts: Uint8Array[] = [writeU64Le(BigInt(ids.length))];
  for (const id of ids) {
    if (id.length !== 32) throw new Error('Each AccountId must be exactly 32 bytes');
    parts.push(id);
  }
  return concatBytes(...parts);
}

/** `AccessList` — two length-prefixed vectors of 32-byte accounts. */
export function encodeAccessList(read: Uint8Array[], write: Uint8Array[]): Uint8Array {
  return concatBytes(encodeVecAccountIds(read), encodeVecAccountIds(write));
}

/** `Vec<u8>` — u64 LE length + raw bytes. */
export function encodeByteVec(data: Uint8Array): Uint8Array {
  return concatBytes(writeU64Le(BigInt(data.length)), data);
}

/** UTF-8 string: u64 LE byte length + UTF-8 payload. */
export function encodeBincodeString(s: string): Uint8Array {
  const utf8 = new TextEncoder().encode(s);
  return concatBytes(writeU64Le(BigInt(utf8.length)), utf8);
}

/** `Option<[u8;32]>` — tag u8 + optional fixed 32 bytes. */
export function encodeOptionFixed32(salt: Uint8Array | null | undefined): Uint8Array {
  if (salt == null) return new Uint8Array([0]);
  if (salt.length !== 32) throw new Error('create2_salt must be 32 bytes');
  return concatBytes(new Uint8Array([1]), salt);
}

/** `Option<Vec<u8>>` — tag u8 + optional vec. */
export function encodeOptionByteVec(opt: Uint8Array | null | undefined): Uint8Array {
  if (opt == null) return new Uint8Array([0]);
  return concatBytes(new Uint8Array([1]), encodeByteVec(opt));
}

/** `Option<String>` — tag u8 + optional string. */
export function encodeOptionString(opt: string | null | undefined): Uint8Array {
  if (opt == null) return new Uint8Array([0]);
  return concatBytes(new Uint8Array([1]), encodeBincodeString(opt));
}

export type TransactionPayloadInput =
  | { kind: 'transfer'; to: Uint8Array; amount: bigint }
  | { kind: 'contractCall'; contract: Uint8Array; calldata: Uint8Array }
  /** Native-value rules (testnet height 1150+): moves `value` base units to the contract before it runs. */
  | { kind: 'contractCallWithValue'; contract: Uint8Array; calldata: Uint8Array; value: bigint }
  | { kind: 'contractDeploy'; bytecode: Uint8Array; create2Salt?: Uint8Array | null }
  | {
      kind: 'contractDeployWithPurpose';
      bytecode: Uint8Array;
      purposeCategory: string;
      descriptionHash?: Uint8Array | null;
      create2Salt?: Uint8Array | null;
    }
  | {
      kind: 'contractDeployWithPurposeAndMetadata';
      bytecode: Uint8Array;
      purposeCategory: string;
      descriptionHash?: Uint8Array | null;
      assetName?: string | null;
      assetSymbol?: string | null;
      create2Salt?: Uint8Array | null;
    }
  | { kind: 'bond'; amount: bigint }
  | { kind: 'unbond'; amount: bigint }
  | { kind: 'claimUnbond' }
  | { kind: 'qaPoolVote'; subject: Uint8Array; vote: 'allow' | 'reject' | 'abstain' }
  | { kind: 'batch'; calls: BatchCallInput[] }
  | { kind: 'validatorRegister'; nodeId: Uint8Array; nodeSignature: Uint8Array }
  | { kind: 'validatorDeregister'; nodeId: Uint8Array }
  | { kind: 'validatorUnjail'; nodeId: Uint8Array }
  | { kind: 'nameCommit'; commitment: Uint8Array }
  | { kind: 'nameRegister'; name: string; salt: Uint8Array; target: Uint8Array; years: number }
  | { kind: 'nameRenew'; name: string; years: number }
  | { kind: 'nameTransfer'; name: string; newOwner: Uint8Array }
  | { kind: 'nameSetTarget'; name: string; target: Uint8Array }
  | { kind: 'nameSetPrimary'; name: string | null }
  | { kind: 'nameRelease'; name: string }
  | {
      kind: 'putBlob';
      retention: { kind: 'forever' } | { kind: 'prunable'; ttlBlocks: bigint };
      contentType?: string;
      data: Uint8Array;
    }
  | {
      kind: 'blobAnnounce';
      blobId: Uint8Array;
      size: number;
      retention: { kind: 'forever' } | { kind: 'prunable'; ttlBlocks: bigint };
      contentType?: string;
    }
  | { kind: 'renewMediaBlobPin'; blobId: Uint8Array; size: number; extendBlocks: bigint }
  | { kind: 'payBlobSample'; blobId: Uint8Array; chunkIndex: number; chunkCount: number }
  | {
      kind: 'registerBlobSampleOffer';
      blobId: Uint8Array;
      chunkIndex: number;
      chunkCount: number;
      askFee: bigint;
      expiresAtHeight: bigint;
    }
  | {
      kind: 'settleBlobSampleMatch';
      blobId: Uint8Array;
      chunkIndex: number;
      chunkCount: number;
      provider: Uint8Array;
    }
  | {
      kind: 'cancelBlobSampleOffer';
      blobId: Uint8Array;
      chunkIndex: number;
    }
  | {
      kind: 'challengeBlobSampleServe';
      blobId: Uint8Array;
      chunkIndex: number;
      chunkCount: number;
      provider: Uint8Array;
    }
  | {
      kind: 'respondBlobSampleServe';
      blobId: Uint8Array;
      chunkIndex: number;
      chunkCount: number;
      challenger: Uint8Array;
      chunkHash: Uint8Array;
      chunksRoot: Uint8Array;
      siblings: Uint8Array[];
    }
  | { kind: 'submitSlashAppeal'; slashId: bigint; evidence: Uint8Array }
  | { kind: 'resolveSlashAppeal'; appealId: bigint; approved: boolean }
  | {
      kind: 'resolveSlashAppealAttested';
      appealId: bigint;
      approved: boolean;
      /** 64-byte Ed25519 ballot signature (raw `[u8; 64]`, no length prefix). */
      ballotSignature: Uint8Array;
    }
  | {
      kind: 'resolveSlashAppealBlsAggregate';
      appealId: bigint;
      approved: boolean;
      signerBitset: Uint8Array;
      /** 96-byte compressed BLS12-381 G2 aggregate signature. */
      aggregateSignature: Uint8Array;
      /** 48-byte compressed G1 pubkeys, ordered with decoded bitset. */
      signerBlsPubkeys: Uint8Array[];
    }
  | { kind: 'grantBlobDownload'; blobId: Uint8Array; grantee: Uint8Array }
  | { kind: 'revokeBlobDownload'; blobId: Uint8Array; grantee: Uint8Array }
  | {
      kind: 'reportEquivocation';
      /** Bincode bytes of `boing_primitives::EquivocationEvidence` (two `ConsensusVote`s). */
      evidence: Uint8Array;
    }
  /** Bincode of the corresponding Rust V2 evidence structure, without the payload tag. */
  | { kind: 'reportEquivocationV2'; evidence: Uint8Array }
  | { kind: 'reportLivenessV2'; evidence: Uint8Array }
  | { kind: 'governancePropose'; targetKey: string; targetValue: Uint8Array }
  | { kind: 'governanceVote'; proposalId: bigint; approve: boolean }
  | { kind: 'governanceAdvanceCooling'; proposalId: bigint }
  | {
      kind: 'reportLiveness';
      /** Bincode bytes of `boing_primitives::LivenessEvidence`. */
      evidence: Uint8Array;
    }
  | {
      kind: 'bridgeLockToBase';
      amount: bigint;
      destChainId: bigint;
      /** 20-byte EVM address. */
      destRecipient: Uint8Array;
    }
  | {
      kind: 'bridgeClaimFromBase';
      amount: bigint;
      sourceChainId: bigint;
      burnId: Uint8Array;
      burnNonce: bigint;
      recipient: Uint8Array;
      /** Bincode bytes of `boing_primitives::BridgeAttestationEvidence`. */
      evidence: Uint8Array;
    }
  | {
      kind: 'vestingCreate';
      /** 32-byte account that alone may claim. */
      beneficiary: Uint8Array;
      /** Base units locked (debited from the sender now). */
      amount: bigint;
      /** Unix seconds (block timestamp) of the first step. */
      firstUnlockTime: bigint;
      /** Seconds between steps (`VESTING_MONTH_SECS` for monthly). Ignored when `periodCount` is 1. */
      periodSecs: bigint;
      /** Number of equal steps, 1..=1200. */
      periodCount: number;
    }
  | { kind: 'vestingClaim'; scheduleId: bigint }
  | {
      kind: 'multisigCreate';
      /** 1..=16 distinct 32-byte owner accounts. */
      owners: Uint8Array[];
      /** Approvals needed, 1..=owners.length. */
      threshold: number;
    }
  | {
      kind: 'multisigPropose';
      multisig: Uint8Array;
      action: MultisigActionInput;
      /** Unix seconds; after the block time and at most 90 days later. */
      expiresAt: bigint;
    }
  | {
      kind: 'multisigApprove';
      multisig: Uint8Array;
      proposalId: bigint;
      /** `multisigActionHash(action)` of the proposal being approved (32 bytes). */
      actionHash: Uint8Array;
    }
  | {
      kind: 'bridgeSetAttestor';
      /** 32-byte Ed25519 public key that will sign the sender's bridge claims. */
      attestor: Uint8Array;
    };

function checkMultisigOwners(owners: Uint8Array[], threshold: number): void {
  if (owners.length < 1 || owners.length > MULTISIG_MAX_OWNERS) {
    throw new Error(`multisig needs 1..=${MULTISIG_MAX_OWNERS} owners`);
  }
  if (!Number.isInteger(threshold) || threshold < 1 || threshold > owners.length) {
    throw new Error('multisig threshold must be 1..=owners.length');
  }
  const seen = new Set<string>();
  for (const o of owners) {
    const k = need32(o, 'owner').join(',');
    if (seen.has(k)) throw new Error('multisig owners must be distinct');
    seen.add(k);
  }
}

/**
 * `blake3("boing.multisig.action.v1\0" ‖ bincode(action))` (Rust `multisig_action_hash`): the
 * hash `MultisigApprove` must carry. Compute it from the action you decoded and show the signer,
 * so a node that lies about the proposal can't get an approval for a different action.
 */
export function multisigActionHash(action: MultisigActionInput): Uint8Array {
  const domain = new TextEncoder().encode(MULTISIG_ACTION_HASH_DOMAIN);
  return blake3(concatBytes(domain, encodeMultisigAction(action)));
}

function encodeMultisigAction(action: MultisigActionInput): Uint8Array {
  switch (action.kind) {
    case 'transfer':
      checkValue(action.amount);
      return concatBytes(writeU32Le(0), need32(action.to, 'to'), writeU128Le(action.amount));
    case 'setOwners':
      checkMultisigOwners(action.owners, action.threshold);
      return concatBytes(
        writeU32Le(1),
        encodeVecAccountIds(action.owners),
        Uint8Array.of(action.threshold),
      );
    default: {
      const _x: never = action;
      return _x;
    }
  }
}

function need32(b: Uint8Array, what: string): Uint8Array {
  if (b.length !== 32) throw new Error(`${what} must be 32 bytes`);
  return b;
}

function yearsByte(years: number): Uint8Array {
  if (!Number.isInteger(years) || years < 1 || years > 10) throw new Error('years must be 1-10');
  return Uint8Array.of(years);
}

export function encodeTransactionPayload(payload: TransactionPayloadInput): Uint8Array {
  switch (payload.kind) {
    case 'transfer':
      checkValue(payload.amount);
      return concatBytes(
        writeU32Le(PayloadVariant.Transfer),
        payload.to,
        writeU128Le(payload.amount),
      );
    case 'contractCall':
      return concatBytes(
        writeU32Le(PayloadVariant.ContractCall),
        payload.contract,
        encodeByteVec(payload.calldata),
      );
    case 'contractCallWithValue':
      checkValue(payload.value);
      return concatBytes(
        writeU32Le(PayloadVariant.ContractCallWithValue),
        need32(payload.contract, 'contract'),
        encodeByteVec(payload.calldata),
        writeU128Le(payload.value),
      );
    case 'contractDeploy':
      return concatBytes(
        writeU32Le(PayloadVariant.ContractDeploy),
        encodeByteVec(payload.bytecode),
        encodeOptionFixed32(payload.create2Salt ?? null),
      );
    case 'contractDeployWithPurpose':
      return concatBytes(
        writeU32Le(PayloadVariant.ContractDeployWithPurpose),
        encodeByteVec(payload.bytecode),
        encodeBincodeString(payload.purposeCategory),
        encodeOptionByteVec(payload.descriptionHash ?? null),
        encodeOptionFixed32(payload.create2Salt ?? null),
      );
    case 'contractDeployWithPurposeAndMetadata':
      return concatBytes(
        writeU32Le(PayloadVariant.ContractDeployWithPurposeAndMetadata),
        encodeByteVec(payload.bytecode),
        encodeBincodeString(payload.purposeCategory),
        encodeOptionByteVec(payload.descriptionHash ?? null),
        encodeOptionString(payload.assetName ?? null),
        encodeOptionString(payload.assetSymbol ?? null),
        encodeOptionFixed32(payload.create2Salt ?? null),
      );
    case 'bond':
      checkValue(payload.amount);
      return concatBytes(writeU32Le(PayloadVariant.Bond), writeU128Le(payload.amount));
    case 'unbond':
      checkValue(payload.amount);
      return concatBytes(writeU32Le(PayloadVariant.Unbond), writeU128Le(payload.amount));
    case 'claimUnbond':
      return writeU32Le(PayloadVariant.ClaimUnbond);
    case 'qaPoolVote': {
      const voteDisc =
        payload.vote === 'allow' ? 0 : payload.vote === 'reject' ? 1 : 2;
      if (payload.subject.length !== 32) {
        throw new Error('qaPoolVote subject must be 32 bytes');
      }
      return concatBytes(
        writeU32Le(PayloadVariant.QaPoolVote),
        payload.subject,
        writeU32Le(voteDisc),
      );
    }
    case 'batch':
      validateBatchCalls(payload.calls);
      return concatBytes(
        writeU32Le(PayloadVariant.Batch),
        writeU64Le(BigInt(payload.calls.length)),
        ...payload.calls.map(encodeBatchCall),
      );
    case 'validatorRegister':
      if (payload.nodeId.length !== 32) throw new Error('validator nodeId must be 32 bytes');
      if (payload.nodeSignature.length !== 64) throw new Error('validator nodeSignature must be 64 bytes');
      return concatBytes(
        writeU32Le(PayloadVariant.ValidatorRegister),
        payload.nodeId,
        encodeByteVec(payload.nodeSignature),
      );
    case 'validatorDeregister':
      if (payload.nodeId.length !== 32) throw new Error('validator nodeId must be 32 bytes');
      return concatBytes(writeU32Le(PayloadVariant.ValidatorDeregister), payload.nodeId);
    case 'validatorUnjail':
      if (payload.nodeId.length !== 32) throw new Error('validator nodeId must be 32 bytes');
      return concatBytes(writeU32Le(PayloadVariant.ValidatorUnjail), payload.nodeId);
    case 'nameCommit':
      return concatBytes(writeU32Le(PayloadVariant.NameCommit), need32(payload.commitment, 'commitment'));
    case 'nameRegister':
      return concatBytes(
        writeU32Le(PayloadVariant.NameRegister),
        encodeBincodeString(payload.name),
        need32(payload.salt, 'salt'),
        need32(payload.target, 'target'),
        yearsByte(payload.years),
      );
    case 'nameRenew':
      return concatBytes(writeU32Le(PayloadVariant.NameRenew), encodeBincodeString(payload.name), yearsByte(payload.years));
    case 'nameTransfer':
      return concatBytes(
        writeU32Le(PayloadVariant.NameTransfer),
        encodeBincodeString(payload.name),
        need32(payload.newOwner, 'newOwner'),
      );
    case 'nameSetTarget':
      return concatBytes(
        writeU32Le(PayloadVariant.NameSetTarget),
        encodeBincodeString(payload.name),
        need32(payload.target, 'target'),
      );
    case 'nameSetPrimary':
      return concatBytes(writeU32Le(PayloadVariant.NameSetPrimary), encodeOptionString(payload.name));
    case 'nameRelease':
      return concatBytes(writeU32Le(PayloadVariant.NameRelease), encodeBincodeString(payload.name));
    case 'putBlob': {
      const retention =
        payload.retention.kind === 'forever'
          ? writeU32Le(BlobRetentionVariant.Forever)
          : concatBytes(
              writeU32Le(BlobRetentionVariant.Prunable),
              writeU64Le(payload.retention.ttlBlocks),
            );
      return concatBytes(
        writeU32Le(PayloadVariant.PutBlob),
        retention,
        encodeBincodeString(payload.contentType ?? ''),
        encodeByteVec(payload.data),
      );
    }
    case 'blobAnnounce': {
      const retention =
        payload.retention.kind === 'forever'
          ? writeU32Le(BlobRetentionVariant.Forever)
          : concatBytes(
              writeU32Le(BlobRetentionVariant.Prunable),
              writeU64Le(payload.retention.ttlBlocks),
            );
      return concatBytes(
        writeU32Le(PayloadVariant.BlobAnnounce),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.size >>> 0),
        retention,
        encodeBincodeString(payload.contentType ?? ''),
      );
    }
    case 'renewMediaBlobPin':
      return concatBytes(
        writeU32Le(PayloadVariant.RenewMediaBlobPin),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.size >>> 0),
        writeU64Le(payload.extendBlocks),
      );
    case 'payBlobSample':
      return concatBytes(
        writeU32Le(PayloadVariant.PayBlobSample),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
        writeU32Le(payload.chunkCount >>> 0),
      );
    case 'registerBlobSampleOffer':
      return concatBytes(
        writeU32Le(PayloadVariant.RegisterBlobSampleOffer),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
        writeU32Le(payload.chunkCount >>> 0),
        writeU128Le(payload.askFee),
        writeU64Le(payload.expiresAtHeight),
      );
    case 'settleBlobSampleMatch':
      return concatBytes(
        writeU32Le(PayloadVariant.SettleBlobSampleMatch),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
        writeU32Le(payload.chunkCount >>> 0),
        need32(payload.provider, 'provider'),
      );
    case 'cancelBlobSampleOffer':
      return concatBytes(
        writeU32Le(PayloadVariant.CancelBlobSampleOffer),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
      );
    case 'challengeBlobSampleServe':
      return concatBytes(
        writeU32Le(PayloadVariant.ChallengeBlobSampleServe),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
        writeU32Le(payload.chunkCount >>> 0),
        need32(payload.provider, 'provider'),
      );
    case 'respondBlobSampleServe': {
      const sibs = payload.siblings;
      const parts: Uint8Array[] = [
        writeU32Le(PayloadVariant.RespondBlobSampleServe),
        need32(payload.blobId, 'blobId'),
        writeU32Le(payload.chunkIndex >>> 0),
        writeU32Le(payload.chunkCount >>> 0),
        need32(payload.challenger, 'challenger'),
        need32(payload.chunkHash, 'chunkHash'),
        need32(payload.chunksRoot, 'chunksRoot'),
        writeU64Le(BigInt(sibs.length)),
      ];
      for (const s of sibs) parts.push(need32(s, 'sibling'));
      return concatBytes(...parts);
    }
    case 'submitSlashAppeal':
      return concatBytes(
        writeU32Le(PayloadVariant.SubmitSlashAppeal),
        writeU64Le(payload.slashId),
        writeU64Le(BigInt(payload.evidence.length)),
        payload.evidence,
      );
    case 'resolveSlashAppeal':
      return concatBytes(
        writeU32Le(PayloadVariant.ResolveSlashAppeal),
        writeU64Le(payload.appealId),
        Uint8Array.of(payload.approved ? 1 : 0),
      );
    case 'resolveSlashAppealAttested': {
      if (payload.ballotSignature.length !== 64) {
        throw new Error('resolveSlashAppealAttested ballotSignature must be 64 bytes');
      }
      return concatBytes(
        writeU32Le(PayloadVariant.ResolveSlashAppealAttested),
        writeU64Le(payload.appealId),
        Uint8Array.of(payload.approved ? 1 : 0),
        payload.ballotSignature,
      );
    }
    case 'resolveSlashAppealBlsAggregate': {
      if (payload.aggregateSignature.length !== 96) {
        throw new Error('resolveSlashAppealBlsAggregate aggregateSignature must be 96 bytes');
      }
      const parts: Uint8Array[] = [
        writeU32Le(PayloadVariant.ResolveSlashAppealBlsAggregate),
        writeU64Le(payload.appealId),
        Uint8Array.of(payload.approved ? 1 : 0),
        writeU64Le(BigInt(payload.signerBitset.length)),
        payload.signerBitset,
        payload.aggregateSignature,
        writeU64Le(BigInt(payload.signerBlsPubkeys.length)),
      ];
      for (const pk of payload.signerBlsPubkeys) {
        if (pk.length !== 48) {
          throw new Error(`resolveSlashAppealBlsAggregate pubkey must be 48 bytes, got ${pk.length}`);
        }
        parts.push(pk);
      }
      return concatBytes(...parts);
    }
    case 'grantBlobDownload':
      return concatBytes(
        writeU32Le(PayloadVariant.GrantBlobDownload),
        need32(payload.blobId, 'blobId'),
        need32(payload.grantee, 'grantee'),
      );
    case 'revokeBlobDownload':
      return concatBytes(
        writeU32Le(PayloadVariant.RevokeBlobDownload),
        need32(payload.blobId, 'blobId'),
        need32(payload.grantee, 'grantee'),
      );
    case 'reportEquivocationV2':
      return concatBytes(writeU32Le(PayloadVariant.ReportEquivocationV2), payload.evidence);
    case 'reportLivenessV2':
      return concatBytes(writeU32Le(PayloadVariant.ReportLivenessV2), payload.evidence);
    case 'reportEquivocation':
      // Nested `EquivocationEvidence` is already bincode; wrap as the variant payload body.
      return concatBytes(writeU32Le(PayloadVariant.ReportEquivocation), payload.evidence);
    case 'governancePropose':
      return concatBytes(
        writeU32Le(PayloadVariant.GovernancePropose),
        encodeBincodeString(payload.targetKey),
        encodeByteVec(payload.targetValue),
      );
    case 'governanceVote':
      return concatBytes(
        writeU32Le(PayloadVariant.GovernanceVote),
        writeU64Le(payload.proposalId),
        Uint8Array.of(payload.approve ? 1 : 0),
      );
    case 'governanceAdvanceCooling':
      return concatBytes(
        writeU32Le(PayloadVariant.GovernanceAdvanceCooling),
        writeU64Le(payload.proposalId),
      );
    case 'reportLiveness':
      return concatBytes(writeU32Le(PayloadVariant.ReportLiveness), payload.evidence);
    case 'bridgeLockToBase': {
      checkValue(payload.amount);
      if (payload.destRecipient.length !== 20) throw new Error('destRecipient must be 20 bytes');
      return concatBytes(
        writeU32Le(PayloadVariant.BridgeLockToBase),
        writeU128Le(payload.amount),
        writeU64Le(payload.destChainId),
        payload.destRecipient,
      );
    }
    case 'bridgeClaimFromBase': {
      checkValue(payload.amount);
      return concatBytes(
        writeU32Le(PayloadVariant.BridgeClaimFromBase),
        writeU128Le(payload.amount),
        writeU64Le(payload.sourceChainId),
        need32(payload.burnId, 'burnId'),
        writeU64Le(payload.burnNonce),
        need32(payload.recipient, 'recipient'),
        payload.evidence,
      );
    }
    case 'vestingCreate': {
      checkValue(payload.amount);
      if (payload.amount === 0n) throw new Error('vesting amount must be > 0');
      if (
        !Number.isInteger(payload.periodCount) ||
        payload.periodCount < 1 ||
        payload.periodCount > VESTING_MAX_PERIODS
      ) {
        throw new Error(`periodCount must be 1..=${VESTING_MAX_PERIODS}`);
      }
      return concatBytes(
        writeU32Le(PayloadVariant.VestingCreate),
        need32(payload.beneficiary, 'beneficiary'),
        writeU128Le(payload.amount),
        writeU64Le(payload.firstUnlockTime),
        writeU64Le(payload.periodSecs),
        writeU32Le(payload.periodCount),
      );
    }
    case 'vestingClaim':
      return concatBytes(writeU32Le(PayloadVariant.VestingClaim), writeU64Le(payload.scheduleId));
    case 'multisigCreate':
      checkMultisigOwners(payload.owners, payload.threshold);
      return concatBytes(
        writeU32Le(PayloadVariant.MultisigCreate),
        encodeVecAccountIds(payload.owners),
        Uint8Array.of(payload.threshold),
      );
    case 'multisigPropose':
      return concatBytes(
        writeU32Le(PayloadVariant.MultisigPropose),
        need32(payload.multisig, 'multisig'),
        encodeMultisigAction(payload.action),
        writeU64Le(payload.expiresAt),
      );
    case 'multisigApprove':
      return concatBytes(
        writeU32Le(PayloadVariant.MultisigApprove),
        need32(payload.multisig, 'multisig'),
        writeU64Le(payload.proposalId),
        need32(payload.actionHash, 'actionHash'),
      );
    case 'bridgeSetAttestor':
      return concatBytes(
        writeU32Le(PayloadVariant.BridgeSetAttestor),
        need32(payload.attestor, 'attestor'),
      );
    default: {
      const _x: never = payload;
      return _x;
    }
  }
}

export interface TransactionInput {
  nonce: bigint;
  sender: Uint8Array;
  payload: TransactionPayloadInput;
  accessList: { read: Uint8Array[]; write: Uint8Array[] };
  /**
   * Optional priority tip (ledger units). `0` / omitted keeps historical wire encoding and v2
   * signing preimage. Non-zero tips use the `BOING_TX_PRIORITY` domain and append tip to the
   * signed-tx encoding (matches Rust `SignedTransaction.priority_tip`).
   */
  priorityTip?: bigint;
  /**
   * Optional declared gas limit (u64). `0` / omitted = the network default budget. Non-zero only on
   * contract calls, deploys and batches, on networks whose node reports `gas_limit_supported` in
   * `boing_simulateTransaction` (mainnet). Signed with the `BOING_TX_GAS` domain and appended after
   * the tip in the signed-tx encoding (matches Rust `SignedTransaction.gas_limit`). The sender then
   * only needs the fee for this much gas in its balance, instead of the fee for the whole budget.
   */
  gasLimit?: bigint;
}

export function encodeTransaction(tx: TransactionInput): Uint8Array {
  if (tx.sender.length !== 32) throw new Error('sender must be 32 bytes');
  return concatBytes(
    writeU64Le(tx.nonce),
    tx.sender,
    encodeTransactionPayload(tx.payload),
    encodeAccessList(tx.accessList.read, tx.accessList.write),
  );
}

/** `Signature` — serde `serialize_bytes` → u64 LE length + 64 raw bytes. */
export function encodeSignature(signature64: Uint8Array): Uint8Array {
  if (signature64.length !== 64) throw new Error('Ed25519 signature must be 64 bytes');
  return concatBytes(writeU64Le(64n), signature64);
}

export function encodeSignedTransaction(tx: TransactionInput, signature64: Uint8Array): Uint8Array {
  const tip = tx.priorityTip ?? 0n;
  const gas = tx.gasLimit ?? 0n;
  const base = concatBytes(encodeTransaction(tx), encodeSignature(signature64));
  // Match Rust `SignedTransaction` serde: tip written when tip or gas limit is non-zero, gas limit
  // written when non-zero (historical encodings unchanged).
  if (gas !== 0n) return concatBytes(base, writeU128Le(tip), writeU64Le(gas));
  if (tip === 0n) return base;
  return concatBytes(base, writeU128Le(tip));
}

/**
 * BLAKE3 hash signed by the node for `SignedTransaction` verification.
 * preimage = nonce_le || sender(32) || bincode(payload) || bincode(access_list)
 */
export function signableTransactionHash(tx: TransactionInput): Uint8Array {
  const preimage = concatBytes(
    writeU64Le(tx.nonce),
    tx.sender,
    encodeTransactionPayload(tx.payload),
    encodeAccessList(tx.accessList.read, tx.accessList.write),
  );
  return blake3(preimage);
}

/** Domain tag of the v2 (chain-bound) signing preimage. */
export const TX_SIGNING_DOMAIN_V2 = new TextEncoder().encode('BOING_TX_V2');

/** Domain tag when a non-zero priority tip is bound into the signature. */
export const TX_SIGNING_DOMAIN_PRIORITY = new TextEncoder().encode('BOING_TX_PRIORITY');

/**
 * v2 signable hash (security fix #2, cross-chain replay): BLAKE3( "BOING_TX_V2" || chain_id_le(8) ||
 * nonce_le || sender(32) || bincode(payload) || bincode(access_list) ). Matches Rust
 * `signable_transaction_hash_v2`. Required by nodes after the network's v2 activation height
 * (testnet 6913: height 900; mainnet 6914: genesis).
 */
export function signableTransactionHashV2(tx: TransactionInput, chainId: bigint | number): Uint8Array {
  const preimage = concatBytes(
    TX_SIGNING_DOMAIN_V2,
    writeU64Le(BigInt(chainId)),
    writeU64Le(tx.nonce),
    tx.sender,
    encodeTransactionPayload(tx.payload),
    encodeAccessList(tx.accessList.read, tx.accessList.write),
  );
  return blake3(preimage);
}

/**
 * Signable digest including an optional priority tip. Tip `0` == [`signableTransactionHashV2`].
 * Non-zero: BLAKE3(`BOING_TX_PRIORITY` || chain_id || nonce || sender || payload || access_list || tip_le16).
 */
export function signableTransactionHashWithTip(
  tx: TransactionInput,
  chainId: bigint | number,
  priorityTip: bigint = tx.priorityTip ?? 0n,
): Uint8Array {
  if (priorityTip === 0n) return signableTransactionHashV2(tx, chainId);
  const preimage = concatBytes(
    TX_SIGNING_DOMAIN_PRIORITY,
    writeU64Le(BigInt(chainId)),
    writeU64Le(tx.nonce),
    tx.sender,
    encodeTransactionPayload(tx.payload),
    encodeAccessList(tx.accessList.read, tx.accessList.write),
    writeU128Le(priorityTip),
  );
  return blake3(preimage);
}

/** Domain tag when a non-zero declared gas limit is bound into the signature. */
export const TX_SIGNING_DOMAIN_GAS = new TextEncoder().encode('BOING_TX_GAS');

/**
 * Signable digest including an optional tip and declared gas limit. Gas limit `0` ==
 * [`signableTransactionHashWithTip`]. Non-zero: BLAKE3(`BOING_TX_GAS` || chain_id || nonce || sender ||
 * payload || access_list || tip_le16 || gas_limit_le8). Matches Rust `signable_transaction_hash_full`.
 */
export function signableTransactionHashFull(
  tx: TransactionInput,
  chainId: bigint | number,
  priorityTip: bigint = tx.priorityTip ?? 0n,
  gasLimit: bigint = tx.gasLimit ?? 0n,
): Uint8Array {
  if (gasLimit === 0n) return signableTransactionHashWithTip(tx, chainId, priorityTip);
  const preimage = concatBytes(
    TX_SIGNING_DOMAIN_GAS,
    writeU64Le(BigInt(chainId)),
    writeU64Le(tx.nonce),
    tx.sender,
    encodeTransactionPayload(tx.payload),
    encodeAccessList(tx.accessList.read, tx.accessList.write),
    writeU128Le(priorityTip),
    writeU64Le(gasLimit),
  );
  return blake3(preimage);
}

const SIGNED_TX_SIGNATURE_TRAIL_BYTES = 8 + 64;
const SIGNED_TX_TIP_BYTES = 16;
const SIGNED_TX_GAS_BYTES = 8;

/**
 * Derives the mempool / receipt **`tx_id`** (32-byte BLAKE3) from **`0x` + bincode(`SignedTransaction`)** hex
 * returned by Boing Express after `boing_signTransaction`. Matches **`Transaction::id()`** / **`boing_getTransactionReceipt`** param
 * per [RPC-API-SPEC.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RPC-API-SPEC.md) (signable body excludes the trailing serde `Signature` block
 * and optional priority tip).
 *
 * @throws if hex is invalid or the trailing signature length field is not 64
 */
export function transactionIdFromSignedTransactionHex(signedTxHex: string): string {
  const bytes = hexToBytes(ensureHex(signedTxHex));
  if (bytes.length < SIGNED_TX_SIGNATURE_TRAIL_BYTES + 1) {
    throw new Error('Signed transaction bytes too short to derive tx_id');
  }
  const tryOffset = (sigLenOffset: number): string | null => {
    if (sigLenOffset < 1) return null;
    const dv = new DataView(bytes.buffer, bytes.byteOffset + sigLenOffset, 8);
    const sigLen = dv.getBigUint64(0, true);
    if (sigLen !== 64n) return null;
    const txBody = bytes.subarray(0, sigLenOffset);
    return bytesToHex(blake3(txBody));
  };
  // Gas-limit layout (sig, tip, gas limit), then tipped (sig, tip), then plain.
  if (bytes.length >= SIGNED_TX_SIGNATURE_TRAIL_BYTES + SIGNED_TX_TIP_BYTES + SIGNED_TX_GAS_BYTES + 1) {
    const withGas = tryOffset(
      bytes.length - SIGNED_TX_SIGNATURE_TRAIL_BYTES - SIGNED_TX_TIP_BYTES - SIGNED_TX_GAS_BYTES,
    );
    if (withGas) return withGas;
  }
  if (bytes.length >= SIGNED_TX_SIGNATURE_TRAIL_BYTES + SIGNED_TX_TIP_BYTES + 1) {
    const tipped = tryOffset(bytes.length - SIGNED_TX_SIGNATURE_TRAIL_BYTES - SIGNED_TX_TIP_BYTES);
    if (tipped) return tipped;
  }
  const untipped = tryOffset(bytes.length - SIGNED_TX_SIGNATURE_TRAIL_BYTES);
  if (!untipped) {
    throw new Error('Unexpected serde signature length field (expected 64)');
  }
  return untipped;
}
