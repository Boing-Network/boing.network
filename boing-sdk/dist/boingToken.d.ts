/**
 * First-class reference fungible token helpers -- the TypeScript twin of the `boing token` CLI
 * (`crates/boing-cli/src/token.rs`). Transactions are byte-identical to the CLI for the same
 * signer, nonce and arguments (cross-checked in `tests/boingToken.test.ts` against CLI `--dry-run`
 * vectors): Boing VM template bytecode, bincode `SignedTransaction`, Ed25519, nonce-derived token
 * address, access list = Rust `Transaction::suggested_parallel_access_list()`.
 *
 * See `docs/BOING-REFERENCE-TOKEN.md`. The template allows exactly one `mint_first` (fixed supply);
 * the first caller becomes admin. New deploys use template **v4** (v2 layout; every rejected call fails
 * the transaction instead of reporting success with nothing moved).
 */
import type { BoingClient } from './client.js';
import type { TransactionInput } from './bincode.js';
import { type Ed25519SecretKey32 } from './transactionBuilder.js';
/** QA purpose category for fungible deploys (same as CLI `TOKEN_PURPOSE`). */
export declare const BOING_TOKEN_PURPOSE = "token";
/** `TransactionPayload::MAX_ASSET_NAME_LEN` (UTF-8 bytes). */
export declare const BOING_TOKEN_MAX_NAME_BYTES = 256;
/** `TransactionPayload::MAX_ASSET_SYMBOL_LEN` (UTF-8 bytes). */
export declare const BOING_TOKEN_MAX_SYMBOL_BYTES = 32;
/** `REF_FUNGIBLE_BALANCE_XOR`: ASCII `BOING_REFFUNGIBLE_BAL1` zero-padded to 32 bytes. */
export declare const REFERENCE_FUNGIBLE_BALANCE_XOR: Uint8Array;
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
export declare const BOING_TOKEN_DEFAULT_VERSION: BoingTokenVersion;
/**
 * The version to deploy on a chain: `5` once the Blake3 opcode is active at `currentHeight`, else `4`.
 * Pass `boing_getNetworkInfo`'s `blake3_opcode_activation_height` (null = not scheduled).
 */
export declare function recommendedBoingTokenVersion(blake3ActivationHeight: bigint | number | null | undefined, currentHeight: bigint | number): BoingTokenVersion;
/** Refuse retired versions (v1 mint bug, v3 balance-key collision) for new deploys. */
export declare function assertBoingTokenDeployable(version?: BoingTokenVersion): void;
/** `REF_FUNGIBLE_ALLOWANCE_XOR`: ASCII `BOING_REFFUNGIBLE_ALW2` zero-padded to 32 bytes. */
export declare const REFERENCE_FUNGIBLE_ALLOWANCE_XOR: Uint8Array;
/** Domain ASCII `BOING_REF_FUNGIBLE_ALLOWANCE_V3` left-aligned, zero-padded to 32. */
export declare const REFERENCE_FUNGIBLE_ALLOWANCE_V3_DOMAIN_WORD: Uint8Array;
/** v2 storage key of `allowance[owner][spender]`: `(owner[0..16] ‖ spender[0..16]) ^ ALLOWANCE_XOR`. */
export declare function boingTokenAllowanceStorageKeyHex(ownerHex: string, spenderHex: string): string;
/** v3 allowance key: BLAKE3(pad32(domain) ‖ owner ‖ spender). Needs `@noble/hashes/blake3`. */
export declare function boingTokenAllowanceStorageKeyV3Hex(ownerHex: string, spenderHex: string): string;
/** Reference fungible template bytecode hex (what `boing token bytecode --version vN` prints). */
export declare function boingTokenBytecodeHex(version?: BoingTokenVersion): `0x${string}`;
/** `boing_getContractStorage` key for `holder`'s balance (`holder ^ REF_FUNGIBLE_BALANCE_XOR`). */
export declare function boingTokenBalanceStorageKeyHex(holderHex: string): string;
/** Balance slot for the token's template version (v5 hashes it; v1 to v4 use `holder ^ MASK`). */
export declare function boingTokenBalanceStorageKeyForVersionHex(holderHex: string, version?: BoingTokenVersion): string;
/** Decode a 32-byte big-endian storage word to a balance (throws if it exceeds u128). */
export declare function decodeBoingTokenBalanceWord(wordHex: string): bigint;
/** Same checks as CLI `validate_metadata`. */
export declare function validateBoingTokenMetadata(name?: string | null, symbol?: string | null): void;
export interface BuildBoingTokenDeployInput {
    nonce: bigint;
    senderHex: string;
    name?: string | null;
    symbol?: string | null;
    version?: BoingTokenVersion;
}
/** Unsigned `ContractDeployWithPurposeAndMetadata` (purpose `token`) for the reference template. */
export declare function buildBoingTokenDeployTransaction(input: BuildBoingTokenDeployInput): TransactionInput;
export interface BuildBoingTokenCallInput {
    nonce: bigint;
    senderHex: string;
    tokenHex: string;
    toHex: string;
    amount: bigint;
}
/** Unsigned one-time `mint_first(to, amount)` call. */
export declare function buildBoingTokenMintTransaction(input: BuildBoingTokenCallInput): TransactionInput;
/** Unsigned `transfer(to, amount)` call. */
export declare function buildBoingTokenTransferTransaction(input: BuildBoingTokenCallInput): TransactionInput;
/** v2: unsigned `approve(spender = toHex, amount)` call (overwrites the allowance). */
export declare function buildBoingTokenApproveTransaction(input: BuildBoingTokenCallInput): TransactionInput;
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
export interface DeployBoingTokenInput extends BoingTokenSendOptions {
    name?: string | null;
    symbol?: string | null;
    /** If > 0, a `mint_first` follows the deploy (nonce + 1). */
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
    mintTx: BoingTokenSignedTx | null;
}
/** `boing token deploy`: deploy the reference template, optionally minting the fixed supply. */
export declare function deployBoingToken(client: BoingClient | null, secretKey32: Ed25519SecretKey32, input?: DeployBoingTokenInput): Promise<DeployBoingTokenResult>;
/** `boing token mint`: one-time `mint_first` (admin only). `toHex` defaults to the signer. */
export declare function mintBoingToken(client: BoingClient | null, secretKey32: Ed25519SecretKey32, input: {
    tokenHex: string;
    toHex?: string;
    amount: bigint;
} & BoingTokenSendOptions): Promise<BoingTokenSignedTx>;
/** `boing token transfer`. */
export declare function transferBoingToken(client: BoingClient | null, secretKey32: Ed25519SecretKey32, input: {
    tokenHex: string;
    toHex: string;
    amount: bigint;
} & BoingTokenSendOptions): Promise<BoingTokenSignedTx>;
/** `boing token balance`: read a holder's balance via `boing_getContractStorage` (pass `5` for v5 tokens). */
export declare function getBoingTokenBalance(client: BoingClient, tokenHex: string, holderHex: string, version?: BoingTokenVersion): Promise<bigint>;
/** `boing token approve` (v2): let `spenderHex` pull up to `amount` (overwrites). */
export declare function approveBoingToken(client: BoingClient | null, secretKey32: Ed25519SecretKey32, input: {
    tokenHex: string;
    spenderHex: string;
    amount: bigint;
} & BoingTokenSendOptions): Promise<BoingTokenSignedTx>;
/** Allowance storage key for the token's template version (v3 uses Blake3 keys). */
export declare function boingTokenAllowanceStorageKeyForVersionHex(ownerHex: string, spenderHex: string, version?: BoingTokenVersion): string;
/** `boing token allowance [--version v3]`: read `allowance[owner][spender]` via `boing_getContractStorage`. */
export declare function getBoingTokenAllowance(client: BoingClient, tokenHex: string, ownerHex: string, spenderHex: string, version?: BoingTokenVersion): Promise<bigint>;
//# sourceMappingURL=boingToken.d.ts.map