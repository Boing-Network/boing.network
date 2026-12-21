/** Pure helpers for the status monitor (no I/O), unit-tested in test/logic.test.mjs. */

/**
 * @typedef {"up"|"degraded"|"down"|"unknown"} Status
 * @typedef {{ status: Status, latency_ms: number|null, message: string }} Result
 * @typedef {{ height: number, advanced_at: number }} ChainState
 */

export const TESTNET_CHAIN_ID = 6913;
/** Responses slower than this count as degraded. */
export const SLOW_MS = 5_000;
/** 20 BOING in base units (18 decimals): one faucet claim. */
export const FAUCET_CLAIM_BASE_UNITS = 20n * 10n ** 18n;
/** Below this the faucet is reported as running low. */
export const FAUCET_LOW_BASE_UNITS = 2_000n * 10n ** 18n;

const RANK = { unknown: 0, up: 1, degraded: 2, down: 3 };

/** @param {Status} a @param {Status} b @returns {Status} */
export function worst(a, b) {
  return RANK[a] >= RANK[b] ? a : b;
}

/** @returns {Result} */
export function slowOr(latency, status, message) {
  if (status === "up" && latency > SLOW_MS) {
    return { status: "degraded", latency_ms: latency, message: `Slow response (${(latency / 1000).toFixed(1)} s)` };
  }
  return { status, latency_ms: latency, message };
}

/** Short reason for an HTTP failure, recognising Cloudflare's own error pages. */
export function httpFailure(status, body) {
  const cf = /error code:?\s*(\d{4})/i.exec(body) ?? /Error\s+(10\d\d|52\d)\b/.exec(body);
  if (status === 530 || cf?.[1] === "1033") return `HTTP ${status}: the site's tunnel is down`;
  if (status === 502 || status === 504) return `HTTP ${status}: origin did not respond`;
  if (status === 503) return "HTTP 503: service unavailable";
  if (cf) return `HTTP ${status} (Cloudflare error ${cf[1]})`;
  return `HTTP ${status}`;
}

/** @returns {Result} */
export function evalHttp(status, body, latency) {
  if (status >= 200 && status < 400) {
    // Inspect page headings, not arbitrary mentions in documentation or JSON data.
    const maintenance = /\b(?:(?:briefly|temporarily)\s+unavailable|(?:under|scheduled)\s+maintenance|maintenance mode)\b/i;
    const text = String(body ?? "").trim();
    const headings = text.matchAll(/<(title|h1)\b[^>]*>([\s\S]*?)<\/\1\s*>/gi);
    const plainNotice = !/[<>{}\[\]]/.test(text) && text.length <= 200 && maintenance.test(text);
    if (plainNotice || Array.from(headings).some(([, , content]) =>
      maintenance.test(content.replace(/<[^>]*>|&nbsp;/gi, " ")))) {
      return { status: "degraded", latency_ms: latency, message: "Maintenance page served" };
    }
    return slowOr(latency, "up", "OK");
  }
  return { status: "down", latency_ms: latency, message: httpFailure(status, body) };
}

/** Evaluates a `boing_health` response. @returns {Result & { height: number|null }} */
export function evalRpcHealth(status, body, latency) {
  if (status < 200 || status >= 300) {
    return { status: "down", latency_ms: latency, message: httpFailure(status, body), height: null };
  }
  let j;
  try {
    j = JSON.parse(body);
  } catch {
    return { status: "down", latency_ms: latency, message: "Non-JSON response (error page?)", height: null };
  }
  if (j?.error) {
    const m = `RPC error: ${String(j.error.message ?? j.error.code ?? "unknown")}`.slice(0, 160);
    return { status: "down", latency_ms: latency, message: m, height: null };
  }
  const r = j?.result;
  const height = typeof r?.head_height === "number" ? r.head_height : null;
  if (!r || r.ok !== true) return { status: "down", latency_ms: latency, message: "boing_health reports not ok", height };
  if (r.chain_id != null && r.chain_id !== TESTNET_CHAIN_ID) {
    return { status: "down", latency_ms: latency, message: `Wrong chain id ${r.chain_id}`, height };
  }
  return { ...slowOr(latency, "up", height != null ? `Height ${height.toLocaleString("en-US")}` : "OK"), height };
}

export function ago(ms) {
  const m = Math.round(ms / 60_000);
  if (m < 1) return "under a minute ago";
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.round(h / 24)} days ago`;
}

/**
 * Chain head from successive head heights. Boing only produces a block when there are transactions,
 * so a head that stays put is normal on a quiet testnet and is NOT reported as an outage: the
 * message shows how long ago the last new block was seen instead. A head that goes backwards
 * (validator restarted on an old data dir) is reported as degraded.
 * @param {ChainState|null} prev @param {number|null} height @param {number} now
 * @returns {{ result: Result, next: ChainState|null }}
 */
export function evalChain(prev, height, now) {
  if (height == null) {
    return { result: { status: "unknown", latency_ms: null, message: "Cannot read the chain: public RPC is down" }, next: prev };
  }
  const h = height.toLocaleString("en-US");
  if (!prev || height > prev.height) {
    return {
      result: { status: "up", latency_ms: null, message: `Height ${h}, new block since the last check` },
      next: { height, advanced_at: now },
    };
  }
  if (height < prev.height) {
    return {
      result: { status: "degraded", latency_ms: null, message: `Height went back from ${prev.height.toLocaleString("en-US")} to ${h}` },
      next: { height, advanced_at: now },
    };
  }
  return {
    result: { status: "up", latency_ms: null, message: `Height ${h}, last new block ${ago(now - prev.advanced_at)}` },
    next: prev,
  };
}

/** Evaluates a `boing_getBalance` result for the faucet account. @returns {Result} */
export function evalFaucet(rpcUp, balance) {
  if (!rpcUp) return { status: "unknown", latency_ms: null, message: "Cannot read the faucet: public RPC is down" };
  const b = balance?.balance;
  if (typeof b !== "string" || !/^\d+$/.test(b)) return { status: "unknown", latency_ms: null, message: "Faucet balance unreadable" };
  const decimals = Number(balance?.decimals ?? 18);
  const base = decimals === 0 ? BigInt(b) * 10n ** 18n : BigInt(b);
  const label = `${(base / 10n ** 18n).toLocaleString("en-US")} BOING left`;
  if (base < FAUCET_CLAIM_BASE_UNITS) return { status: "down", latency_ms: null, message: `Empty: ${label}` };
  if (base < FAUCET_LOW_BASE_UNITS) return { status: "degraded", latency_ms: null, message: `Running low: ${label}` };
  return { status: "up", latency_ms: null, message: label };
}

/** @returns {"operational"|"degraded"|"partial_outage"|"major_outage"} */
export function overall(results, defs) {
  let anyDown = false;
  let anyDegraded = false;
  for (const d of defs) {
    const r = results.get(d.id);
    if (!r) continue;
    if (r.status === "down") {
      if (d.core) return "major_outage";
      anyDown = true;
    } else if (r.status === "degraded") anyDegraded = true;
  }
  if (anyDown) return "partial_outage";
  if (anyDegraded) return "degraded";
  return "operational";
}

/** UTC day key, e.g. "2026-12-07". */
export function dayKey(ms) {
  return new Date(ms).toISOString().slice(0, 10);
}

/**
 * What to do with the incident log after a tick.
 *  open:   check went from fine (up/unknown/no data) to degraded/down
 *  update: an open incident got worse (degraded -> down)
 *  close:  check is up again
 */
export function incidentAction(open, now) {
  const bad = now === "down" || now === "degraded";
  if (!open) return bad ? { kind: "open" } : { kind: "none" };
  if (now === "up") return { kind: "close" };
  if (bad && worst(open.status, now) !== open.status) return { kind: "update", status: now };
  return { kind: "none" };
}

/** Uptime as a fraction of known samples; degraded counts as up. null when there is no data. */
export function uptime(row) {
  const known = row.up + row.degraded + row.down;
  return known === 0 ? null : (row.up + row.degraded) / known;
}
