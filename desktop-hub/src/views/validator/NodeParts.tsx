import { useEffect, useState } from "react";
import { openExternal } from "../../lib/openExternal";
import {
  FIRST_SYNC_TIMES,
  diagnoseLog,
  formatBytes,
  formatDuration,
  inCloudSyncedFolder,
  loadProgress,
  nodeApi,
  type LoadProgress,
  type InstallProgress,
  type LogHint,
  type SnapshotProgress,
} from "../../lib/node";
import { CopyText } from "../testnet/CodeBlock";
import { DISCORD_URL } from "../testnet/validatorGuide";
import type { HubNode } from "./useHubNode";

/** No new block for this long while behind looks stuck. */
export const STALL_WARN_S = 10 * 60;
/** No peers for this long means the bootnode isn't reachable. */
export const NO_PEERS_WARN_S = 3 * 60;
/** Loading the saved chain takes a few minutes at most (node testnet-v0.1.27+); past this, point at the log. */
export const LOADING_WARN_S = 15 * 60;
export const IS_WINDOWS = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

export function Progress({ pct, label }: { pct: number | null; label?: string }): React.ReactElement {
  return (
    <div className="vd__progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct ?? undefined} aria-label={label}>
      <div className={`vd__progress-fill${pct == null ? " vd__progress-fill--busy" : ""}`} style={pct == null ? undefined : { width: `${pct}%` }} />
    </div>
  );
}

export interface NodeActions {
  busy: string | null;
  error: string | null;
  installProgress: InstallProgress | null;
  snapProgress: SnapshotProgress | null;
  /** The node's log (read while it's shown or something looks wrong). */
  log: string;
  /** A known problem recognised in the log, if any. */
  hint: LogHint | null;
  /** Progress of loading the saved chain at startup, from the log. */
  loading: LoadProgress | null;
  troubled: boolean;
  install: () => Promise<void>;
  start: () => Promise<void>;
  fastStart: (replace: boolean) => Promise<void>;
  /** Stop a node left over from an earlier Hub session, then start this one. */
  stopOtherAndStart: () => Promise<void>;
  stop: () => Promise<void>;
  act: (label: string, fn: () => Promise<unknown>) => Promise<void>;
  setWantLog: (want: boolean) => void;
}

/** Node actions (install, start, fast start, stop) with progress and the log, shared by the wizard and the dashboard. */
export function useNodeActions(node: HubNode): NodeActions {
  const { desktop, info, refresh } = node;
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [installProgress, setInstallProgress] = useState<InstallProgress | null>(null);
  const [snapProgress, setSnapProgress] = useState<SnapshotProgress | null>(null);
  const [log, setLog] = useState("");
  const [wantLog, setWantLog] = useState(false);

  useEffect(() => {
    if (!desktop) return;
    const uns: Array<() => void> = [];
    void nodeApi.onInstallProgress(setInstallProgress).then((u) => uns.push(u));
    void nodeApi.onSnapshotProgress(setSnapProgress).then((u) => uns.push(u));
    return () => uns.forEach((u) => u());
  }, [desktop]);

  const troubled =
    Boolean(info?.lastExit && !info.running) ||
    (node.stalledFor ?? 0) > STALL_WARN_S ||
    (node.noPeersFor ?? 0) > NO_PEERS_WARN_S ||
    (node.loadingFor ?? 0) > LOADING_WARN_S;
  useEffect(() => {
    const loadingNow = node.loadingFor != null;
    if (!desktop || !(wantLog || troubled || loadingNow)) return;
    let stop = false;
    const load = () => nodeApi.logTail().then((t) => !stop && setLog(t)).catch(() => {});
    void load();
    const t = window.setInterval(load, 5000);
    return () => {
      stop = true;
      window.clearInterval(t);
    };
  }, [wantLog, troubled, desktop, node.loadingFor != null]);

  const act = async (label: string, fn: () => Promise<unknown>) => {
    setBusy(label);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
      setInstallProgress(null);
      setSnapProgress(null);
      void refresh();
    }
  };

  return {
    busy,
    error,
    installProgress,
    snapProgress,
    log,
    hint: troubled || error ? diagnoseLog(log) : null,
    loading: node.loadingFor != null ? loadProgress(log) : null,
    troubled,
    install: () => act("Installing…", nodeApi.install),
    start: () =>
      act("Starting…", async () => {
        await nodeApi.ensureKey();
        await nodeApi.start(true);
      }),
    fastStart: (replace: boolean) =>
      act("Loading snapshot…", async () => {
        await nodeApi.installSnapshot(replace);
        await nodeApi.ensureKey();
        await nodeApi.start(true);
      }),
    stopOtherAndStart: () =>
      act("Starting…", async () => {
        if (!(await nodeApi.stopStray()))
          throw new Error(
            "No leftover Hub node was found. Close the other node (a terminal window, a service or Docker), then start again.",
          );
        await nodeApi.ensureKey();
        await nodeApi.start(true);
      }),
    stop: () => act("Stopping…", nodeApi.stop),
    act,
    setWantLog,
  };
}

/** Problems worth interrupting the user for, each one short. Renders nothing when all is well. */
export function NodeProblems({ node, actions }: { node: HubNode; actions: NodeActions }): React.ReactElement | null {
  const { info } = node;
  if (!info) return null;
  const items: React.ReactNode[] = [];
  if (actions.error) items.push(<p className="tn__error" key="err">{actions.error}</p>);
  if (actions.hint)
    items.push(
      <div className="vd__callout vd__callout--warn" key="hint">
        <strong>{actions.hint.title}</strong> {actions.hint.fix}
        {actions.hint.action === "stop-other-node" && !info.running && (
          <div style={{ marginTop: 8 }}>
            <button type="button" className="tn__btn" disabled={!!actions.busy} onClick={() => void actions.stopOtherAndStart()}>
              Stop the other node and start
            </button>
          </div>
        )}
        {actions.hint.action === "reset-from-snapshot" && !info.running && node.snapshot && (
          <div style={{ marginTop: 8 }}>
            <button type="button" className="tn__btn" disabled={!!actions.busy} onClick={() => void actions.fastStart(true)}>
              Start over from the snapshot
            </button>
          </div>
        )}
      </div>,
    );
  else if (info.lastExit && !info.running && !info.restoring)
    items.push(
      <div className="vd__callout vd__callout--warn" key="exit">
        {info.lastExit}
      </div>,
    );
  if ((node.noPeersFor ?? 0) > NO_PEERS_WARN_S)
    items.push(
      <div className="vd__callout vd__callout--warn" key="peers">
        <strong>Can't reach other nodes.</strong> Some networks and VPNs block port 4001. Turn off a VPN, allow boing-node in
        your firewall, or try another network.
      </div>,
    );
  else if ((node.stalledFor ?? 0) > STALL_WARN_S)
    items.push(
      <div className="vd__callout vd__callout--warn" key="stall">
        <strong>No new blocks for {formatDuration(node.stalledFor!)}.</strong> Try stopping and starting the node. Still
        stuck? Ask on{" "}
        <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
          Discord
        </button>
        .
      </div>,
    );
  if ((node.loadingFor ?? 0) > LOADING_WARN_S)
    items.push(
      <div className="vd__callout vd__callout--warn" key="slowload">
        <strong>Loading is taking longer than usual.</strong> A slow disk or antivirus scanning the data folder are the
        usual causes (see Tips).
      </div>,
    );
  return items.length ? <>{items}</> : null;
}

/** The sync state as one headline, a bar and one short line. */
export function SyncStatus({ node, actions }: { node: HubNode; actions: NodeActions }): React.ReactElement | null {
  const { info, localHeight, networkHeight, synced, syncPct, eta } = node;
  if (!info) return null;
  const snap = actions.snapProgress;
  const snapPct = snap?.total ? Math.min(100, Math.round((snap.done / snap.total) * 100)) : null;
  if (info.restoring || actions.busy === "Loading snapshot…")
    return (
      <div className="vd__status">
        <div className="vd__status-head">
          {snap?.stage === "unpacking" ? "Unpacking the snapshot" : "Downloading the snapshot"}
          {snapPct != null ? ` · ${snapPct}%` : "…"}
        </div>
        <Progress pct={snapPct} label="Snapshot" />
        <p className="tn__muted tn__small">
          {snap?.stage === "unpacking"
            ? "The slow part on Windows. Your node starts by itself after."
            : `${snap ? formatBytes(snap.done) : "0 MB"}${snap?.total ? ` of ${formatBytes(snap.total)}` : ""}`}
        </p>
      </div>
    );
  if (!info.running) return null;
  if (node.loadingFor != null) {
    const load = actions.loading;
    return (
      <div className="vd__status">
        <div className="vd__status-head">
          Loading the saved chain{load ? ` · ${load.pct}%` : ""} · {formatDuration(node.loadingFor)}
        </div>
        <Progress pct={load?.pct ?? null} label="Loading" />
        <p className="tn__muted tn__small">
          {load
            ? `Reading saved ${load.stage}: ${load.done.toLocaleString()} of ${load.total.toLocaleString()}.`
            : "Usually a minute or two. It's working, not stuck."}
        </p>
      </div>
    );
  }
  if (synced)
    return (
      <div className="vd__status">
        <div className="vd__status-head vd__status-head--ok">Synced · block {localHeight?.toLocaleString()}</div>
        <Progress pct={100} label="Sync" />
      </div>
    );
  return (
    <div className="vd__status">
      <div className="vd__status-head">
        Catching up · {syncPct != null ? `${syncPct.toFixed(1)}%` : "…"}
        {eta && <span className="vd__status-eta">about {eta} left</span>}
      </div>
      <Progress pct={syncPct} label="Sync" />
      <p className="tn__muted tn__small">
        {localHeight != null && networkHeight != null
          ? `Block ${localHeight.toLocaleString()} of ${networkHeight.toLocaleString()}`
          : "Connecting…"}
        {!eta && localHeight != null ? " · working out the time left" : ""}
      </p>
    </div>
  );
}

/** Collapsed help: tips to sync faster, keep-awake, data folder, ports, log and starting over from the snapshot. */
export function NodeHelp({
  node,
  actions,
  openInitially = false,
}: {
  node: HubNode;
  actions: NodeActions;
  openInitially?: boolean;
}): React.ReactElement | null {
  const { info, snapshot } = node;
  const [open, setOpen] = useState(openInitially);
  const [showLog, setShowLog] = useState(false);
  const [ports, setPorts] = useState<{ rpc: string; p2p: string } | null>(null);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const crashed = Boolean(info?.lastExit && !info.running);
  const portProblem = /port/i.test(actions.error ?? "") || Boolean(actions.hint?.title.includes("port"));

  useEffect(() => {
    if (crashed || portProblem) setOpen(true);
    if (crashed) setShowLog(true);
  }, [crashed, portProblem]);
  useEffect(() => actions.setWantLog(open && showLog), [open, showLog]);
  if (!info || !info.installed) return null;
  const { busy } = actions;

  return (
    <details className="vd__help" open={open} onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}>
      <summary>Tips and settings</summary>
      <ul className="vd__tiplist">
        <li>
          <label className="vd__toggle">
            <input type="checkbox" checked={info.keepAwake} onChange={(e) => void actions.act("Saving…", () => nodeApi.setKeepAwake(e.target.checked))} /> Keep
            this computer awake while the node runs
          </label>
        </li>
        <li>Close the window to keep the node running in the tray. Quit stops it.</li>
        <li>
          While the Hub is open and you're not using it, it checks for updates every few hours. An update restarts the Hub
          and the node, which comes back on the new release by itself.
        </li>
        <li>
          Antivirus scanning slows the node down: exclude its data folder
          {IS_WINDOWS ? " (Windows Security → Virus & threat protection → Exclusions)" : ""}.{" "}
          <button type="button" className="tn__link" onClick={() => void actions.act("Opening…", nodeApi.openDataDir)}>
            Open data folder
          </button>{" "}
          · <CopyText value={info.dataDir} label="Copy path" />
        </li>
        {inCloudSyncedFolder(info.dataDir) && (
          <li className="tn__warn">The data folder is in a cloud-synced folder. Pause syncing for it.</li>
        )}
        <li>An SSD helps a lot. A first full sync takes {FIRST_SYNC_TIMES}.</li>
      </ul>
      <div className="tn__row" style={{ marginTop: 10 }}>
        <button type="button" className="tn__link" onClick={() => setShowLog((s) => !s)}>
          {showLog ? "Hide node log" : "Show node log"}
        </button>
        {!info.running && !info.restoring && !ports && (
          <button type="button" className="tn__link" onClick={() => setPorts({ rpc: String(info.rpcPort), p2p: String(info.p2pPort) })}>
            Change ports
          </button>
        )}
        {snapshot && info.hasChainData && !info.running && !info.restoring && !confirmReplace && (
          <button type="button" className="tn__link" onClick={() => setConfirmReplace(true)}>
            Start over from the latest snapshot
          </button>
        )}
      </div>
      {confirmReplace && snapshot && (
        <div className="vd__callout">
          Replace the chain data with the snapshot at block {snapshot.height.toLocaleString()}? Your node key and identity are
          kept.{" "}
          <button
            type="button"
            className="tn__btn"
            disabled={!!busy}
            onClick={() => {
              setConfirmReplace(false);
              void actions.fastStart(true);
            }}
          >
            Replace and start
          </button>{" "}
          <button type="button" className="tn__link" onClick={() => setConfirmReplace(false)}>
            Cancel
          </button>
        </div>
      )}
      {ports && !info.running && (
        <div className="tn__row" style={{ marginTop: 10 }}>
          <label className="tn__field" style={{ maxWidth: 140 }}>
            <span>P2P port</span>
            <input inputMode="numeric" value={ports.p2p} onChange={(e) => setPorts({ ...ports, p2p: e.target.value })} />
          </label>
          <label className="tn__field" style={{ maxWidth: 140 }}>
            <span>RPC port</span>
            <input inputMode="numeric" value={ports.rpc} onChange={(e) => setPorts({ ...ports, rpc: e.target.value })} />
          </label>
          <button
            type="button"
            className="tn__btn"
            disabled={!!busy}
            onClick={() =>
              void actions.act("Saving…", async () => {
                await nodeApi.setPorts(Number(ports.rpc), Number(ports.p2p));
                setPorts(null);
              })
            }
          >
            Save
          </button>
          <button type="button" className="tn__link" onClick={() => setPorts(null)}>
            Cancel
          </button>
        </div>
      )}
      {showLog && (
        <>
          <pre className="tn__code" style={{ maxHeight: 260, overflow: "auto", whiteSpace: "pre-wrap" }}>
            {actions.log || "No output yet."}
          </pre>
          <p className="tn__muted tn__small">
            Log: <span className="tn__mono">{info.logPath}</span>
          </p>
        </>
      )}
      <p className="tn__muted tn__small" style={{ marginTop: 8 }}>
        Other nodes reach yours on TCP {info.p2pPort}. Keep RPC port {info.rpcPort} closed to the internet.
      </p>
    </details>
  );
}
