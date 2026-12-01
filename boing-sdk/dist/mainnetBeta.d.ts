/**
 * Mainnet beta (chain **6914**) DEX rails — security review 2026-11, "Mainnet beta safety rails".
 *
 * On the beta, only native constant-product pool **v12** is deployable (v1–v11, the v1 pair
 * directory and the v1 create-and-seed factory are blocklisted by the QA registry committed at
 * genesis). v12 caps the swap fee on-chain at 100 bps (review M2). Canonical pools come from the v2
 * pool factory, which deploys only v12, pins the fee at **30 bps** and hands the fee admin to a
 * keyless sink; the v2 pair directory accepts registrations only from that factory (review H4).
 *
 * Apps should still call {@link assertMainnetBetaPool} before quoting, approving or swapping against
 * any pool id they did not read from the canonical directory.
 */
import type { BoingClient } from './client.js';
/** Boing mainnet chain id (decimal). */
export declare const BOING_MAINNET_CHAIN_ID_DECIMAL = 6914;
/** BLAKE3 of native CP pool **v12** runtime bytecode (`boing_getContractCode().code_hash`). */
export declare const MAINNET_BETA_POOL_V12_CODE_HASH: "0x6a4e84eb902d1be7766f2ee2c145a330140da9b02b2d6963cc862c1711e7ff84";
/**
 * BLAKE3 of pool **v11**. Not deployable on the beta any more (its fee admin can set a 100% fee).
 * @deprecated Use {@link MAINNET_BETA_POOL_V12_CODE_HASH}.
 */
export declare const MAINNET_BETA_POOL_V11_CODE_HASH: "0x0ef4b01c5bcb872b939cd5fb6b65f5c801bf9b2b33bd7c4beab05aadb4b8bb42";
/**
 * Keyless fee-admin sink (ASCII `NOFEEADMIN` + zero padding + `0x01`). The v2 pool factory calls
 * `set_fee_admin(MAINNET_BETA_NO_FEE_ADMIN)` on every pool it creates, so nobody can change the
 * swap fee afterwards. No private key exists for this id.
 */
export declare const MAINNET_BETA_NO_FEE_ADMIN: "0x4e4f46454541444d494e00000000000000000000000000000000000000000001";
/** Fixed beta swap fee (bps). */
export declare const MAINNET_BETA_SWAP_FEE_BPS = 30;
/** Why a pool failed the beta check (stable codes for UI copy). */
export type MainnetBetaPoolRejection = 'no_code' | 'not_pool_v12' | 'fee_admin_not_burned' | 'fee_not_30_bps';
export declare class MainnetBetaPoolError extends Error {
    readonly code: MainnetBetaPoolRejection;
    readonly pool: string;
    constructor(code: MainnetBetaPoolRejection, pool: string, detail: string);
}
/** Pure check over already-fetched values (handy for indexers and tests). */
export declare function checkMainnetBetaPoolState(input: {
    pool: string;
    codeHash: string | null;
    feeAdminWord: string;
    swapFeeBpsWord: string;
}): MainnetBetaPoolRejection | null;
/**
 * Throw {@link MainnetBetaPoolError} unless `pool` is a v12 pool with a burned fee admin and a 30 bps
 * fee. Call it on chain 6914 only (see {@link isMainnetBetaChain}).
 */
export declare function assertMainnetBetaPool(client: BoingClient, pool: string): Promise<void>;
/** True for chain 6914 given as a number, decimal string or `0x` hex. */
export declare function isMainnetBetaChain(chainId: number | bigint | string): boolean;
//# sourceMappingURL=mainnetBeta.d.ts.map