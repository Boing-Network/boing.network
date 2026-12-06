import { describe, expect, it } from "vitest";
import { estimateMonthlyPoolReward, formatDuration } from "./node";

describe("estimateMonthlyPoolReward", () => {
  it("pays nothing below 90% uptime", () => {
    expect(estimateMonthlyPoolReward(89.9, 3)).toBe(0);
    expect(estimateMonthlyPoolReward(NaN, 3)).toBe(0);
  });
  it("caps one validator at a tenth of the budget", () => {
    expect(estimateMonthlyPoolReward(100, 3)).toBe(416_666);
    expect(estimateMonthlyPoolReward(100, 0)).toBe(416_666);
  });
  it("splits evenly past ten validators and scales by uptime", () => {
    expect(estimateMonthlyPoolReward(100, 20)).toBe(208_333);
    expect(estimateMonthlyPoolReward(95, 10)).toBe(Math.floor(416_666.6 * 0.95));
  });
});

describe("formatDuration", () => {
  it("formats", () => {
    expect(formatDuration(59)).toBe("0m");
    expect(formatDuration(3 * 3600 + 120)).toBe("3h 2m");
    expect(formatDuration(2 * 86400 + 5 * 3600)).toBe("2d 5h");
  });
});

import { recordSample, seriesOf } from "./validatorHistory";

describe("recordSample", () => {
  it("keeps at most one sample per field per minute", () => {
    let h = recordSample([], { t: 1000, behind: 50, uptime: 99 });
    h = recordSample(h, { t: 1030, behind: 40 });
    expect(seriesOf(h, "behind")).toEqual([{ x: 1000, y: 50 }]);
    h = recordSample(h, { t: 1061, behind: 30, uptime: 98 });
    expect(seriesOf(h, "behind").map((p) => p.y)).toEqual([50, 30]);
    expect(seriesOf(h, "uptime").map((p) => p.y)).toEqual([99, 98]);
  });
});
