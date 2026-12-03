/**
 * Boing Network Hub — URLs for embedded ecosystem apps.
 * Point to production by default; override with env for staging/local.
 *
 * - Wallet: same app as the boing.express Chrome extension (web build).
 * - Network: testnet ecosystem for now; later can be a general network hub.
 */

export const HUB_APP_URLS = {
  /** Same wallet as the Chrome extension — boing.express web app */
  express: import.meta.env.VITE_EXPRESS_URL ?? "https://boing.express",
  finance: import.meta.env.VITE_FINANCE_URL ?? "https://boing.finance",
  /** Testnet ecosystem (for now); later: general network hub for users */
  network: import.meta.env.VITE_NETWORK_URL ?? "https://boing.network/testnet",
} as const;

/**
 * Public chain RPC used by the built-in Observer, Wallet and Finance screens.
 * Override with VITE_CHAIN_RPC_URL (e.g. a local node at http://127.0.0.1:8545).
 */
export const CHAIN_RPC_URL: string =
  (import.meta.env.VITE_CHAIN_RPC_URL as string | undefined) ?? "https://testnet-rpc.boing.network";

export type HubView = "home" | "observer" | "express" | "finance" | "network" | "qa";

/** App version (from package.json via Vite define) */
export const APP_VERSION =
  (import.meta.env.VITE_APP_VERSION as string | undefined) ?? "0.1.0";
