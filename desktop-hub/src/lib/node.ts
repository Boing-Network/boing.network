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
  /** libp2p peer id (12D3KooW…) from the data dir's p2p_identity.key; null until the node first starts. */
  peerId: string | null;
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
  /** Stop a node left running from an earlier Hub session. Resolves true when one was stopped. */
  stopStray: () => invoke<boolean>("node_stop_stray"),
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
export const FIRST_SYNC_TIMES = "about 30 minutes on a fast connection, and an hour or more from far away or on a slow disk";

/** Problems a first-time operator commonly hits, recognised from the node log. */
export interface LogHint {
  title: string;
  fix: string;
  /** A one-click fix the Hub can offer next to the hint. */
  action?: "stop-other-node" | "reset-from-snapshot";
}

/** The part of the log written since the Hub last started the node. */
export function currentRun(log: string): string {
  const i = log.lastIndexOf("=== Boing Hub: starting");
  return i >= 0 ? log.slice(i) : log;
}

export function diagnoseLog(log: string): LogHint | null {
  const tail = currentRun(log).slice(-16 * 1024);
  if (/already in use by another boing-node process/i.test(tail))
    return {
      title: "Another node is already using this data folder.",
      fix: "Usually a copy left running from before the Hub restarted or updated. Stop it, then start again.",
      action: "stop-other-node",
    };
  // A node release older than the network's rules rejects every new block the same way, every 2 s.
  if ((tail.match(/Invalid receipts root/g) ?? []).length >= 3)
    return {
      title: "Your node is out of date and can't accept new blocks.",
      fix: "The testnet changed its rules. Update the Hub (Settings, then Check for updates) and restart it; it installs the new node by itself.",
    };
  if (/saved data in .* is inconsistent/i.test(tail))
    return {
      title: "The saved chain data is damaged.",
      fix: "This happens when two nodes shared the folder or the computer lost power while saving. Start over from the latest snapshot. Your node key and wallet are not affected.",
      action: "reset-from-snapshot",
    };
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

export interface LoadProgress {
  stage: "blocks" | "receipts";
  done: number;
  total: number;
  pct: number;
}

/** Latest "Loading saved chain: blocks 57345 of 100000 (57%)" line of the current run, if any. */
export function loadProgress(log: string): LoadProgress | null {
  const re = /Loading saved chain: (blocks|receipts) (\d+) of (\d+) \((\d+)%\)/g;
  let last: RegExpMatchArray | null = null;
  for (const m of currentRun(log).matchAll(re)) last = m;
  if (!last) return null;
  return {
    stage: last[1] as LoadProgress["stage"],
    done: Number(last[2]),
    total: Number(last[3]),
    pct: Math.min(100, Number(last[4])),
  };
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
