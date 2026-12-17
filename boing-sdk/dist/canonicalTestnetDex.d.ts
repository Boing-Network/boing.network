/**
 * Native DEX aux ids on the current public testnet ledger (chain **6913**), verified against
 * `boing_getNetworkInfo.end_user.canonical_native_*` and the CREATE2 deploy txs (heights 2-8) on 2026-10-15.
 * Live RPC values always win; these apply only when network info is unavailable.
 *
 * **V1 ledger router** is optional (`BOING_AUX_INCLUDE_LEDGER_V1`).
 * `CANONICAL_BOING_TESTNET_NATIVE_DEX_LEDGER_ROUTER_V1_HEX` is a legacy CREATE2 prediction id and is **not** deployed on the current ledger.
 */
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_DEPLOYER_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_FACTORY_HEX: string;
/** Legacy predicted v1 — not deployed on the current testnet-rpc full-stack bundle unless aux includes v1. */
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_LEDGER_ROUTER_V1_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_LEDGER_ROUTER_V2_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_LEDGER_ROUTER_V3_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_DEX_MULTIHOP_SWAP_ROUTER_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_AMM_LP_VAULT_HEX: string;
export declare const CANONICAL_BOING_TESTNET_NATIVE_LP_SHARE_TOKEN_HEX: string;
/**
 * Public-testnet DEX set on the hashed-key templates (deployed 2026-12-17, blocks 262,548-262,566, after the
 * 260,000 Blake3 activation; replaces the 2026-10-15 set, see the LEGACY_* ids below and GHSA-rc7f-6m44-f4j9).
 * USDC and tBOING are reference fungible **v5** (fixed 1e9 supply, whole units, no decimals). Read balances
 * with version `5` (or `getBoingTokenBalanceAnyLayout`). Pools are native CP **v12** created by the pool
 * factory v2 (30 bps fee, keyless fee admin), listed in directory v2 and in the old canonical directory, and
 * swapped through the custody router below (v12 keeps v9/v10 calldata).
 */
export declare const CANONICAL_BOING_TESTNET_USDC_TOKEN_HEX: string;
export declare const CANONICAL_BOING_TESTNET_BOING_TOKEN_HEX: string;
/**
 * Display label for {@link CANONICAL_BOING_TESTNET_BOING_TOKEN_HEX}. It is a reference *contract* token, not the
 * native BOING coin, so UIs must never show it as plain "BOING".
 */
export declare const CANONICAL_BOING_TESTNET_BOING_TOKEN_SYMBOL = "tBOING";
export declare const CANONICAL_BOING_TESTNET_BOING_TOKEN_NAME = "Boing Token (test)";
/** USDC / tBOING v12 pool (token A = USDC), seeded 100k : 100k. */
export declare const CANONICAL_BOING_TESTNET_USDC_BOING_POOL_HEX: string;
/** wBOING **v2** (hashed storage keys; v1's selectors). Wallets wrap native BOING into it for swaps. */
export declare const CANONICAL_BOING_TESTNET_WBOING_HEX: string;
/** wBOING / USDC v12 pool (token A = wBOING). */
export declare const CANONICAL_BOING_TESTNET_WBOING_USDC_POOL_HEX: string;
/** wBOING / tBOING v12 pool (token A = wBOING). */
export declare const CANONICAL_BOING_TESTNET_WBOING_BOING_TOKEN_POOL_HEX: string;
/** Pool factory v2 (`native_dex_v2`): creates v12 pools only; only its deployer may create pools. */
export declare const CANONICAL_BOING_TESTNET_POOL_FACTORY_V2_HEX: string;
/** Pair directory v2: accepts registrations only from {@link CANONICAL_BOING_TESTNET_POOL_FACTORY_V2_HEX}. */
export declare const CANONICAL_BOING_TESTNET_DIRECTORY_V2_HEX: string;
/** Account that deployed the 2026-12-17 set and the only one allowed to create pools in factory v2. */
export declare const CANONICAL_BOING_TESTNET_DEX_V2_DEPLOYER_HEX: string;
/** LP vault v4 for the USDC / tBOING v12 pool (replaces LP vault v2). */
export declare const CANONICAL_BOING_TESTNET_LP_VAULT_V4_HEX: string;
/**
 * Retired 2026-10-15 set (reference fungible v2 tokens, wBOING v1, v9/v10 pools). Their XOR-keyed storage is
 * affected by GHSA-rc7f-6m44-f4j9; they stay on chain but apps should not route through them.
 */
export declare const LEGACY_CANONICAL_BOING_TESTNET_USDC_TOKEN_HEX: string;
export declare const LEGACY_CANONICAL_BOING_TESTNET_BOING_TOKEN_HEX: string;
export declare const LEGACY_CANONICAL_BOING_TESTNET_USDC_BOING_POOL_HEX: string;
export declare const LEGACY_CANONICAL_BOING_TESTNET_WBOING_V1_HEX: string;
/**
 * Custody router v1 (`boing pool router-deploy`, block 97) for v8/v9 pools such as the USDC/BOING pool:
 * pulls the input with `transfer_from` and chains 1..=4 `swap_to` hops (see `routeBoingSwap`).
 * Stateless: the pool is passed per call. The ledger routers v2/v3 and multihop router above only drive
 * ledger-only (v1..v7) pools and cannot route the v9 pool.
 */
export declare const CANONICAL_BOING_TESTNET_CUSTODY_ROUTER_HEX: string;
/**
 * **Retired** (GHSA-93wf-cgv7-7rw6): use {@link CANONICAL_BOING_TESTNET_LP_VAULT_V4_HEX}.
 * LP vault v2 for the legacy USDC/BOING v9 pool (`scripts/lp-vault-v2-testnet.mjs deploy`, blocks 101-102): deposit both
 * tokens -> add_liquidity -> vault shares (1:1 with LP); withdraw burns shares and the pool pays the user.
 * Configured once to (USDC/BOING pool, USDC, BOING). See `docs/NATIVE-LP-VAULT-V2.md` and `boingLpVaultV2.ts`.
 */
export declare const CANONICAL_BOING_TESTNET_LP_VAULT_V2_HEX: string;
//# sourceMappingURL=canonicalTestnetDex.d.ts.map