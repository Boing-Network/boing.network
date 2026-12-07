/**
 * Boing status monitor (Cloudflare Worker `boing-status`, https://status.boing.network).
 *
 * Runs on Cloudflare, not on our own server, so it keeps reporting when the server (validator,
 * RPC, websites) is down. A cron tick probes every check in src/checks.ts and stores the results
 * in D1; HTTP serves them:
 *   GET /           status page (HTML, reads /v1/status)
 *   GET /v1/status  JSON feed (CORS open), used by boing.finance/status and boing.network
 *   GET /v1/health  liveness of the monitor itself
 */
import { connect } from "cloudflare:sockets";
import { CHECKS, GROUPS, type CheckDef } from "./checks";
import {
  dayKey,
  evalChain,
  evalFaucet,
  evalHttp,
  evalRpcHealth,
  incidentAction,
  overall,
  uptime,
  type ChainState,
  type Result,
  type Status,
} from "./logic";
import { PAGE_HTML } from "./page";

export interface Env {
  STATUS_DB: D1Database;
  /** Testnet faucet account id (0x + 64 hex). */
  FAUCET_ACCOUNT?: string;
  /** Cron interval, for staleness on the page. */
  INTERVAL_SECS?: string;
}

const UA = "boing-status-monitor/1 (+https://status.boing.network)";
const TIMEOUT_MS = 10_000;
const HISTORY_DAYS = 90;
const SAMPLE_RETENTION_MS = 48 * 3600_000;

// ---------------------------------------------------------------------------------------------
// Probes

async function timedFetch(url: string, init: RequestInit = {}): Promise<{ status: number; body: string; ms: number }> {
  const t0 = Date.now();
  try {
    const res = await fetch(url, {
      ...init,
      redirect: "follow",
      signal: AbortSignal.timeout(TIMEOUT_MS),
      headers: { "User-Agent": UA, ...(init.headers as Record<string, string> | undefined) },
    });
    // Read at most ~64 KiB: enough for error pages and JSON-RPC answers.
    const body = (await res.text()).slice(0, 65_536);
    return { status: res.status, body, ms: Date.now() - t0 };
  } catch (e) {
    const ms = Date.now() - t0;
    const msg = e instanceof Error && e.name === "TimeoutError" ? `Timed out after ${TIMEOUT_MS / 1000} s` : `Connection failed: ${String((e as Error)?.message ?? e).slice(0, 120)}`;
    return { status: 0, body: msg, ms };
  }
}

async function probeHttp(url: string): Promise<Result> {
  let r = await timedFetch(url);
  if (r.status === 0) return { status: "down", latency_ms: null, message: r.body };
  let res = evalHttp(r.status, r.body, r.ms);
  if (res.status !== "up") {
    // One quick retry so a single dropped request does not open an incident.
    await new Promise((ok) => setTimeout(ok, 2_000));
    r = await timedFetch(url);
    if (r.status === 0) return { status: "down", latency_ms: null, message: r.body };
    res = evalHttp(r.status, r.body, r.ms);
  }
  return res;
}

async function rpcCall(url: string, method: string, params: unknown[] = []) {
  return timedFetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
}

async function probeRpc(url: string) {
  let r = await rpcCall(url, "boing_health");
  let res = r.status === 0 ? { status: "down" as Status, latency_ms: null, message: r.body, height: null } : evalRpcHealth(r.status, r.body, r.ms);
  if (res.status === "down") {
    await new Promise((ok) => setTimeout(ok, 2_000));
    r = await rpcCall(url, "boing_health");
    res = r.status === 0 ? { status: "down" as Status, latency_ms: null, message: r.body, height: null } : evalRpcHealth(r.status, r.body, r.ms);
  }
  return res;
}

async function probeTcp(target: string): Promise<Result> {
  const [hostname, port] = target.split(":");
  const t0 = Date.now();
  const attempt = async (): Promise<Result> => {
    let socket: ReturnType<typeof connect> | undefined;
    try {
      socket = connect({ hostname, port: Number(port) });
      await Promise.race([
        socket.opened,
        new Promise((_, rej) => setTimeout(() => rej(new Error(`Timed out after ${TIMEOUT_MS / 1000} s`)), TIMEOUT_MS)),
      ]);
      return { status: "up", latency_ms: Date.now() - t0, message: `Port ${port} open` };
    } catch (e) {
      return { status: "down", latency_ms: null, message: `Port ${port}: ${String((e as Error)?.message ?? e).slice(0, 120)}` };
    } finally {
      socket?.close().catch(() => {});
    }
  };
  const first = await attempt();
  if (first.status === "up") return first;
  await new Promise((ok) => setTimeout(ok, 2_000));
  return attempt();
}

async function probeFaucet(rpcUrl: string, rpcUp: boolean, account: string | undefined): Promise<Result> {
  if (!account || !/^0x[0-9a-f]{64}$/i.test(account)) return { status: "unknown", latency_ms: null, message: "Faucet account not configured" };
  if (!rpcUp) return evalFaucet(false, null);
  const r = await rpcCall(rpcUrl, "boing_getBalance", [account]);
  try {
    return evalFaucet(true, JSON.parse(r.body)?.result);
  } catch {
    return evalFaucet(true, null);
  }
}

// ---------------------------------------------------------------------------------------------
// Tick

export async function runChecks(env: Env, now = Date.now()): Promise<Map<string, Result>> {
  const db = env.STATUS_DB;
  const results = new Map<string, Result>();
  const rpcDef = CHECKS.find((c) => c.kind === "rpc")!;

  const [rpc, ...others] = await Promise.all([
    probeRpc(rpcDef.target!),
    ...CHECKS.filter((c) => c.kind === "http" || c.kind === "tcp").map(async (c) => {
      const r = c.kind === "http" ? await probeHttp(c.target!) : await probeTcp(c.target!);
      return [c.id, r] as const;
    }),
  ]);
  results.set(rpcDef.id, { status: rpc.status, latency_ms: rpc.latency_ms, message: rpc.message });
  for (const [id, r] of others) results.set(id, r);

  const prevRow = await db.prepare("SELECT value FROM meta WHERE key = 'chain'").first<{ value: string }>();
  const prev: ChainState | null = prevRow ? JSON.parse(prevRow.value) : null;
  const chain = evalChain(prev, rpc.status === "down" ? null : rpc.height, now);
  for (const c of CHECKS.filter((c) => c.kind === "chain")) results.set(c.id, chain.result);

  const rpcUp = rpc.status !== "down";
  for (const c of CHECKS.filter((c) => c.kind === "faucet")) results.set(c.id, await probeFaucet(rpcDef.target!, rpcUp, env.FAUCET_ACCOUNT));

  await store(env, results, now, chain.next);
  return results;
}

async function store(env: Env, results: Map<string, Result>, now: number, chain: ChainState | null) {
  const db = env.STATUS_DB;
  const day = dayKey(now);
  const latest = await db.prepare("SELECT check_id, status, since FROM latest").all<{ check_id: string; status: Status; since: number }>();
  const prevById = new Map(latest.results.map((r) => [r.check_id, r]));
  const open = await db.prepare("SELECT id, check_id, status FROM incidents WHERE ended_at IS NULL").all<{ id: number; check_id: string; status: Status }>();
  const openById = new Map(open.results.map((r) => [r.check_id, r]));

  const stmts: D1PreparedStatement[] = [];
  for (const [id, r] of results) {
    const prev = prevById.get(id);
    const since = prev && prev.status === r.status ? prev.since : now;
    stmts.push(
      db
        .prepare(
          `INSERT INTO latest (check_id, status, latency_ms, message, checked_at, since) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
           ON CONFLICT(check_id) DO UPDATE SET status = ?2, latency_ms = ?3, message = ?4, checked_at = ?5, since = ?6`,
        )
        .bind(id, r.status, r.latency_ms, r.message, now, since),
      db
        .prepare(
          `INSERT INTO daily (check_id, day, up, degraded, down, unknown, latency_sum, latency_n) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
           ON CONFLICT(check_id, day) DO UPDATE SET up = up + ?3, degraded = degraded + ?4, down = down + ?5, unknown = unknown + ?6,
             latency_sum = latency_sum + ?7, latency_n = latency_n + ?8`,
        )
        .bind(
          id,
          day,
          r.status === "up" ? 1 : 0,
          r.status === "degraded" ? 1 : 0,
          r.status === "down" ? 1 : 0,
          r.status === "unknown" ? 1 : 0,
          r.latency_ms ?? 0,
          r.latency_ms == null ? 0 : 1,
        ),
      db.prepare("INSERT INTO samples (check_id, checked_at, status, latency_ms) VALUES (?1, ?2, ?3, ?4)").bind(id, now, r.status, r.latency_ms),
    );
    const o = openById.get(id);
    const action = incidentAction(o ?? null, r.status);
    if (action.kind === "open") {
      stmts.push(db.prepare("INSERT INTO incidents (check_id, status, message, started_at) VALUES (?1, ?2, ?3, ?4)").bind(id, r.status, r.message, now));
    } else if (action.kind === "update" && o) {
      stmts.push(db.prepare("UPDATE incidents SET status = ?1, message = ?2 WHERE id = ?3").bind(action.status, r.message, o.id));
    } else if (action.kind === "close" && o) {
      stmts.push(db.prepare("UPDATE incidents SET ended_at = ?1 WHERE id = ?2").bind(now, o.id));
    }
  }
  if (chain) {
    stmts.push(
      db.prepare("INSERT INTO meta (key, value) VALUES ('chain', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1").bind(JSON.stringify(chain)),
    );
  }
  stmts.push(
    db.prepare("INSERT INTO meta (key, value) VALUES ('last_run', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1").bind(String(now)),
    db.prepare("DELETE FROM samples WHERE checked_at < ?1").bind(now - SAMPLE_RETENTION_MS),
    db.prepare("DELETE FROM daily WHERE day < ?1").bind(dayKey(now - (HISTORY_DAYS + 30) * 86_400_000)),
  );
  await db.batch(stmts);
}

// ---------------------------------------------------------------------------------------------
// Feed

const OVERALL_TEXT = {
  operational: "All systems operational",
  degraded: "Some systems are degraded",
  partial_outage: "Partial outage",
  major_outage: "Major outage",
} as const;

export async function buildStatus(env: Env, now = Date.now()) {
  const db = env.STATUS_DB;
  const interval = Number(env.INTERVAL_SECS ?? "120");
  const fromDay = dayKey(now - (HISTORY_DAYS - 1) * 86_400_000);
  const [latest, daily, samples, incidents, meta] = await db.batch([
    db.prepare("SELECT * FROM latest"),
    db.prepare("SELECT * FROM daily WHERE day >= ?1").bind(fromDay),
    db.prepare("SELECT check_id, checked_at, latency_ms FROM samples WHERE checked_at >= ?1 AND latency_ms IS NOT NULL ORDER BY checked_at").bind(now - 24 * 3600_000),
    db.prepare("SELECT * FROM incidents ORDER BY started_at DESC LIMIT 30"),
    db.prepare("SELECT key, value FROM meta"),
  ]);
  const metaMap = new Map((meta.results as { key: string; value: string }[]).map((r) => [r.key, r.value]));
  const lastRun = metaMap.has("last_run") ? Number(metaMap.get("last_run")) : null;
  const chain: ChainState | null = metaMap.has("chain") ? JSON.parse(metaMap.get("chain")!) : null;

  const latestById = new Map((latest.results as any[]).map((r) => [r.check_id, r]));
  const dailyById = new Map<string, any[]>();
  for (const r of daily.results as any[]) (dailyById.get(r.check_id) ?? dailyById.set(r.check_id, []).get(r.check_id)!).push(r);

  // 24 h latency in 30-minute buckets.
  const BUCKET = 30 * 60_000;
  const start = now - 24 * 3600_000;
  const latencyById = new Map<string, { sum: number; n: number }[]>();
  for (const s of samples.results as any[]) {
    const arr = latencyById.get(s.check_id) ?? latencyById.set(s.check_id, Array.from({ length: 48 }, () => ({ sum: 0, n: 0 }))).get(s.check_id)!;
    const i = Math.min(47, Math.max(0, Math.floor((s.checked_at - start) / BUCKET)));
    arr[i].sum += s.latency_ms;
    arr[i].n += 1;
  }

  const days = Array.from({ length: HISTORY_DAYS }, (_, i) => dayKey(now - (HISTORY_DAYS - 1 - i) * 86_400_000));
  const results = new Map<string, Result>();
  const stale = lastRun == null || now - lastRun > interval * 1000 * 5;

  const checkOut = (c: CheckDef) => {
    const l = latestById.get(c.id);
    if (l) results.set(c.id, { status: l.status, latency_ms: l.latency_ms, message: l.message });
    const rows = new Map((dailyById.get(c.id) ?? []).map((r) => [r.day, r]));
    let tot = { up: 0, degraded: 0, down: 0 };
    const history = days.map((d) => {
      const r = rows.get(d);
      if (!r) return { day: d, uptime: null, worst: null };
      tot = { up: tot.up + r.up, degraded: tot.degraded + r.degraded, down: tot.down + r.down };
      const worstStatus = r.down > 0 ? "down" : r.degraded > 0 ? "degraded" : r.up > 0 ? "up" : null;
      return { day: d, uptime: uptime(r), worst: worstStatus, down_checks: r.down, degraded_checks: r.degraded };
    });
    const lat = latencyById.get(c.id);
    return {
      id: c.id,
      name: c.name,
      description: c.description,
      link: c.link ?? null,
      status: (l?.status ?? "unknown") as Status,
      message: l?.message ?? "No data yet",
      latency_ms: l?.latency_ms ?? null,
      checked_at: l?.checked_at ?? null,
      since: l?.since ?? null,
      uptime_90d: uptime(tot),
      history,
      latency_24h: lat ? lat.map((b) => (b.n ? Math.round(b.sum / b.n) : null)) : null,
    };
  };

  const groups = GROUPS.map((g) => ({ name: g, checks: CHECKS.filter((c) => c.group === g).map(checkOut) }));
  const ov = stale ? "unknown" : overall(results, CHECKS);
  const nameOf = new Map(CHECKS.map((c) => [c.id, c.name]));
  return {
    generated_at: now,
    last_run_at: lastRun,
    interval_secs: interval,
    stale,
    overall: ov,
    overall_text: stale ? "Monitor data is out of date" : OVERALL_TEXT[ov as keyof typeof OVERALL_TEXT],
    chain: chain ? { head_height: chain.height, last_block_seen_at: chain.advanced_at } : null,
    groups,
    incidents: (incidents.results as any[]).map((i) => ({
      check_id: i.check_id,
      check_name: nameOf.get(i.check_id) ?? i.check_id,
      status: i.status,
      message: i.message,
      started_at: i.started_at,
      ended_at: i.ended_at,
    })),
  };
}

// ---------------------------------------------------------------------------------------------
// HTTP

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type",
};

function json(data: unknown, status = 200, extra: Record<string, string> = {}) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", ...CORS, ...extra },
  });
}

export default {
  async fetch(req: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    const url = new URL(req.url);
    if (req.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });
    if (req.method !== "GET" && req.method !== "HEAD") return json({ error: "Method not allowed" }, 405);

    if (url.pathname === "/v1/status") {
      // Short edge cache: the feed changes every tick and every page view would otherwise read D1.
      const cache = caches.default;
      const key = new Request(`${url.origin}/v1/status`);
      const hit = await cache.match(key);
      if (hit) return hit;
      const res = json(await buildStatus(env), 200, { "Cache-Control": "public, max-age=30" });
      ctx.waitUntil(cache.put(key, res.clone()));
      return res;
    }
    if (url.pathname === "/v1/health") {
      const row = await env.STATUS_DB.prepare("SELECT value FROM meta WHERE key = 'last_run'").first<{ value: string }>();
      return json({ ok: true, last_run_at: row ? Number(row.value) : null });
    }
    if (url.pathname === "/" || url.pathname === "/index.html") {
      return new Response(PAGE_HTML, {
        headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "public, max-age=300" },
      });
    }
    return json({ error: "Not found" }, 404);
  },

  async scheduled(_ev: ScheduledController, env: Env, ctx: ExecutionContext) {
    ctx.waitUntil(runChecks(env));
  },
};
