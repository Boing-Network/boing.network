import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { CHECKS } from "../src/checks.mjs";
import { evalChain, evalFaucet, evalHttp, evalRpcHealth, httpFailure, incidentAction, overall, uptime } from "../src/logic.mjs";

const ok = (h = 1000) => JSON.stringify({ jsonrpc: "2.0", id: 1, result: { ok: true, chain_id: 6913, head_height: h } });

describe("evalRpcHealth", () => {
  it("is up on a healthy answer and reads the height", () => {
    const r = evalRpcHealth(200, ok(175000), 120);
    assert.equal(r.status, "up");
    assert.equal(r.height, 175000);
  });
  it("is down on HTTP 503 (the outage boing.finance showed)", () => {
    const r = evalRpcHealth(503, "", 80);
    assert.equal(r.status, "down");
    assert.match(r.message, /503/);
  });
  it("is down when the tunnel is gone (Cloudflare 1033 / 530)", () => {
    assert.match(evalRpcHealth(530, "error code: 1033", 50).message, /tunnel is down/);
  });
  it("is down on an HTML error page with HTTP 200", () => {
    assert.equal(evalRpcHealth(200, "<html>oops</html>", 50).status, "down");
  });
  it("is down on the wrong chain", () => {
    const body = JSON.stringify({ result: { ok: true, chain_id: 6914, head_height: 5 } });
    assert.equal(evalRpcHealth(200, body, 50).status, "down");
  });
  it("is degraded when slow", () => {
    assert.equal(evalRpcHealth(200, ok(), 7000).status, "degraded");
  });
});

describe("evalHttp", () => {
  it("2xx/3xx is up, 5xx is down", () => {
    assert.equal(evalHttp(200, "", 100).status, "up");
    assert.equal(evalHttp(301, "", 100).status, "up");
    assert.equal(evalHttp(502, "", 100).status, "down");
  });
  it("marks successful maintenance pages degraded without matching ordinary page text", () => {
    for (const body of ["briefly unavailable", "<title>Explorer - Briefly Unavailable</title>",
      "<h1 class='notice'>Temporarily <span>unavailable</span></h1>", "<h1>Under maintenance</h1>"]) {
      assert.equal(evalHttp(200, body, 20).status, "degraded");
    }
    assert.equal(evalHttp(200, "<title>Explorer</title><p>Previously briefly unavailable</p>", 20).status, "up");
    assert.equal(evalHttp(200, '{"message":"temporarily unavailable"}', 20).status, "up");
    assert.equal(evalHttp(503, "briefly unavailable", 20).status, "down");
  });
  it("names common Cloudflare failures", () => {
    assert.match(httpFailure(502, ""), /origin did not respond/);
    assert.match(httpFailure(403, "error code: 1010"), /1010/);
  });
});

describe("evalChain", () => {
  const t0 = 1_000_000_000_000;
  it("first sight is up", () => {
    const { result, next } = evalChain(null, 10, t0);
    assert.equal(result.status, "up");
    assert.deepEqual(next, { height: 10, advanced_at: t0 });
  });
  it("a quiet chain (no transactions, no blocks) is not an outage", () => {
    const { result, next } = evalChain({ height: 10, advanced_at: t0 }, 10, t0 + 3 * 3600_000);
    assert.equal(result.status, "up");
    assert.match(result.message, /3 h ago/);
    assert.deepEqual(next, { height: 10, advanced_at: t0 });
  });
  it("a head that goes backwards is degraded", () => {
    assert.equal(evalChain({ height: 10, advanced_at: t0 }, 4, t0).result.status, "degraded");
  });
  it("is unknown while the RPC is down and keeps the last state", () => {
    const prev = { height: 10, advanced_at: t0 };
    const { result, next } = evalChain(prev, null, t0 + 1);
    assert.equal(result.status, "unknown");
    assert.equal(next, prev);
  });
});

describe("evalFaucet", () => {
  const e18 = 10n ** 18n;
  it("reads base units", () => {
    assert.equal(evalFaucet(true, { balance: (9_000_000n * e18).toString(), decimals: 18 }).status, "up");
    assert.equal(evalFaucet(true, { balance: (500n * e18).toString(), decimals: 18 }).status, "degraded");
    assert.equal(evalFaucet(true, { balance: (5n * e18).toString(), decimals: 18 }).status, "down");
  });
  it("is unknown when the RPC is down", () => {
    assert.equal(evalFaucet(false, null).status, "unknown");
  });
});

describe("overall", () => {
  const all = (status) => new Map(CHECKS.map((c) => [c.id, { status, latency_ms: 1, message: "" }]));
  it("all up", () => assert.equal(overall(all("up"), CHECKS), "operational"));
  it("public RPC down is a major outage", () => {
    const m = all("up");
    m.set("rpc", { status: "down", latency_ms: null, message: "" });
    assert.equal(overall(m, CHECKS), "major_outage");
  });
  it("boing.finance's own RPC proxy down is a partial outage", () => {
    const m = all("up");
    m.set("finance-rpc", { status: "down", latency_ms: null, message: "" });
    assert.equal(overall(m, CHECKS), "partial_outage");
  });
  it("unknown does not raise an alarm", () => {
    const m = all("up");
    m.set("faucet", { status: "unknown", latency_ms: null, message: "" });
    assert.equal(overall(m, CHECKS), "operational");
  });
});

describe("incidents and uptime", () => {
  it("opens, escalates and closes", () => {
    assert.deepEqual(incidentAction(null, "down"), { kind: "open" });
    assert.deepEqual(incidentAction(null, "up"), { kind: "none" });
    assert.deepEqual(incidentAction({ status: "degraded" }, "down"), { kind: "update", status: "down" });
    assert.deepEqual(incidentAction({ status: "down" }, "degraded"), { kind: "none" });
    assert.deepEqual(incidentAction({ status: "down" }, "unknown"), { kind: "none" });
    assert.deepEqual(incidentAction({ status: "down" }, "up"), { kind: "close" });
  });
  it("counts degraded as up and ignores unknown", () => {
    assert.ok(Math.abs(uptime({ up: 8, degraded: 1, down: 1 }) - 0.9) < 1e-9);
    assert.equal(uptime({ up: 0, degraded: 0, down: 0 }), null);
  });
  it("check ids are unique", () => {
    assert.equal(new Set(CHECKS.map((c) => c.id)).size, CHECKS.length);
  });
});
