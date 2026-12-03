import { describe, expect, it } from "vitest";
import { DEFAULT_OPERATOR_RPC_URL, unreachableRpcHint } from "./hubRpcConfig";

describe("unreachableRpcHint", () => {
  it("explains a fetch failure against a local node", () => {
    const hint = unreachableRpcHint(new TypeError("Failed to fetch"), "http://127.0.0.1:8545");
    expect(hint).toContain("No node seems to be running");
    expect(hint).toContain(DEFAULT_OPERATOR_RPC_URL);
  });
  it("explains a fetch failure against a remote URL", () => {
    expect(unreachableRpcHint(new Error("Load failed"), "https://rpc.example")).toContain("Couldn't reach https://rpc.example");
  });
  it("leaves real RPC errors alone", () => {
    expect(unreachableRpcHint(new Error("method not found"), "http://127.0.0.1:8545")).toBeNull();
  });
});
