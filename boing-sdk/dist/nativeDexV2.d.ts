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
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX, NATIVE_CP_POOL_V12_BYTECODE_HEX, NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX } from './defaultNativeDexV2BytecodeHex.js';
import { type BuildBatchCall } from './transactionBuilder.js';
export { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX, NATIVE_CP_POOL_V12_BYTECODE_HEX, NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX, };
/** `create_pool(token_a, token_b, directory)` selector (`0xC1`). */
export declare const SELECTOR_NATIVE_DEX_CREATE_POOL_V2 = 193;
/** Highest swap fee a v12 pool accepts (bps). */
export declare const NATIVE_CP_POOL_V12_MAX_FEE_BPS = 100;
/** Swap fee every v2-factory pool is created with (bps). */
export declare const NATIVE_DEX_V2_POOL_FEE_BPS = 30;
/** CREATE2 salt for the v2 pool factory (`NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT`). */
export declare const NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT_HEX: string;
/** CREATE2 salt for the v2 directory (`NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT`). */
export declare const NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT_HEX: string;
/** CREATE2 salt for pool v12 deployed directly (`NATIVE_CP_POOL_CREATE2_SALT_V12`). */
export declare const NATIVE_CP_POOL_CREATE2_SALT_V12_HEX: string;
/** `Log3` topic0 after `create_pool` (topic1 = token_a, topic2 = token_b, data = pool). */
export declare const NATIVE_DEX_POOL_FACTORY_V2_TOPIC_HEX: string;
/** Keyless fee-admin sink (`NOFEEADMIN` + zero padding + `0x01`); no key exists for it. */
export declare const NATIVE_CP_NO_FEE_ADMIN_HEX: "0x4e4f46454541444d494e00000000000000000000000000000000000000000001";
/** CREATE2 salt the v2 factory uses for an unordered token pair (`token_a ^ token_b ^ domain`). */
export declare function nativeDexV2PoolSaltHex(tokenAHex: string, tokenBHex: string): `0x${string}`;
/** Canonical pool AccountId for `(token_a, token_b)` created by `factory` (order-independent). */
export declare function predictNativeDexV2PoolAddress(factoryHex: string, tokenAHex: string, tokenBHex: string): string;
/**
 * Pool factory v2 bytecode whose `create_pool` accepts only `creatorHex` (Rust
 * `native_dex_pool_factory_v2_bytecode_for`). {@link NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX} is the
 * build for the keyless `PROTOCOL_TREASURY`, which nobody can sign for, so a deployed factory must
 * use this with a real key (on mainnet beta: the genesis `treasury` key).
 */
export declare function nativeDexPoolFactoryV2BytecodeHexFor(creatorHex: string): `0x${string}`;
/**
 * Pool factory v2 AccountId when deployed by `deployerHex` with the canonical salt. Pass
 * `creatorHex` (normally the deployer) for a usable factory; without it this predicts the
 * keyless-treasury build, which can create no pools.
 */
export declare function predictNativeDexPoolFactoryV2Address(deployerHex: string, creatorHex?: string): string;
/** `create_pool(token_a, token_b, directory)` calldata (128 bytes). */
export declare function encodeNativeDexCreatePoolV2Calldata(tokenAHex: string, tokenBHex: string, directoryHex: string): Uint8Array;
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
    wrap?: {
        contractHex: string;
        calldata: Uint8Array;
        value: bigint;
    } | null;
    nonce?: bigint;
};
/** One-approval Batch calls: optional wrap → approve A/B to the predicted pool → create_pool → add_liquidity. */
export declare function buildCreatePoolV2BatchCalls(input: CreatePoolV2BatchInput): {
    poolHex: string;
    calls: BuildBatchCall[];
};
/** Full Batch transaction input for Express / signSimulateSubmit. */
export declare function buildCreatePoolV2BatchTransaction(input: CreatePoolV2BatchInput): {
    poolHex: string;
    tx: TransactionInput;
};
//# sourceMappingURL=nativeDexV2.d.ts.map