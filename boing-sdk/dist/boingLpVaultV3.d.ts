/**
 * LP vault v3: the LP vault v2 runtime with the pairing (`pool`, `token_a`, `token_b`) **written by the
 * deploy itself** (init code) and no `configure` entry point, so nobody can pair a fresh vault before its
 * deployer does. Calldata, storage keys, logs and the deposit / withdraw / transfer flows are the same as
 * v2, so every `*BoingLpVaultV2*` call / quote / state helper works on a v3 vault unchanged.
 * Mirrors `crates/boing-execution/src/native_lp_vault_v3.rs` (see `tests/boingLpVaultV3.test.ts`).
 */
import type { TransactionInput } from './bincode.js';
import type { BoingClient } from './client.js';
import { NATIVE_LP_VAULT_V3_INIT_TAIL_HEX } from './defaultNativeCpPoolBytecodeHex.js';
import { type BoingLpVaultV2Config } from './boingLpVaultV2.js';
export { NATIVE_LP_VAULT_V3_INIT_TAIL_HEX };
/** Same bytes as `NATIVE_LP_VAULT_V3_CREATE2_SALT`. */
export declare const BOING_LP_VAULT_V3_CREATE2_SALT: Uint8Array<ArrayBufferLike>;
/** Init log topic0 (`topic1` = deployer, data = `pool ‖ token_a ‖ token_b`). */
export declare const BOING_LP_VAULT_V3_TOPIC_CREATED_HEX: string;
/** v3 vaults use the v2 config shape (vault + its pairing). */
export type BoingLpVaultV3Config = BoingLpVaultV2Config;
export type BoingLpVaultV3Pairing = {
    poolHex: string;
    tokenAHex: string;
    tokenBHex: string;
};
/** Deploy payload `0xfd ‖ 0x7f pool ‖ 0x7f token_a ‖ 0x7f token_b ‖ tail` (deploy with purpose `dapp`). */
export declare function boingLpVaultV3DeployBytecode(p: BoingLpVaultV3Pairing): Uint8Array;
/** Vault address for `deployerHex` with the v3 CREATE2 salt. Unique per (deployer, pool, token_a, token_b). */
export declare function predictBoingLpVaultV3Address(deployerHex: string, p: BoingLpVaultV3Pairing): string;
/**
 * CREATE2 deploy of a vault already paired with `pool` / `token_a` / `token_b`. One transaction, nothing to
 * configure afterwards. Returns the tx and the vault address it creates.
 */
export declare function buildBoingLpVaultV3DeployTransaction(input: BoingLpVaultV3Pairing & {
    nonce: bigint;
    senderHex: string;
}): {
    tx: TransactionInput;
    vaultHex: string;
};
/**
 * `true` if `vaultHex` is exactly the v3 vault that `deployerHex` gets for this pairing. A match proves the
 * code and the pairing (both are in the CREATE2 preimage), so a frontend can trust a vault address offline.
 */
export declare function isBoingLpVaultV3For(vaultHex: string, deployerHex: string, p: BoingLpVaultV3Pairing): boolean;
/** On-chain pairing + total shares (same storage layout as v2; `configured` is set by the deploy). */
export declare const getBoingLpVaultV3State: (client: BoingClient, vaultHex: string) => Promise<{
    configured: boolean;
    poolHex: string;
    tokenAHex: string;
    tokenBHex: string;
    totalShares: bigint;
}>;
//# sourceMappingURL=boingLpVaultV3.d.ts.map