/**
 * High-level transaction construction + Ed25519 signing (browser/Node).
 * Produces hex `SignedTransaction` for `boing_submitTransaction`.
 */
import type { BoingClient } from './client.js';
import { type TransactionInput } from './bincode.js';
/** 32-byte Ed25519 seed / secret key (same format as Rust `SigningKey::from_bytes`). */
export type Ed25519SecretKey32 = Uint8Array;
/** Derive Boing `AccountId` hex (0x + 64 hex) from a 32-byte Ed25519 secret seed. */
export declare function senderHexFromSecretKey(secretKey32: Ed25519SecretKey32): Promise<string>;
/** Next tx nonce from chain (`boing_getAccount`). */
export declare function fetchNextNonce(client: BoingClient, senderHex: string): Promise<bigint>;
export interface BuildTransferInput {
    nonce: bigint;
    /** 32-byte account hex (must match public key of signer). */
    senderHex: string;
    toHex: string;
    amount: bigint;
    accessList?: {
        read: string[];
        write: string[];
    };
}
export declare function buildTransferTransaction(input: BuildTransferInput): TransactionInput;
export interface BuildContractCallInput {
    nonce: bigint;
    senderHex: string;
    contractHex: string;
    calldata: Uint8Array;
    accessList?: {
        read: string[];
        write: string[];
    };
}
export declare function buildContractCallTransaction(input: BuildContractCallInput): TransactionInput;
export interface BuildContractCallWithValueInput extends BuildContractCallInput {
    /** Native BOING sent with the call, in base units (1 BOING = 10^18). */
    value: bigint;
}
/**
 * Contract call carrying native BOING (`TransactionPayload::ContractCallWithValue`). The value moves
 * to the contract before it runs and is refunded if the call fails. Nodes reject it before the
 * native-value activation height (testnet 1150). Default access list: sender + contract.
 */
export declare function buildContractCallWithValueTransaction(input: BuildContractCallWithValueInput): TransactionInput;
/** One step of {@link buildBatchTransaction} (hex addresses). */
export type BuildBatchCall = {
    kind: 'transfer';
    toHex: string;
    amount: bigint;
} | {
    kind: 'contractCall';
    contractHex: string;
    calldata: Uint8Array;
}
/** Native-value rules (testnet height 1150+): sends `value` base units with the call. */
 | {
    kind: 'contractCallWithValue';
    contractHex: string;
    calldata: Uint8Array;
    value: bigint;
};
export interface BuildBatchInput {
    nonce: bigint;
    senderHex: string;
    /** 1..MAX_BATCH_CALLS steps, applied in order; any failure reverts all of them. */
    calls: BuildBatchCall[];
    /** Defaults to sender + every recipient / contract (read and write). */
    accessList?: {
        read: string[];
        write: string[];
    };
}
/**
 * Native atomic batch (`TransactionPayload::Batch`): BOING transfers and/or contract calls
 * (e.g. token `transfer`, NFT transfer calldata) under one signature and one nonce.
 * Requires nodes running the batch-capable release.
 */
export declare function buildBatchTransaction(input: BuildBatchInput): TransactionInput;
/** Domain of the keyless vesting escrow account (Rust `VESTING_ESCROW_DOMAIN`). */
export declare const VESTING_ESCROW_DOMAIN = "BOING_VESTING_ESCROW_V1";
/** Keyless account holding every locked vesting balance (Rust `vesting_escrow_account`). */
export declare function vestingEscrowAccountHex(): string;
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
    accessList?: {
        read: string[];
        write: string[];
    };
}
/** Native vesting schedule (`TransactionPayload::VestingCreate`, `docs/BOING-NATIVE-VESTING.md`). */
export declare function buildVestingCreateTransaction(input: BuildVestingCreateInput): TransactionInput;
/** Domain of multisig account ids (Rust `MULTISIG_ACCOUNT_DOMAIN`). */
export declare const MULTISIG_ACCOUNT_DOMAIN = "BOING_MULTISIG_ACCOUNT_V1";
/**
 * Account id of the multisig a `multisigCreate` tx from `creatorHex` with `creatorNonce` creates
 * (Rust `multisig_account`): BLAKE3(domain || creator || nonce LE). Nobody holds a key for it.
 */
export declare function multisigAccountId(creatorHex: string, creatorNonce: bigint): string;
/** A multisig action in hex form for the builders. */
export type MultisigActionHexInput = {
    kind: 'transfer';
    toHex: string;
    amount: bigint;
} | {
    kind: 'setOwners';
    ownersHex: string[];
    threshold: number;
};
/** `multisigCreate` (payload 46). Access list: sender + the new multisig account. */
export declare function buildMultisigCreateTransaction(input: {
    nonce: bigint;
    senderHex: string;
    ownersHex: string[];
    threshold: number;
}): TransactionInput;
/** `multisigPropose` (payload 47). Access list: sender, multisig and a transfer's recipient. */
export declare function buildMultisigProposeTransaction(input: {
    nonce: bigint;
    senderHex: string;
    multisigHex: string;
    action: MultisigActionHexInput;
    /** Unix seconds; after the block time and at most 90 days later. */
    expiresAt: bigint;
}): TransactionInput;
/** `multisigApprove` (payload 48). Access list: sender + multisig. */
export declare function buildMultisigApproveTransaction(input: {
    nonce: bigint;
    senderHex: string;
    multisigHex: string;
    proposalId: bigint;
    /**
     * The proposal's action, as shown to the signer. Its `multisigActionHash` goes into the payload,
     * and the chain refuses the approval if the stored proposal's action differs.
     */
    action: MultisigActionHexInput;
}): TransactionInput;
/** Domain of the bridge escrow account (Rust `BRIDGE_ESCROW_DOMAIN`). */
export declare const BRIDGE_ESCROW_DOMAIN = "BOING_BRIDGE_ESCROW_V1";
/** Keyless account holding escrowed BOING behind bridged supply (Rust `bridge_escrow_account`). */
export declare function bridgeEscrowAccountHex(): string;
/**
 * `BridgeSetAttestor` (tx 50): the sender (a validator, signing once with its consensus key)
 * registers the Ed25519 key that signs its bridge claims. Pass the sender's own id to go back to
 * the default.
 */
export declare function buildBridgeSetAttestorTransaction(input: {
    nonce: bigint;
    senderHex: string;
    attestorHex: string;
}): TransactionInput;
/**
 * `true` when `boing_health.rpc_surface` advertises native batch support. Older nodes omit the
 * flag (→ `false`), so callers should fall back to sequential transfers.
 */
export declare function nodeSupportsNativeBatch(health: {
    rpc_surface?: {
        tx_payload_batch?: boolean;
    } | null;
} | null | undefined): boolean;
/** Batch step cap advertised by the node, else the protocol default (16). */
export declare function nodeBatchMaxCalls(health: {
    rpc_surface?: {
        tx_batch_max_calls?: number;
    } | null;
} | null | undefined): number;
export interface BuildDeployWithPurposeInput {
    nonce: bigint;
    senderHex: string;
    bytecode: Uint8Array;
    purposeCategory: string;
    descriptionHash?: Uint8Array | null;
    create2Salt?: Uint8Array | null;
    accessList?: {
        read: string[];
        write: string[];
    };
}
export declare function buildDeployWithPurposeTransaction(input: BuildDeployWithPurposeInput): TransactionInput;
/** Signing options. `chainId` selects the v2 (chain-bound) domain; `null` forces the legacy format. */
export interface SignOptions {
    chainId?: bigint | number | null;
    /** Override `tx.priorityTip` for the signing digest (encoding still uses `tx.priorityTip`). */
    priorityTip?: bigint;
}
/**
 * Process default chain id for v2 signing (used when `SignOptions.chainId` is omitted).
 * `null` = legacy (pre-chain-id) signatures, which nodes reject after their v2 activation height.
 */
export declare function setDefaultSigningChainId(chainId: bigint | number | null): void;
export declare function getDefaultSigningChainId(): bigint | null;
/** Chain id a node advertises for v2 signing (`boing_health.tx_signing`), or `null` (older node). */
export declare function fetchSigningChainId(client: BoingClient): Promise<bigint | null>;
/** Sets the default signing chain id from the node once (no-op when a default is already set). */
export declare function configureSigningFromNode(client: BoingClient): Promise<bigint | null>;
/** Digest to sign for `tx` under `opts` (v2 when a chain id is known, else legacy). */
export declare function signingHashFor(tx: TransactionInput, opts?: SignOptions): Uint8Array;
/**
 * Attach a declared gas limit (u64). The node then reserves only the fee for this much gas up
 * front, and the tx fails out of gas past it. `0n` removes it. Prefer [`withEstimatedGasLimit`].
 */
export declare function withGasLimit(tx: TransactionInput, gasLimit: bigint): TransactionInput;
/** Payload kinds that run the VM (the only ones that may declare a gas limit). */
export declare function payloadRunsVm(tx: TransactionInput): boolean;
/**
 * Gas limit to declare for `tx`, from `boing_simulateTransaction` (`suggested_gas_limit`: gas used
 * plus 25% and 10k of headroom, capped at the network budget). `null` when the tx does not run the
 * VM, the node does not support declared limits (e.g. testnet before activation, older nodes), or
 * the simulation failed. Simulation needs no signature, so no key is used here.
 */
export declare function estimateGasLimit(client: BoingClient, tx: TransactionInput): Promise<bigint | null>;
/** `tx` with [`estimateGasLimit`] applied when the node supports it, else `tx` unchanged. */
export declare function withEstimatedGasLimit(client: BoingClient, tx: TransactionInput): Promise<TransactionInput>;
/** Attach a priority tip (ledger units) for preferred inclusion under congestion. */
export declare function withPriorityTip(tx: TransactionInput, priorityTip: bigint): TransactionInput;
/** Like `signTransactionInput`, but first adopts the node's advertised chain id (v2) when `client` is given. */
export declare function signTransactionInputForClient(client: BoingClient | null | undefined, tx: TransactionInput, secretKey32: Ed25519SecretKey32): Promise<string>;
export declare function signTransactionInput(tx: TransactionInput, secretKey32: Ed25519SecretKey32, opts?: SignOptions): Promise<string>;
/**
 * Sign with a custom async signer (e.g. hardware wallet or IPC to Boing Express).
 * Caller must ensure the signer corresponds to `tx.sender`; no verification here.
 */
export declare function signTransactionInputWithSigner(tx: TransactionInput, signHash: (hash32: Uint8Array) => Promise<Uint8Array>, opts?: SignOptions): Promise<string>;
//# sourceMappingURL=transactionBuilder.d.ts.map