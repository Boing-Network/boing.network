import { describe, expect, it } from "vitest";
import { classifySearch, describePayload, humanizeKind, shortHex, timeAgo } from "./format";

const HEX = "ab".repeat(32);

describe("classifySearch", () => {
  it("reads block heights, with or without #", () => {
    expect(classifySearch("1334")).toEqual({ kind: "block", height: 1334 });
    expect(classifySearch(" #0 ")).toEqual({ kind: "block", height: 0 });
  });

  it("normalizes 32-byte hex with or without 0x", () => {
    expect(classifySearch(`0x${HEX.toUpperCase()}`)).toEqual({ kind: "hash", hex: `0x${HEX}` });
    expect(classifySearch(HEX)).toEqual({ kind: "hash", hex: `0x${HEX}` });
  });

  it("rejects short 0x values instead of treating them as names", () => {
    expect(classifySearch("0x1234").kind).toBe("invalid");
  });

  it("adds the .boing suffix to bare names", () => {
    expect(classifySearch("Alice")).toEqual({ kind: "name", name: "alice.boing" });
    expect(classifySearch("alice.boing")).toEqual({ kind: "name", name: "alice.boing" });
  });

  it("rejects empty and garbage input", () => {
    expect(classifySearch("  ").kind).toBe("invalid");
    expect(classifySearch("hello world").kind).toBe("invalid");
    expect(classifySearch("99999999999999999999").kind).toBe("invalid");
  });
});

describe("describePayload", () => {
  it("unwraps the node's externally tagged enum", () => {
    expect(describePayload({ Transfer: { to: "0x01", amount: "5" } })).toEqual({
      kind: "Transfer",
      fields: { to: "0x01", amount: "5" },
    });
  });

  it("handles unit variants and history-style payloads", () => {
    expect(describePayload("ClaimUnbond")).toEqual({ kind: "ClaimUnbond", fields: {} });
    expect(describePayload({ kind: "transfer", amount: "1" })).toEqual({ kind: "transfer", fields: { amount: "1" } });
  });
});

describe("display helpers", () => {
  it("humanizes payload kinds", () => {
    expect(humanizeKind("ContractDeployWithPurpose")).toBe("Contract deploy with purpose");
    expect(humanizeKind("contract_call")).toBe("Contract call");
  });

  it("shortens long hex", () => {
    expect(shortHex(`0x${HEX}`)).toBe("0xababab…abab");
    expect(shortHex("0x01")).toBe("0x01");
  });

  it("formats ages", () => {
    expect(timeAgo(100, 130_000)).toBe("30s ago");
    expect(timeAgo(0, 7_200_000)).toBe("2h ago");
  });
});
