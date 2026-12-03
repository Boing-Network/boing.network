import { CANONICAL_BOING_TESTNET_CUSTODY_ROUTER_HEX } from "@boing-network/boing-sdk";

/**
 * Boing Network Hub — URL for the embedded Testnet site.
 * Point to production by default; override with env for staging/local.
 *
 * - Network: testnet ecosystem for now; later can be a general network hub.
 */

export const HUB_APP_URLS = {
  /** Testnet ecosystem (for now); later: general network hub for users */
  network: import.meta.env.VITE_NETWORK_URL ?? "https://boing.network/testnet",
} as const;

/**
 * Public chain RPC used by the built-in Observer, Wallet and Finance screens.
 * Override with VITE_CHAIN_RPC_URL (e.g. a local node at http://127.0.0.1:8545).
 */
export const CHAIN_RPC_URL: string =
  (import.meta.env.VITE_CHAIN_RPC_URL as string | undefined) ?? "https://testnet-rpc.boing.network";

/**
 * Wrapped native BOING used by the DEX (Finance shows it as plain "BOING" and wraps / unwraps
 * automatically). Same canonical testnet id as boing.finance; override with VITE_WBOING.
 */
export const WBOING_HEX: string = (
  (import.meta.env.VITE_WBOING as string | undefined) ??
  "0x35555ffee114ba1698dcb6cd5f6d0ce56bf264dc6f386991c00cab22020d9c55"
).toLowerCase();

/** Custody router for token/token pool swaps (canonical testnet router; override with VITE_CUSTODY_ROUTER). */
export const CUSTODY_ROUTER_HEX: string = (
  (import.meta.env.VITE_CUSTODY_ROUTER as string | undefined) ?? CANONICAL_BOING_TESTNET_CUSTODY_ROUTER_HEX
).toLowerCase();

export type HubView = "home" | "observer" | "express" | "finance" | "network" | "qa";

/** App version (from package.json via Vite define) */
export const APP_VERSION =
  (import.meta.env.VITE_APP_VERSION as string | undefined) ?? "0.1.0";
