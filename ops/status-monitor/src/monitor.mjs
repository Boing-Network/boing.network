/** Probes, one tick of checks, and the JSON feed. */
import net from "node:net";
import { CHECKS, GROUPS } from "./checks.mjs";
import { dayKey, evalChain, evalFaucet, evalHttp, evalRpcHealth, overall, uptime } from "./logic.mjs";
import { HISTORY_DAYS, getMeta, recordTick } from "./store.mjs";

const UA = "boing-status-monitor/1 (+https://status.boing.network)";
const TIMEOUT_MS = 10_000;
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function timedFetch(url, init = {}) {
  const t0 = Date.now();
  try {
    const res = await fetch(url, {
      ...init,
      redirect: "follow",
      signal: AbortSignal.timeout(TIMEOUT_MS),
      headers: { "User-Agent": UA, ...(init.headers ?? {}) },
    });
    const body = (await res.text()).slice(0, 65_536);
    return { status: res.status, body, ms: Date.now() - t0 };
  } catch (e) {
    const timedOut = e?.name === "TimeoutError" || e?.name === "AbortError";
    const msg = timedOut ? `Timed out after ${TIMEOUT_MS / 1000} s` : `Connection failed: ${String(e?.cause?.code ?? e?.message ?? e).slice(0, 120)}`;
    return { status: 0, body: msg, ms: Date.now() - t0 };
  }
}

/** Runs `probe`, and once more after 2 s if it was not up, so one dropped request does not open an incident. */
async function withRetry(probe) {
  const first = await probe();
  if (first.status === "up") return first;
  await sleep(2_000);
  return probe();
}

export async function probeHttp(url) {
  return withRetry(async () => {
    const r = await timedFetch(url);
    if (r.status === 0) return { status: "down", latency_ms: null, message: r.body };
    return evalHttp(r.status, r.body, r.ms);
  });
}

function rpcCall(url, method, params = []) {
  return timedFetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
}

export async function probeRpc(url) {
  return withRetry(async () => {
    const r = await rpcCall(url, "boing_health");
    if (r.status === 0) return { status: "down", latency_ms: null, message: r.body, height: null };
    return evalRpcHealth(r.status, r.body, r.ms);
  });
}

export async function probeTcp(target) {
  const [host, port] = target.split(":");
  return withRetry(
    () =>
      new Promise((resolve) => {
        const t0 = Date.now();
        const sock = net.connect({ host, port: Number(port) });
        const done = (res) => {
          sock.destroy();
          resolve(res);
        };
        sock.setTimeout(TIMEOUT_MS, () => done({ status: "down", latency_ms: null, message: `Port ${port}: timed out after ${TIMEOUT_MS / 1000} s` }));
        sock.once("connect", () => done({ status: "up", latency_ms: Date.now() - t0, message: `Port ${port} open` }));
        sock.once("error", (e) => done({ status: "down", latency_ms: null, message: `Port ${port}: ${e.code ?? e.message}` }));
      }),
  );
}

async function probeFaucet(rpcUrl, rpcUp, account) {
  if (!account || !/^0x[0-9a-f]{64}$/i.test(account)) return { status: "unknown", latency_ms: null, message: "Faucet account not configured" };
  if (!rpcUp) return evalFaucet(false, null);
  const r = await rpcCall(rpcUrl, "boing_getBalance", [account]);
  try {
    return evalFaucet(true, JSON.parse(r.body)?.result);
  } catch {
    return evalFaucet(true, null);
  }
}

/**
 * One tick: probe everything, store it, return the results.
 * `probes` can be replaced in tests.
 */
export async function runChecks(db, { faucetAccount, now = Date.now(), probes = { probeHttp, probeRpc, probeTcp } } = {}) {
  const results = new Map();
  const primary = CHECKS.find((c) => c.id === "rpc");
  const direct = CHECKS.filter((c) => c.kind === "http" || c.kind === "tcp" || c.kind === "rpc");
  const probed = await Promise.all(
    direct.map(async (c) => {
      const r = c.kind === "http" ? await probes.probeHttp(c.target) : c.kind === "tcp" ? await probes.probeTcp(c.target) : await probes.probeRpc(c.target);
      return [c.id, r];
    }),
  );
  let rpc = null;
  for (const [id, r] of probed) {
    if (id === primary.id) rpc = r;
    results.set(id, { status: r.status, latency_ms: r.latency_ms, message: r.message });
  }

  const prevRaw = getMeta(db, "chain");
  const chain = evalChain(prevRaw ? JSON.parse(prevRaw) : null, rpc.status === "down" ? null : rpc.height ?? null, now);
  for (const c of CHECKS.filter((c) => c.kind === "chain")) results.set(c.id, chain.result);

  const rpcUp = rpc.status !== "down";
  for (const c of CHECKS.filter((c) => c.kind === "faucet")) {
    results.set(c.id, probes.probeFaucet ? await probes.probeFaucet(rpcUp) : await probeFaucet(primary.target, rpcUp, faucetAccount));
  }

  // Keep the order of CHECKS so the store and logs are stable.
  const ordered = new Map(CHECKS.filter((c) => results.has(c.id)).map((c) => [c.id, results.get(c.id)]));
  recordTick(db, ordered, now, chain.next);
  return ordered;
}

const OVERALL_TEXT = {
  operational: "All systems operational",
  degraded: "Some systems are degraded",
  partial_outage: "Partial outage",
  major_outage: "Major outage",
};

/** The /v1/status feed. */
export function buildStatus(db, { intervalSecs = 120, now = Date.now() } = {}) {
  const fromDay = dayKey(now - (HISTORY_DAYS - 1) * 86_400_000);
  const latest = db.prepare("SELECT * FROM latest").all();
  const daily = db.prepare("SELECT * FROM daily WHERE day >= ?").all(fromDay);
  const samples = db
    .prepare("SELECT check_id, checked_at, latency_ms FROM samples WHERE checked_at >= ? AND latency_ms IS NOT NULL ORDER BY checked_at")
    .all(now - 24 * 3600_000);
  const incidents = db.prepare("SELECT * FROM incidents ORDER BY started_at DESC, id DESC LIMIT 30").all();
  const lastRunRaw = getMeta(db, "last_run");
  const lastRun = lastRunRaw ? Number(lastRunRaw) : null;
  const chainRaw = getMeta(db, "chain");
  const chain = chainRaw ? JSON.parse(chainRaw) : null;

  const latestById = new Map(latest.map((r) => [r.check_id, r]));
  const dailyById = new Map();
  for (const r of daily) {
    if (!dailyById.has(r.check_id)) dailyById.set(r.check_id, []);
    dailyById.get(r.check_id).push(r);
  }

  // 24 h latency in 30-minute buckets.
  const BUCKET = 30 * 60_000;
  const start = now - 24 * 3600_000;
  const latencyById = new Map();
  for (const s of samples) {
    if (!latencyById.has(s.check_id)) latencyById.set(s.check_id, Array.from({ length: 48 }, () => ({ sum: 0, n: 0 })));
    const arr = latencyById.get(s.check_id);
    const i = Math.min(47, Math.max(0, Math.floor((s.checked_at - start) / BUCKET)));
    arr[i].sum += s.latency_ms;
    arr[i].n += 1;
  }

  const days = Array.from({ length: HISTORY_DAYS }, (_, i) => dayKey(now - (HISTORY_DAYS - 1 - i) * 86_400_000));
  const results = new Map();
  const stale = lastRun == null || now - lastRun > intervalSecs * 1000 * 5;

  const checkOut = (c) => {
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
      status: l?.status ?? "unknown",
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
    interval_secs: intervalSecs,
    stale,
    overall: ov,
    overall_text: stale ? "Monitor data is out of date" : OVERALL_TEXT[ov],
    chain: chain ? { head_height: chain.height, last_block_seen_at: chain.advanced_at } : null,
    groups,
    incidents: incidents.map((i) => ({
      check_id: i.check_id,
      check_name: nameOf.get(i.check_id) ?? i.check_id,
      status: i.status,
      message: i.message,
      started_at: i.started_at,
      ended_at: i.ended_at,
    })),
  };
}
