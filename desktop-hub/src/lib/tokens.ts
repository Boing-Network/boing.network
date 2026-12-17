import { getBoingTokenBalanceAnyLayout, type BoingClient, type DexTokenListPage } from "@boing-network/boing-sdk";
import { WBOING_HEX } from "../config";
import { KNOWN_TOKENS, cleanLabel } from "./dex";

/**
 * Fungible token holdings for the Wallet, following Boing Express: candidates are the user's
 * watched tokens, the canonical testnet tokens and the node's DEX token directory (a few pages);
 * each balance is read from token storage. Zero balances are hidden unless the token is watched.
 */

export type TokenHolding = {
  id: string;
  symbol: string;
  name: string;
  decimals: number;
  balance: bigint;
  watched: boolean;
};

const WATCH_KEY = "boing-hub-watched-tokens";
const HEX32 = /^0x[0-9a-f]{64}$/;
const DIRECTORY_PAGES = 4;
const PAGE_LIMIT = 50;
const CONCURRENCY = 8;

export function normalizeTokenId(raw: string): string | null {
  const t = raw.trim().toLowerCase();
  const hex = t.startsWith("0x") ? t : `0x${t}`;
  return HEX32.test(hex) ? hex : null;
}

export function watchedTokens(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(WATCH_KEY) ?? "[]") as unknown;
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && HEX32.test(x)) : [];
  } catch {
    return [];
  }
}

export function setWatched(id: string, watched: boolean): void {
  const cur = new Set(watchedTokens());
  if (watched) cur.add(id);
  else cur.delete(id);
  localStorage.setItem(WATCH_KEY, JSON.stringify([...cur]));
}

type Meta = { symbol?: string; name?: string; decimals?: number | null };

async function mapLimit<T, R>(items: T[], limit: number, fn: (x: T) => Promise<R>): Promise<R[]> {
  const out: R[] = new Array(items.length);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const i = next++;
      out[i] = await fn(items[i]);
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker));
  return out;
}

/** Labels and decimals for one token: canonical list, then `boing_getTokenMetadata`, then the DEX directory. */
export async function tokenMetadata(client: BoingClient, id: string): Promise<Meta> {
  const meta = await client.getTokenMetadata(id).catch(() => null);
  if (meta && (cleanLabel(meta.symbol) || meta.decimals != null)) {
    return { symbol: meta.symbol ?? undefined, name: meta.name ?? undefined, decimals: meta.decimals };
  }
  const dex = await client.getDexToken(id).catch(() => null);
  return dex ? { symbol: dex.symbol, name: dex.name, decimals: dex.decimals } : {};
}

function label(id: string, meta: Meta | undefined): Pick<TokenHolding, "symbol" | "name" | "decimals"> {
  const known = KNOWN_TOKENS[id];
  if (id === WBOING_HEX) return { symbol: "wBOING", name: "Wrapped BOING", decimals: 18 };
  return {
    symbol: known?.symbol || cleanLabel(meta?.symbol) || "Token",
    name: cleanLabel(meta?.name) || known?.name || "Unlisted token",
    // Reference fungible templates count whole units; the node reports 0 for them.
    decimals: known?.decimals ?? meta?.decimals ?? 0,
  };
}

export async function loadTokenHoldings(client: BoingClient, holderHex: string): Promise<TokenHolding[]> {
  const watched = new Set(watchedTokens());
  const meta = new Map<string, Meta>();
  const candidates = new Set<string>([...watched, ...Object.keys(KNOWN_TOKENS)]);

  let cursor: string | null = null;
  for (let page = 0; page < DIRECTORY_PAGES; page++) {
    const res: DexTokenListPage | null = await client.listDexTokensPage({ cursor, limit: PAGE_LIMIT, light: true }).catch(() => null);
    if (!res) break;
    for (const t of res.tokens) {
      const id = normalizeTokenId(t.id);
      if (!id) continue;
      candidates.add(id);
      meta.set(id, { symbol: t.symbol, name: t.name, decimals: t.decimals });
    }
    cursor = res.nextCursor;
    if (!cursor) break;
  }

  const ids = [...candidates];
  const balances = await mapLimit(ids, CONCURRENCY, (id) => getBoingTokenBalanceAnyLayout(client, id, holderHex).catch(() => null));
  const held = ids.filter((id, i) => watched.has(id) || (balances[i] ?? 0n) > 0n);

  // Light directory rows carry placeholder labels: fetch real metadata for the tokens we show.
  await mapLimit(
    held.filter((id) => !KNOWN_TOKENS[id] && !cleanLabel(meta.get(id)?.symbol)),
    CONCURRENCY,
    async (id) => {
      const m = await tokenMetadata(client, id);
      meta.set(id, { ...meta.get(id), ...m });
    },
  );

  return held
    .map((id) => ({ id, ...label(id, meta.get(id)), balance: balances[ids.indexOf(id)] ?? 0n, watched: watched.has(id) }))
    .sort((a, b) => Number(b.balance > 0n) - Number(a.balance > 0n) || a.symbol.localeCompare(b.symbol));
}
