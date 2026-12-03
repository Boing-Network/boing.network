import { walletErrorText, walletApi, type WalletAccount } from "./wallet";

/**
 * Client for the Boing testnet portal API (boing.network `/api/portal`, `/api/passport`, `/api/quests`).
 * The Hub proves account ownership with wallet signatures (Ed25519 over BLAKE3 of the message, the
 * same scheme Boing Express uses), so there is no session: every write carries a fresh
 * "Authorize Boing Portal" message bound to a server nonce.
 */

export const PORTAL_URL: string = ((import.meta.env.VITE_PORTAL_URL as string | undefined) ?? "https://boing.network").replace(
  /\/+$/,
  "",
);

/** Origin named in signed portal messages: the Hub's webview origin (on Windows), never the website's. */
export const PORTAL_SIGN_ORIGIN = "http://tauri.localhost";

export type PortalRole = "user" | "developer" | "node_operator";

export const ROLE_LABELS: Record<PortalRole, string> = {
  user: "Community user",
  developer: "Developer",
  node_operator: "Validator / node operator",
};

export type QuestCompletion = {
  quest_id: string;
  submitted_at: string;
  verified_at: string | null;
  verification_status: string;
};

export type PortalDapp = { contract_hex: string; name: string | null; registered_at: string };

export type PortalAccount =
  | { registered: false }
  | {
      registered: true;
      account_id_hex: string;
      role: PortalRole;
      tracks: PortalRole[];
      node_multiaddr: string | null;
      created_at: string;
      dapps?: PortalDapp[];
      quest_completions: QuestCompletion[];
    };

export class PortalError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code?: string,
  ) {
    super(message);
  }
}

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`${PORTAL_URL}${path}`, {
      ...init,
      headers: { Accept: "application/json", ...(init?.body ? { "Content-Type": "application/json" } : {}), ...init?.headers },
    });
  } catch {
    throw new PortalError(`Couldn't reach the testnet portal (${PORTAL_URL}). Check your connection and try again.`, 0);
  }
  let body: { ok?: boolean; message?: string; error_code?: string } & Record<string, unknown>;
  try {
    body = await res.json();
  } catch {
    throw new PortalError(`The portal answered with an unexpected response (HTTP ${res.status}).`, res.status);
  }
  if (!res.ok || body.ok === false) {
    if (res.status === 429) throw new PortalError("Too many requests. Wait a minute and try again.", 429, "rate_limited");
    throw new PortalError(body.message || `The portal returned HTTP ${res.status}.`, res.status, body.error_code);
  }
  return body as T;
}

export function portalErrorText(e: unknown): string {
  if (e instanceof PortalError) return e.message;
  if (typeof e === "string") return walletErrorText(e);
  return e instanceof Error ? e.message : String(e);
}

const post = <T>(path: string, body: unknown) => api<T>(path, { method: "POST", body: JSON.stringify(body) });

async function nonce(): Promise<string> {
  const r = await api<{ nonce: string }>(`/api/portal/auth/nonce?origin=${encodeURIComponent(PORTAL_SIGN_ORIGIN)}`);
  return r.nonce;
}

/** The exact text the portal's ownership check parses (functions/api/portal/_lib/ownership.js). */
export function authorizeMessage(action: string, accountHex: string, timestamp: string, nonceValue: string): string {
  return [
    "Authorize Boing Portal",
    `Action: ${action}`,
    `Account: ${accountHex.toLowerCase()}`,
    `Origin: ${PORTAL_SIGN_ORIGIN}`,
    `Timestamp: ${timestamp}`,
    `Nonce: ${nonceValue}`,
  ].join("\n");
}

/** A one-time ownership proof for `action` (portal_update, quest_submit, dapp_register, …). */
export async function authorize(account: WalletAccount, action: string): Promise<{ message: string; signature: string }> {
  const message = authorizeMessage(action, account.address, new Date().toISOString(), await nonce());
  const { signature } = await walletApi.signMessage(account.index, message);
  return { message, signature };
}

export function getPortalAccount(accountHex: string): Promise<PortalAccount> {
  return api<PortalAccount>(`/api/portal/me?account_id_hex=${encodeURIComponent(accountHex.toLowerCase())}`);
}

export type RegisterInput = {
  role: PortalRole;
  email?: string;
  discord_handle?: string;
  github_username?: string;
  node_multiaddr?: string;
};

/** Register `account` (or update it, with a signed proof, when it is already registered). */
export async function registerAccount(
  account: WalletAccount,
  input: RegisterInput,
  existing: boolean,
): Promise<{ updated?: boolean }> {
  const proof = existing ? await authorize(account, "portal_update") : {};
  const clean = Object.fromEntries(Object.entries(input).map(([k, v]) => [k, typeof v === "string" ? v.trim() : v]));
  return post("/api/portal/register", { account_id_hex: account.address.toLowerCase(), ...clean, ...proof });
}

export type PortalProfile = Extract<PortalAccount, { registered: true }> & {
  email: string | null;
  discord_handle: string | null;
  github_username: string | null;
};

/** Wallet sign-in: returns the account's full record, including the contact fields `me` hides. */
export async function signIn(account: WalletAccount): Promise<PortalProfile> {
  const message = [
    "Sign in to Boing Portal",
    `Origin: ${PORTAL_SIGN_ORIGIN}`,
    `Timestamp: ${new Date().toISOString()}`,
    `Nonce: ${await nonce()}`,
  ].join("\n");
  const { signature } = await walletApi.signMessage(account.index, message);
  return post<PortalProfile>("/api/portal/auth/sign-in", { account_id_hex: account.address.toLowerCase(), message, signature });
}

export type CommunityDapp = PortalDapp & { owner_account_hex: string | null };

/** Every dApp registered on the testnet portal, newest first. */
export async function listDapps(): Promise<CommunityDapp[]> {
  const r = await api<{ dapps?: CommunityDapp[] }>("/api/portal/dapps");
  return r.dapps ?? [];
}

/**
 * Register (or rename) a contract as the account's testnet dApp. The portal requires the
 * account's current role to be Developer and a `dapp_register` ownership proof.
 */
export async function registerDapp(
  account: WalletAccount,
  contractHex: string,
  name: string,
): Promise<{ updated?: boolean }> {
  const proof = await authorize(account, "dapp_register");
  return post("/api/portal/dapps", {
    contract_hex: contractHex.trim().toLowerCase(),
    owner_account_hex: account.address.toLowerCase(),
    name: name.trim() || null,
    ...proof,
  });
}
