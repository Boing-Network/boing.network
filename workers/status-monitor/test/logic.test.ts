import { describe, expect, it } from "vitest";
import { CHECKS } from "../src/checks";
import {
  evalChain,
  evalFaucet,
  evalHttp,
  evalRpcHealth,
  httpFailure,
  incidentAction,
  overall,
  uptime,
  type Result,
} from "../src/logic";

const ok = (h = 1000) => JSON.stringify({ jsonrpc: "2.0", id: 1, result: { ok: true, chain_id: 6913, head_height: h } });

describe("evalRpcHealth", () => {
  it("is up on a healthy answer and reads the height", () => {
    const r = evalRpcHealth(200, ok(175000), 120);
    expect(r.status).toBe("up");
    expect(r.height).toBe(175000);
  });
  it("is down on HTTP 503 (the outage boing.finance showed)", () => {
    const r = evalRpcHealth(503, "", 80);
    expect(r.status).toBe("down");
    expect(r.message).toContain("503");
  });
  it("is down when the tunnel is gone (Cloudflare 1033 / 530)", () => {
    expect(evalRpcHealth(530, "error code: 1033", 50).message).toContain("tunnel down");
  });
  it("is down on an HTML error page with HTTP 200", () => {
    expect(evalRpcHealth(200, "<html>oops</html>", 50).status).toBe("down");
  });
  it("is down on the wrong chain", () => {
    const body = JSON.stringify({ result: { ok: true, chain_id: 6914, head_height: 5 } });
    expect(evalRpcHealth(200, body, 50).status).toBe("down");
  });
  it("is degraded when slow", () => {
    expect(evalRpcHealth(200, ok(), 7000).status).toBe("degraded");
  });
});

describe("evalHttp", () => {
  it("2xx/3xx is up, 5xx is down", () => {
    expect(evalHttp(200, "", 100).status).toBe("up");
    expect(evalHttp(301, "", 100).status).toBe("up");
    expect(evalHttp(502, "", 100).status).toBe("down");
  });
  it("names common Cloudflare failures", () => {
    expect(httpFailure(502, "")).toContain("origin did not respond");
    expect(httpFailure(403, "error code: 1010")).toContain("1010");
  });
});

describe("evalChain", () => {
  const t0 = 1_000_000_000_000;
  it("first sight is up", () => {
    const { result, next } = evalChain(null, 10, t0);
    expect(result.status).toBe("up");
    expect(next).toEqual({ height: 10, advanced_at: t0 });
  });
  it("a quiet chain (no transactions, no blocks) is not an outage", () => {
    const { result, next } = evalChain({ height: 10, advanced_at: t0 }, 10, t0 + 3 * 3600_000);
    expect(result.status).toBe("up");
    expect(result.message).toContain("3 h ago");
    expect(next).toEqual({ height: 10, advanced_at: t0 });
  });
  it("a head that goes backwards is degraded", () => {
    expect(evalChain({ height: 10, advanced_at: t0 }, 4, t0).result.status).toBe("degraded");
  });
  it("is unknown while the RPC is down and keeps the last state", () => {
    const prev = { height: 10, advanced_at: t0 };
    const { result, next } = evalChain(prev, null, t0 + 1);
    expect(result.status).toBe("unknown");
    expect(next).toBe(prev);
  });
});

describe("evalFaucet", () => {
  const e18 = 10n ** 18n;
  it("reads base units", () => {
    expect(evalFaucet(true, { balance: (9_000_000n * e18).toString(), decimals: 18 }).status).toBe("up");
    expect(evalFaucet(true, { balance: (500n * e18).toString(), decimals: 18 }).status).toBe("degraded");
    expect(evalFaucet(true, { balance: (5n * e18).toString(), decimals: 18 }).status).toBe("down");
  });
  it("is unknown when the RPC is down", () => {
    expect(evalFaucet(false, null).status).toBe("unknown");
  });
});

describe("overall", () => {
  const all = (status: Result["status"]) => new Map(CHECKS.map((c) => [c.id, { status, latency_ms: 1, message: "" } as Result]));
  it("all up", () => expect(overall(all("up"), CHECKS)).toBe("operational"));
  it("RPC down is a major outage", () => {
    const m = all("up");
    m.set("rpc", { status: "down", latency_ms: null, message: "" });
    expect(overall(m, CHECKS)).toBe("major_outage");
  });
  it("a website down is a partial outage", () => {
    const m = all("up");
    m.set("docs", { status: "down", latency_ms: null, message: "" });
    expect(overall(m, CHECKS)).toBe("partial_outage");
  });
  it("unknown does not raise an alarm", () => {
    const m = all("up");
    m.set("faucet", { status: "unknown", latency_ms: null, message: "" });
    expect(overall(m, CHECKS)).toBe("operational");
  });
});

describe("incidents", () => {
  it("opens, escalates and closes", () => {
    expect(incidentAction(null, "down")).toEqual({ kind: "open" });
    expect(incidentAction(null, "up")).toEqual({ kind: "none" });
    expect(incidentAction({ status: "degraded" }, "down")).toEqual({ kind: "update", status: "down" });
    expect(incidentAction({ status: "down" }, "degraded")).toEqual({ kind: "none" });
    expect(incidentAction({ status: "down" }, "unknown")).toEqual({ kind: "none" });
    expect(incidentAction({ status: "down" }, "up")).toEqual({ kind: "close" });
  });
});

describe("uptime", () => {
  it("counts degraded as up and ignores unknown", () => {
    expect(uptime({ up: 8, degraded: 1, down: 1 })).toBeCloseTo(0.9);
    expect(uptime({ up: 0, degraded: 0, down: 0 })).toBeNull();
  });
});

it("check ids are unique", () => {
  expect(new Set(CHECKS.map((c) => c.id)).size).toBe(CHECKS.length);
});
