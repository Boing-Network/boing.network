import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { buildStatus, runChecks } from "../src/monitor.mjs";
import { openStore } from "../src/store.mjs";

const UP = { status: "up", latency_ms: 50, message: "OK" };

/** Fake probes: everything up unless overridden by check target. */
function fakeProbes({ rpc, http = {}, height = 100 } = {}) {
  return {
    probeHttp: async (url) => http[url] ?? UP,
    probeTcp: async () => ({ status: "up", latency_ms: 20, message: "Port 4001 open" }),
    probeRpc: async (url) => (url === "https://testnet-rpc.boing.network/" && rpc ? rpc : { ...UP, height }),
    probeFaucet: async (rpcUp) => (rpcUp ? { status: "up", latency_ms: null, message: "9,000,000 BOING left" } : { status: "unknown", latency_ms: null, message: "RPC down" }),
  };
}

describe("tick and feed", () => {
  it("records ticks, opens and closes an incident, and builds the feed", async () => {
    const db = openStore(":memory:");
    const t0 = Date.UTC(2026, 11, 7, 8, 0, 0);

    await runChecks(db, { now: t0, probes: fakeProbes({ height: 100 }) });
    let s = buildStatus(db, { now: t0 + 1000 });
    assert.equal(s.overall, "operational");
    assert.equal(s.groups.flatMap((g) => g.checks).length, 12);
    assert.equal(s.chain.head_height, 100);

    const down = { status: "down", latency_ms: 80, message: "HTTP 503: service unavailable", height: null };
    await runChecks(db, { now: t0 + 120_000, probes: fakeProbes({ rpc: down }) });
    s = buildStatus(db, { now: t0 + 121_000 });
    assert.equal(s.overall, "major_outage");
    const rpc = s.groups[0].checks.find((c) => c.id === "rpc");
    assert.equal(rpc.status, "down");
    assert.equal(rpc.since, t0 + 120_000);
    assert.equal(s.groups[0].checks.find((c) => c.id === "blocks").status, "unknown");
    assert.equal(s.incidents.length, 1);
    assert.equal(s.incidents[0].ended_at, null);

    await runChecks(db, { now: t0 + 240_000, probes: fakeProbes({ height: 100 }) });
    s = buildStatus(db, { now: t0 + 241_000 });
    assert.equal(s.overall, "operational");
    assert.equal(s.incidents[0].ended_at, t0 + 240_000);
    const today = s.groups[0].checks.find((c) => c.id === "rpc").history.at(-1);
    assert.equal(today.down_checks, 1);
    assert.ok(Math.abs(today.uptime - 2 / 3) < 1e-9);
  });

  it("marks the feed stale when ticks stop", async () => {
    const db = openStore(":memory:");
    const t0 = Date.UTC(2026, 11, 7, 8, 0, 0);
    await runChecks(db, { now: t0, probes: fakeProbes() });
    const s = buildStatus(db, { now: t0 + 20 * 60_000, intervalSecs: 120 });
    assert.equal(s.stale, true);
    assert.equal(s.overall, "unknown");
  });
});
