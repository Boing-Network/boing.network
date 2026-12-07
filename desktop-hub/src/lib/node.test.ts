import { describe, expect, it } from "vitest";
import { diagnoseLog, estimateMonthlyPoolReward, formatDuration, inCloudSyncedFolder, loadProgress } from "./node";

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

describe("diagnoseLog", () => {
  it("recognises common first-run failures", () => {
    expect(diagnoseLog("Error: Os { code: 10048, kind: AddrInUse, message: \"Only one usage...\" }")?.title).toMatch(/port/);
    expect(diagnoseLog("bind failed: Address already in use (os error 98)")?.title).toMatch(/port/);
    expect(diagnoseLog("WARN P2P: ping to 12D3Koo... timed out")?.title).toMatch(/bootnode/);
    expect(diagnoseLog("No space left on device (os error 28)")?.title).toMatch(/disk/);
    expect(diagnoseLog("INFO P2P: listening on /ip4/0.0.0.0/tcp/4001")).toBeNull();
  });

  it("offers a fix for a second node on the data folder and for damaged saved data", () => {
    expect(
      diagnoseLog("Error: data directory C:\\x\\data is already in use by another boing-node process (pid 4242). Running two")
        ?.action,
    ).toBe("stop-other-node");
    expect(diagnoseLog("Error: saved data in /x/data is inconsistent: the saved account state")?.action).toBe(
      "reset-from-snapshot",
    );
  });

  it("spots a node that is too old for the network's rules", () => {
    const line = "WARN block_import: Invalid receipts root at height 177700\n";
    expect(diagnoseLog(line)).toBeNull();
    expect(diagnoseLog(line.repeat(5))?.title).toMatch(/out of date/);
  });

  it("ignores problems from before the Hub last started the node", () => {
    const old = "bind failed: Address already in use (os error 98)\n";
    expect(diagnoseLog(old + "\n=== Boing Hub: starting testnet-v0.1.27 (validator) at unix 1 ===\nINFO ok")).toBeNull();
  });
});

describe("loadProgress", () => {
  it("reads the latest loading line of the current run", () => {
    const log = [
      "INFO Loading saved chain: blocks 10 of 10 (100%)",
      "=== Boing Hub: starting testnet-v0.1.27 (validator) at unix 1 ===",
      "INFO boing_node::persistence: Loading saved chain: blocks 20000 of 100000 (20%)",
      "INFO boing_node::persistence: Loading saved chain: blocks 57345 of 100000 (57%)",
    ].join("\n");
    expect(loadProgress(log)).toEqual({ stage: "blocks", done: 57345, total: 100000, pct: 57 });
    expect(loadProgress(log + "\nINFO Loading saved chain: receipts 5 of 50 (10%)")?.stage).toBe("receipts");
    expect(loadProgress("=== Boing Hub: starting x ===\nINFO nothing yet")).toBeNull();
  });
});

describe("inCloudSyncedFolder", () => {
  it("spots OneDrive and Dropbox paths", () => {
    expect(inCloudSyncedFolder("C:\\Users\\me\\OneDrive\\Desktop\\boing")).toBe(true);
    expect(inCloudSyncedFolder("C:\\Users\\me\\OneDrive - Contoso\\data")).toBe(true);
    expect(inCloudSyncedFolder("/Users/me/Dropbox/node")).toBe(true);
    expect(inCloudSyncedFolder("C:\\Users\\me\\AppData\\Roaming\\network.boing.hub\\node\\data")).toBe(false);
  });
});
