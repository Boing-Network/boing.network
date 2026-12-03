import { describe, expect, it } from "vitest";
import { PORTAL_SIGN_ORIGIN, authorizeMessage } from "./portal";

// Copies of the parsers in website/functions/api/portal (_lib/ownership.js and auth/sign-in.js).
const AUTH =
  /^Authorize Boing Portal\s+Action:\s*([a-z0-9_]+)\s+Account:\s*(0x[0-9a-fA-F]{64})\s+Origin:\s*(.+?)\s+Timestamp:\s*(\d{4}-\d{2}-\d{2}T[\d.:]+Z)\s+Nonce:\s*([a-zA-Z0-9_-]+)\s*$/m;

describe("portal messages", () => {
  it("builds an authorize message the portal parses", () => {
    const acct = "0x" + "AB".repeat(32);
    const ts = new Date("2026-12-03T20:00:00.000Z").toISOString();
    const m = AUTH.exec(authorizeMessage("quest_submit", acct, ts, "abc123"));
    expect(m).not.toBeNull();
    expect(m![1]).toBe("quest_submit");
    expect(m![2]).toBe(acct.toLowerCase());
    expect(new URL(m![3]).origin).toBe(PORTAL_SIGN_ORIGIN);
    expect(m![4]).toBe(ts);
    expect(m![5]).toBe("abc123");
  });
  it("signs with an http(s) origin, which the portal requires", () => {
    expect(["http:", "https:"]).toContain(new URL(PORTAL_SIGN_ORIGIN).protocol);
  });
});
