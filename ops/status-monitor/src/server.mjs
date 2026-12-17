#!/usr/bin/env node
/**
 * Boing status monitor: probes every check in checks.mjs on a timer, keeps history in a local
 * SQLite file, and serves
 *   GET /           status page (HTML, reads /v1/status)
 *   GET /v1/status  JSON feed (CORS open), used by boing.finance/status
 *   GET /v1/health  when the last check ran
 *
 * No npm packages: Node 22.13+ (built-in fetch and node:sqlite).
 *
 * Env:
 *   STATUS_PORT      port to listen on (default 8790)
 *   STATUS_HOST      address to bind (default 127.0.0.1; put a reverse proxy or tunnel in front)
 *   STATUS_DB        SQLite file (default ./status.db)
 *   STATUS_INTERVAL  seconds between checks (default 120)
 *   FAUCET_ACCOUNT   testnet faucet account id (default: the current faucet account)
 */
import http from "node:http";
import { buildStatus, runChecks } from "./monitor.mjs";
import { PAGE_HTML } from "./page.mjs";
import { openStore } from "./store.mjs";

const PORT = Number(process.env.STATUS_PORT ?? 8790);
const HOST = process.env.STATUS_HOST ?? "127.0.0.1";
const DB_PATH = process.env.STATUS_DB ?? "status.db";
const INTERVAL = Number(process.env.STATUS_INTERVAL ?? 120);
// Testnet faucet account (secret key since 2026-12-17; the public-seed genesis account 0x1e1a11f9…3615 is retired).
const FAUCET_ACCOUNT = process.env.FAUCET_ACCOUNT ?? "0xa4f008fb1b312ba1316fa3ad8bb3a3f64e4d6fca65d69ada04bfdaa84340ec63";

const db = openStore(DB_PATH);

let running = false;
async function tick() {
  if (running) return; // a slow tick never overlaps the next one
  running = true;
  const t0 = Date.now();
  try {
    const results = await runChecks(db, { faucetAccount: FAUCET_ACCOUNT });
    const bad = [...results].filter(([, r]) => r.status === "down" || r.status === "degraded");
    const summary = bad.length ? bad.map(([id, r]) => `${id}=${r.status} (${r.message})`).join("; ") : "all up";
    console.log(`${new Date().toISOString()} tick ${Date.now() - t0} ms: ${summary}`);
  } catch (e) {
    console.error(`${new Date().toISOString()} tick failed:`, e);
  } finally {
    running = false;
  }
}

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type",
};

// The feed changes once per tick; cache it briefly so page views don't each query SQLite.
let cached = { at: 0, body: "" };

const server = http.createServer((req, res) => {
  const url = new URL(req.url ?? "/", "http://localhost");
  const send = (status, body, headers) => {
    res.writeHead(status, headers);
    res.end(req.method === "HEAD" ? undefined : body);
  };
  if (req.method === "OPTIONS") return send(204, "", CORS);
  if (req.method !== "GET" && req.method !== "HEAD") return send(405, '{"error":"Method not allowed"}', { "Content-Type": "application/json", ...CORS });
  try {
    if (url.pathname === "/v1/status") {
      if (Date.now() - cached.at > 15_000) cached = { at: Date.now(), body: JSON.stringify(buildStatus(db, { intervalSecs: INTERVAL })) };
      return send(200, cached.body, { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "public, max-age=30", ...CORS });
    }
    if (url.pathname === "/v1/health") {
      const row = db.prepare("SELECT value FROM meta WHERE key = 'last_run'").get();
      return send(200, JSON.stringify({ ok: true, last_run_at: row ? Number(row.value) : null }), { "Content-Type": "application/json", ...CORS });
    }
    if (url.pathname === "/" || url.pathname === "/index.html") {
      return send(200, PAGE_HTML, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "public, max-age=300" });
    }
    return send(404, '{"error":"Not found"}', { "Content-Type": "application/json", ...CORS });
  } catch (e) {
    console.error(e);
    return send(500, '{"error":"Internal error"}', { "Content-Type": "application/json", ...CORS });
  }
});

server.listen(PORT, HOST, () => {
  console.log(`boing status monitor on http://${HOST}:${PORT} (db ${DB_PATH}, every ${INTERVAL} s)`);
  tick();
  setInterval(tick, INTERVAL * 1000);
});

for (const sig of ["SIGINT", "SIGTERM"]) {
  process.on(sig, () => {
    server.close();
    db.close();
    process.exit(0);
  });
}
