import {
  discoverBoingCustodyPools,
  getBoingTokenBalanceAnyLayout,
  type BoingClient,
  type BoingCustodyPool,
  LEGACY_CANONICAL_BOING_TESTNET_BOING_TOKEN_HEX,
  LEGACY_CANONICAL_BOING_TESTNET_USDC_TOKEN_HEX,
  LEGACY_CANONICAL_BOING_TESTNET_WBOING_V1_HEX,
} from "@boing-network/boing-sdk";
import { WBOING_HEX } from "../config";

/**
 * Pure helpers for the built-in Finance screens (ported from boing.finance `services/boingSwapQuote.js`).
 *
 * The UI never shows wBOING: it appears as native "BOING", and swaps wrap / unwrap it inside one signed
 * batch (`planBoingNativeSwap`). Other pools are custody pools swapped through the custody router.
 */

export const BOING_DECIMALS = 18;
/** Keep this much native BOING back on "Max" so the network fee can still be paid. */
export const NATIVE_FEE_RESERVE = 10n ** 18n;

export type DexToken = { id: string; symbol: string; name: string; decimals: number; native: boolean };
export type DexPool = BoingCustodyPool;

const norm = (h: string | null | undefined): string => (typeof h === "string" ? h.trim().toLowerCase() : "");

export const isNativeBoingId = (id: string | null | undefined): boolean => norm(id) === WBOING_HEX;

/** Fallback labels for canonical testnet tokens when the directory has no metadata. */
export const KNOWN_TOKENS: Record<string, { symbol: string; name: string; native?: boolean; decimals?: number }> = {
  [WBOING_HEX]: { symbol: "BOING", name: "Boing (native)", native: true, decimals: BOING_DECIMALS },
  "0x9e706286bd09cfbdcc665ff13977ef53e2c2a99ab3f7eb9c05983b22b3c32014": { symbol: "USDC", name: "USD Coin (test)" },
  "0xcd38b806cb44ce38b2f19f61fbf25aec32e1988d196fee4887c759f5f8cbc2f3": { symbol: "tBOING", name: "Boing Token (test)" },
};

/** Directory labels are often synthetic ("0x6676f971…a75e9"); never show those. */
export function cleanLabel(v: unknown): string {
  const t = typeof v === "string" ? v.trim() : "";
  if (!t || /0x[0-9a-f]{4,}/i.test(t) || /^[0-9a-f]{16,}$/i.test(t)) return "";
  return t;
}

export type DirectoryEntry = { id: string; symbol?: string; name?: string };

/** Every token traded in `pools`, labelled from known tokens, then the directory, never raw hex. */
export function tokenList(pools: readonly DexPool[], directory: readonly DirectoryEntry[] = []): DexToken[] {
  const byId = new Map(directory.map((d) => [norm(d.id), d]));
  const out = new Map<string, DexToken>();
  for (const p of pools) {
    for (const [hex, dec] of [
      [p.tokenAHex, p.tokenADecimals],
      [p.tokenBHex, p.tokenBDecimals],
    ] as const) {
      const id = norm(hex);
      if (!id || out.has(id)) continue;
      const known = KNOWN_TOKENS[id];
      const d = byId.get(id);
      out.set(id, {
        id,
        symbol: known?.symbol || cleanLabel(d?.symbol) || "Token",
        name: cleanLabel(d?.name) || known?.name || "Unlisted token",
        decimals: known?.decimals ?? (typeof dec === "number" ? dec : 0),
        native: Boolean(known?.native),
      });
    }
  }
  return [...out.values()].sort((a, b) => Number(b.native) - Number(a.native) || a.symbol.localeCompare(b.symbol));
}

/** Pool tokens with no usable label yet (look them up with a full `boing_getDexToken`). */
export function tokensNeedingMetadata(pools: readonly DexPool[], directory: readonly DirectoryEntry[] = []): string[] {
  const byId = new Map(directory.map((d) => [norm(d.id), d]));
  const out = new Set<string>();
  for (const p of pools) {
    for (const hex of [p.tokenAHex, p.tokenBHex]) {
      const id = norm(hex);
      if (id && !KNOWN_TOKENS[id] && !cleanLabel(byId.get(id)?.symbol)) out.add(id);
    }
  }
  return [...out];
}

export type LocalQuote = {
  amountOut: bigint;
  priceImpactBps: number;
  feeBps: number;
};

/**
 * Constant-product quote matching the custody pools (fee on input, floors):
 * inAfterFee = floor(in * (10000 - fee) / 10000); out = floor(rOut * inAfterFee / (rIn + inAfterFee)).
 */
export function quotePool(pool: DexPool, tokenInHex: string, amountIn: bigint): LocalQuote | null {
  const inIsA = norm(tokenInHex) === norm(pool.tokenAHex);
  const rIn = inIsA ? pool.reserveA : pool.reserveB;
  const rOut = inIsA ? pool.reserveB : pool.reserveA;
  const fee = BigInt(pool.feeBps ?? 30);
  if (amountIn <= 0n || rIn <= 0n || rOut <= 0n) return null;
  const aAfterFee = (amountIn * (10000n - fee)) / 10000n;
  const amountOut = aAfterFee > 0n ? (rOut * aAfterFee) / (rIn + aAfterFee) : 0n;
  const idealNum = amountIn * (10000n - fee) * rOut;
  const priceImpactBps = idealNum > 0n ? Number(((idealNum - amountOut * rIn * 10000n) * 10000n) / idealNum) : 0;
  return { amountOut, priceImpactBps, feeBps: Number(fee) };
}

/** Best direct pool for the pair: highest output for `amountIn`, or deepest when there is no amount yet. */
export function pickBestPool(
  pools: readonly DexPool[],
  tokenInHex: string,
  tokenOutHex: string,
  amountIn: bigint | null,
): { pool: DexPool; quote: LocalQuote | null } | null {
  const a = norm(tokenInHex);
  const b = norm(tokenOutHex);
  if (!a || !b || a === b) return null;
  let best: { pool: DexPool; quote: LocalQuote | null; score: bigint } | null = null;
  for (const p of pools) {
    const x = norm(p.tokenAHex);
    const y = norm(p.tokenBHex);
    if (!((x === a && y === b) || (x === b && y === a))) continue;
    const q = amountIn && amountIn > 0n ? quotePool(p, a, amountIn) : null;
    const score = q ? q.amountOut : x === a ? p.reserveB : p.reserveA;
    if (!best || score > best.score) best = { pool: p, quote: q, score };
  }
  return best && { pool: best.pool, quote: best.quote };
}

export function isNativePool(pool: DexPool | null | undefined): boolean {
  return Boolean(pool) && (isNativeBoingId(pool!.tokenAHex) || isNativeBoingId(pool!.tokenBHex));
}

/** User amount → base units for a token with `decimals`; null for empty, invalid, zero or too many decimals. */
export function parseTokenAmount(raw: string, decimals: number): bigint | null {
  const t = raw.trim().replace(/,/g, "");
  if (!t || t === "." || !/^\d*(\.\d*)?$/.test(t)) return null;
  const [w, f = ""] = t.split(".");
  if (f.length > decimals) return null;
  const n = BigInt(w || "0") * 10n ** BigInt(decimals) + BigInt((f + "0".repeat(decimals)).slice(0, decimals) || "0");
  return n > 0n ? n : null;
}

/** Base units → plain decimal string for an input field. */
export function toAmountInput(n: bigint, decimals: number): string {
  if (!decimals) return n.toString();
  const base = 10n ** BigInt(decimals);
  const f = (n % base).toString().padStart(decimals, "0").replace(/0+$/, "");
  return `${n / base}${f ? `.${f}` : ""}`;
}

function formatWhole(n: bigint): string {
  return n.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

/** Base units → "1,234.5678" (truncated to `maxFrac` digits; "<0.000001" for dust). */
export function formatTokenAmount(n: bigint | null | undefined, decimals: number, maxFrac = 6): string {
  if (n == null) return "—";
  if (!decimals) return formatWhole(n);
  const base = 10n ** BigInt(decimals);
  const w = n / base;
  const f = (n % base).toString().padStart(decimals, "0").slice(0, maxFrac).replace(/0+$/, "");
  if (w === 0n && !f && n > 0n) return `<0.${"0".repeat(Math.max(0, maxFrac - 1))}1`;
  return `${formatWhole(w)}${f ? `.${f}` : ""}`;
}

/** Output per 1 whole input token, 4 significant digits. */
export function formatRate(amountIn: bigint, amountOut: bigint, decIn: number, decOut: number): string | null {
  if (amountIn <= 0n) return null;
  const r = (Number(amountOut) / Number(amountIn)) * 10 ** (decIn - decOut);
  if (!Number.isFinite(r) || r <= 0) return null;
  if (r >= 1000) return r.toLocaleString("en-US", { maximumFractionDigits: 0 });
  if (r < 0.0001) return r.toExponential(2);
  return r.toPrecision(4).replace(/(\.\d*?)0+$/, "$1").replace(/\.$/, "");
}

export function slippageToBps(percent: number): bigint {
  if (!Number.isFinite(percent) || percent < 0) return 50n;
  return BigInt(Math.min(5000, Math.round(percent * 100)));
}

export type DexMarket = { pools: DexPool[]; tokens: DexToken[] };

/** Retired 2026-10 tokens (XOR-keyed storage, GHSA-rc7f-6m44-f4j9): pools holding them are not offered. */
const RETIRED_TOKENS = new Set(
  [
    LEGACY_CANONICAL_BOING_TESTNET_WBOING_V1_HEX,
    LEGACY_CANONICAL_BOING_TESTNET_USDC_TOKEN_HEX,
    LEGACY_CANONICAL_BOING_TESTNET_BOING_TOKEN_HEX,
  ].map((h) => h.toLowerCase()),
);

/** Swappable pools and their tokens, with directory labels for tokens the light listing leaves unnamed. */
export async function loadDexMarket(client: BoingClient): Promise<DexMarket> {
  const pools = (await discoverBoingCustodyPools(client)).filter(
    (p) => !RETIRED_TOKENS.has(p.tokenAHex.toLowerCase()) && !RETIRED_TOKENS.has(p.tokenBHex.toLowerCase()),
  );
  const missing = tokensNeedingMetadata(pools).slice(0, 25);
  const directory = (
    await Promise.all(
      missing.map((id) =>
        client
          .getDexToken(id)
          .then((r): DirectoryEntry | null => (r ? { id: r.id ?? id, symbol: r.symbol, name: r.name } : null))
          .catch(() => null),
      ),
    )
  ).filter((d): d is DirectoryEntry => d != null);
  return { pools, tokens: tokenList(pools, directory) };
}

/** Balance of `token` for `holder` in base units: native BOING from the account, others from token storage. */
export async function tokenBalance(client: BoingClient, token: DexToken, holderHex: string): Promise<bigint> {
  if (token.native) {
    const acct = await client.getAccount(holderHex);
    return BigInt(acct.balance);
  }
  return getBoingTokenBalanceAnyLayout(client, token.id, holderHex);
}
