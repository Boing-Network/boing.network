import { formatNativeAmount, nativeDecimalsAt, type NetworkInfo } from "@boing-network/boing-sdk";

/** `0x1234…abcd` for long hex ids; short values are returned unchanged. */
export function shortHex(hex: string, head = 6, tail = 4): string {
  const h = hex.startsWith("0x") ? hex : `0x${hex}`;
  if (h.length <= 2 + head + tail + 1) return h;
  return `${h.slice(0, 2 + head)}…${h.slice(-tail)}`;
}

/** Normalize a 32-byte hex id to lowercase `0x…` form. */
export function normHex(hex: string): string {
  const h = hex.trim().toLowerCase();
  return h.startsWith("0x") ? h : `0x${h}`;
}

/** "12s ago", "5m ago", "3h ago", "2d ago" from a unix timestamp in seconds. */
export function timeAgo(unixSecs: number, nowMs: number = Date.now()): string {
  const diff = Math.max(0, Math.floor(nowMs / 1000 - unixSecs));
  if (diff < 60) return `${diff}s ago`;
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
  if (diff < 86_400) return `${Math.floor(diff / 3600)}h ago`;
  return `${Math.floor(diff / 86_400)}d ago`;
}

export function formatTimestamp(unixSecs: number): string {
  if (!unixSecs) return "—";
  return new Date(unixSecs * 1000).toLocaleString();
}

/**
 * Format a ledger amount committed at `height` as BOING. The ledger switched from whole BOING to
 * 18-decimal base units at `native_currency.base_units_from_height`, so the height matters.
 */
export function formatBoingAt(
  raw: string | bigint | number | null | undefined,
  info: NetworkInfo | null,
  height: number,
  maxFractionDigits = 6,
): string {
  if (raw == null || raw === "") return "—";
  try {
    const decimals = nativeDecimalsAt(info?.native_currency ?? null, height);
    return formatNativeAmount(raw, decimals, { maxFractionDigits });
  } catch {
    return String(raw);
  }
}

export type SearchTarget =
  | { kind: "block"; height: number }
  | { kind: "hash"; hex: string }
  | { kind: "name"; name: string }
  | { kind: "invalid"; reason: string };

/**
 * Classify what the user typed in the Observer search box. A 32-byte hex value is ambiguous
 * (transaction id, block hash or account), so it comes back as `hash` and is resolved by RPC.
 */
export function classifySearch(input: string): SearchTarget {
  const q = input.trim();
  if (q === "") return { kind: "invalid", reason: "Type a block height, transaction id, account or name." };
  if (/^#?\d+$/.test(q)) {
    const height = Number(q.replace("#", ""));
    if (!Number.isSafeInteger(height)) return { kind: "invalid", reason: "Block height is too large." };
    return { kind: "block", height };
  }
  const hex = q.toLowerCase().replace(/^0x/, "");
  if (/^[0-9a-f]{64}$/.test(hex)) return { kind: "hash", hex: `0x${hex}` };
  if (/^[0-9a-f]+$/.test(hex) && /^0x/i.test(q)) {
    return { kind: "invalid", reason: "Ids are 32 bytes: 64 hex characters after 0x." };
  }
  if (/^[a-z0-9][a-z0-9-]*(\.boing)?$/i.test(q)) {
    const name = q.toLowerCase().endsWith(".boing") ? q.toLowerCase() : `${q.toLowerCase()}.boing`;
    return { kind: "name", name };
  }
  return { kind: "invalid", reason: "That doesn't look like a block, transaction, account or name." };
}

/** Kind and key fields of a transaction payload as the node returns it (`{ Transfer: {...} }`). */
export function describePayload(payload: unknown): { kind: string; fields: Record<string, unknown> } {
  if (payload && typeof payload === "object") {
    const keys = Object.keys(payload as Record<string, unknown>);
    if (keys.length === 1) {
      const inner = (payload as Record<string, unknown>)[keys[0]];
      return {
        kind: keys[0],
        fields: inner && typeof inner === "object" ? (inner as Record<string, unknown>) : { value: inner },
      };
    }
    if (typeof (payload as { kind?: unknown }).kind === "string") {
      const { kind, ...rest } = payload as { kind: string } & Record<string, unknown>;
      return { kind, fields: rest };
    }
  }
  if (typeof payload === "string") return { kind: payload, fields: {} };
  return { kind: "Unknown", fields: {} };
}

/** "ContractCall" → "Contract call". */
export function humanizeKind(kind: string): string {
  const words = kind
    .replace(/_/g, " ")
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}
