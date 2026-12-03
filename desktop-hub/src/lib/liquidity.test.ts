import { describe, expect, it } from "vitest";
import { lpMinted, pairedAmount, removeAmounts, sharePercent, withSlippageFloor } from "./liquidity";

const pool = { reserveA: 100_000n, reserveB: 98_000n, totalLp: 99_000n };

describe("liquidity math", () => {
  it("pairs the other side at the pool ratio, rounding up", () => {
    expect(pairedAmount(pool, "a", 100n)).toBe(98n);
    expect(pairedAmount(pool, "b", 98n)).toBe(100n);
    expect(pairedAmount(pool, "a", 1n)).toBe(1n);
    expect(pairedAmount({ reserveA: 0n, reserveB: 0n, totalLp: 0n }, "a", 5n)).toBeNull();
  });
  it("mints min(a, b) on an empty pool, pro rata otherwise", () => {
    expect(lpMinted({ reserveA: 0n, reserveB: 0n, totalLp: 0n }, 10n, 7n)).toBe(7n);
    expect(lpMinted(pool, 100n, 98n)).toBe(99n);
    expect(lpMinted(pool, 0n, 98n)).toBe(0n);
  });
  it("pays out pro rata on remove", () => {
    expect(removeAmounts(pool, 9_900n)).toEqual({ outA: 10_000n, outB: 9_800n });
    expect(removeAmounts(pool, 0n)).toEqual({ outA: 0n, outB: 0n });
  });
  it("applies slippage and formats shares", () => {
    expect(withSlippageFloor(10_000n, 50n)).toBe(9_950n);
    expect(sharePercent(1_200n, 99_000n)).toBe("1.21%");
    expect(sharePercent(1n, 10n ** 9n)).toBe("<0.01%");
    expect(sharePercent(0n, 10n)).toBeNull();
  });
});
