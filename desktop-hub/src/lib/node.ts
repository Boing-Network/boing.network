import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** State of the Hub's built-in node (src-tauri/src/node_runner.rs). */
export interface NodeInfo {
  release: string;
  supported: boolean;
  installed: boolean;
  installing: boolean;
  running: boolean;
  pid: number | null;
  /** Unix seconds the current process started. */
  startedAt: number | null;
  validator: boolean;
  rpcPort: number;
  p2pPort: number;
  autostart: boolean;
  dataDir: string;
  logPath: string;
  lastExit: string | null;
  /** Public node id (0x + 64 hex) of the stored validator key, if one exists. */
  nodeId: string | null;
}

export interface InstallProgress {
  stage: "downloading" | "verifying" | "installing" | "done";
  downloaded: number;
  total: number | null;
}

export const nodeApi = {
  info: () => invoke<NodeInfo>("node_info"),
  install: () => invoke<void>("node_install"),
  start: (validator: boolean) => invoke<void>("node_start", { validator }),
  stop: () => invoke<void>("node_stop"),
  setPorts: (rpcPort: number, p2pPort: number) => invoke<void>("node_set_ports", { rpcPort, p2pPort }),
  logTail: (maxBytes = 32 * 1024) => invoke<string>("node_log_tail", { maxBytes }),
  ensureKey: () => invoke<string>("node_key_ensure"),
  revealKey: () => invoke<string>("node_key_reveal"),
  onInstallProgress: (cb: (p: InstallProgress) => void): Promise<UnlistenFn> =>
    listen<InstallProgress>("node-install-progress", (e) => cb(e.payload)),
};

/** Subset of `boing_health` the dashboard reads from the local node. */
export interface LocalHealth {
  head_height: number;
  client_version?: string;
  chain_id?: number | null;
  p2p?: { peer_count: number; bootnodes: number; bootnodes_connected: number };
}

/** `boing_health` from the local node, or null while it isn't answering yet. */
export async function fetchLocalHealth(rpcPort: number, signal?: AbortSignal): Promise<LocalHealth | null> {
  try {
    const res = await fetch(`http://127.0.0.1:${rpcPort}/`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "boing_health", params: [] }),
      signal,
    });
    if (!res.ok) return null;
    const body = (await res.json()) as { result?: LocalHealth };
    return body.result ?? null;
  } catch {
    return null;
  }
}

/**
 * Staking reward pool rule (crates/boing-tokenomics/src/reward_pool.rs, docs/BOING-STAKING-REWARD-POOL.md).
 * Mainnet only. The beta runs the team validator alone and it is excluded, so nothing is paid until
 * outside validators can join.
 */
export const REWARD_POOL = {
  monthlyBudget: 4_166_666,
  uptimeThresholdPct: 90,
  minShares: 10,
} as const;

/**
 * What one validator would receive for a full month under the pool rule: budget split into
 * max(qualifying, 10) slots, scaled by uptime; nothing below 90%.
 */
export function estimateMonthlyPoolReward(uptimePct: number, qualifyingValidators: number): number {
  if (!(uptimePct >= REWARD_POOL.uptimeThresholdPct)) return 0;
  const slots = Math.max(Math.max(1, Math.floor(qualifyingValidators)), REWARD_POOL.minShares);
  return Math.floor((REWARD_POOL.monthlyBudget / slots) * (Math.min(uptimePct, 100) / 100));
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "—";
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
