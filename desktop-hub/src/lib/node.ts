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
  /** The data dir already holds chain data (an earlier sync or a snapshot). */
  hasChainData: boolean;
  /** A snapshot is being downloaded or unpacked. */
  restoring: boolean;
  /** Keep the computer awake while the node runs (setting). */
  keepAwake: boolean;
  /** The keep-awake hold is active right now. */
  keepingAwake: boolean;
}

/** Latest published chain snapshot (release tag snapshot-testnet). */
export interface SnapshotManifest {
  chainId: number;
  height: number;
  createdAt: string;
  file: string;
  sizeBytes: number;
  sha256: string;
}

export interface SnapshotProgress {
  stage: "downloading" | "unpacking" | "done";
  done: number;
  total: number | null;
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
  setKeepAwake: (keepAwake: boolean) => invoke<void>("node_set_keep_awake", { keepAwake }),
  openDataDir: () => invoke<void>("node_open_data_dir"),
  snapshotInfo: () => invoke<SnapshotManifest | null>("node_snapshot_info"),
  installSnapshot: (replace: boolean) => invoke<SnapshotManifest>("node_snapshot_install", { replace }),
  onSnapshotProgress: (cb: (p: SnapshotProgress) => void): Promise<UnlistenFn> =>
    listen<SnapshotProgress>("node-snapshot-progress", (e) => cb(e.payload)),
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

/**
 * `boing_health` from the Hub's own node, or null while it isn't answering yet. Fetched by the Rust
 * side: the node's CORS list doesn't include the Hub webview's origin.
 */
export async function fetchLocalHealth(): Promise<LocalHealth | null> {
  try {
    return await invoke<LocalHealth | null>("node_health");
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

/**
 * Measured first-sync times from genesis on the public testnet (docs: nodes/run-a-node, "First sync").
 * Shown before and during a sync so a slow start doesn't look like a hang.
 */
export const FIRST_SYNC_TIMES = "about 5 hours near the US East coast, 6 to 10 hours from Europe, and 12 to 24 hours or more from Asia or on a slow disk";

/** Problems a first-time operator commonly hits, recognised from the node log. */
export interface LogHint {
  title: string;
  fix: string;
}

export function diagnoseLog(log: string): LogHint | null {
  const tail = log.slice(-16 * 1024);
  if (/address already in use|os error 10048|os error 98\b|AddrInUse/i.test(tail))
    return {
      title: "Another program is using the node's port.",
      fix: "Usually a second copy of the node (an older install, Docker or a terminal window). Close it, or change this node's ports, then start again.",
    };
  if (/no space left|os error 112\b|os error 28\b|disk full/i.test(tail))
    return { title: "The disk is full.", fix: "Free some space (the testnet needs about 10 GB and grows over time), then start again." };
  if (/permission denied|access is denied|os error 5\b|os error 13\b/i.test(tail))
    return {
      title: "The node was denied access to a file.",
      fix: "Antivirus software often does this. Add the node's data folder as an exclusion, then start again.",
    };
  if (/ping.*time(d)? ?out|dial.*(fail|error)|connection refused|bootnode.*(unreachable|fail)/i.test(tail))
    return {
      title: "The node can't reach the bootnode.",
      fix: "Your network may block outgoing connections on port 4001. Try another network (a phone hotspot is a quick test), turn off a VPN, or allow the node in your firewall.",
    };
  return null;
}

/** True when a path sits inside a folder a cloud-sync client watches; syncing the chain there is very slow. */
export function inCloudSyncedFolder(path: string): boolean {
  return /[\\/](OneDrive|Dropbox|Google Drive|iCloud Drive|Mobile Documents)[\\/ -]/i.test(path);
}

export function formatBytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "—";
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  if (n >= 1024 ** 2) return `${Math.round(n / 1024 ** 2)} MB`;
  return `${Math.max(1, Math.round(n / 1024))} KB`;
}
