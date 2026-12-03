import { describe, expect, it } from "vitest";
import {
  formatTokenAmount,
  parseTokenAmount,
  pickBestPool,
  quotePool,
  slippageToBps,
  toAmountInput,
  type DexPool,
} from "./dex";

const A = "0x" + "aa".repeat(32);
const B = "0x" + "bb".repeat(32);

function pool(reserveA: bigint, reserveB: bigint, feeBps = 30): DexPool {
  return { poolHex: "0x" + "cc".repeat(32), tokenAHex: A, tokenBHex: B, reserveA, reserveB, feeBps } as unknown as DexPool;
}

describe("amounts", () => {
  it("parses decimal input into base units", () => {
    expect(parseTokenAmount("1.5", 18)).toBe(1_500_000_000_000_000_000n);
    expect(parseTokenAmount("1,000", 6)).toBe(1_000_000_000n);
    expect(parseTokenAmount(".25", 2)).toBe(25n);
  });
  it("rejects empty, zero, invalid and over-precise input", () => {
    for (const bad of ["", ".", "0", "0.0", "abc", "1.2.3", "-1"]) expect(parseTokenAmount(bad, 18)).toBeNull();
    expect(parseTokenAmount("0.001", 2)).toBeNull();
  });
  it("round-trips through the input format", () => {
    expect(toAmountInput(1_500_000n, 6)).toBe("1.5");
    expect(toAmountInput(7n, 0)).toBe("7");
    expect(parseTokenAmount(toAmountInput(123_456_789n, 6), 6)).toBe(123_456_789n);
  });
  it("formats with grouping, truncation and dust", () => {
    expect(formatTokenAmount(1_234_567_890_000n, 6)).toBe("1,234,567.89");
    expect(formatTokenAmount(1n, 18)).toBe("<0.000001");
    expect(formatTokenAmount(0n, 18)).toBe("0");
    expect(formatTokenAmount(null, 18)).toBe("—");
  });
  it("clamps slippage", () => {
    expect(slippageToBps(0.5)).toBe(50n);
    expect(slippageToBps(99)).toBe(5000n);
    expect(slippageToBps(Number.NaN)).toBe(50n);
  });
});

describe("quotes", () => {
  it("matches the constant-product formula with the fee on input", () => {
    const q = quotePool(pool(1_000_000n, 2_000_000n), A, 10_000n)!;
    // inAfterFee = 9970; out = floor(2e6 * 9970 / 1_009_970) = 19743
    expect(q.amountOut).toBe(19_743n);
    expect(q.feeBps).toBe(30);
    expect(q.priceImpactBps).toBeGreaterThan(90);
    expect(q.priceImpactBps).toBeLessThan(110);
  });
  it("quotes the reverse direction", () => {
    expect(quotePool(pool(1_000_000n, 2_000_000n), B, 20_000n)!.amountOut).toBe(9_871n);
  });
  it("returns null for empty pools or zero input", () => {
    expect(quotePool(pool(0n, 5n), A, 1n)).toBeNull();
    expect(quotePool(pool(5n, 5n), A, 0n)).toBeNull();
  });
  it("picks the pool with the best output", () => {
    const shallow = pool(1_000n, 1_000n);
    const deep = pool(1_000_000n, 1_000_000n);
    expect(pickBestPool([shallow, deep], A, B, 500n)!.pool).toBe(deep);
    expect(pickBestPool([shallow, deep], A, A, 500n)).toBeNull();
  });
});
