import { CANONICAL_BOING_TESTNET_CUSTODY_ROUTER_HEX } from "@boing-network/boing-sdk";

/**
 * Public chain RPC used by the built-in Observer, Wallet, Finance and Testnet screens.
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
  "0x49684ab3d12775ff7cb6d0dbf96c70a6e78534d2deb7a7e0babd12d94988f799"
).toLowerCase();

/** Custody router for token/token pool swaps (canonical testnet router; override with VITE_CUSTODY_ROUTER). */
export const CUSTODY_ROUTER_HEX: string = (
  (import.meta.env.VITE_CUSTODY_ROUTER as string | undefined) ?? CANONICAL_BOING_TESTNET_CUSTODY_ROUTER_HEX
).toLowerCase();

export type HubView = "home" | "observer" | "express" | "finance" | "network" | "validator" | "qa";

/** App version (from package.json via Vite define) */
export const APP_VERSION =
  (import.meta.env.VITE_APP_VERSION as string | undefined) ?? "0.1.0";
