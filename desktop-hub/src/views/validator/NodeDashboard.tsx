import { useEffect, useState } from "react";
import { formatNativeAmount, type BoingValidatorInfo, type BoingValidatorsReport } from "@boing-network/boing-sdk";
import { shortHex } from "../../lib/format";
import { openExternal } from "../../lib/openExternal";
import {
  FIRST_SYNC_TIMES,
  REWARD_POOL,
  diagnoseLog,
  estimateMonthlyPoolReward,
  formatBytes,
  formatDuration,
  inCloudSyncedFolder,
  nodeApi,
  type InstallProgress,
  type SnapshotProgress,
} from "../../lib/node";
import { CopyText } from "../testnet/CodeBlock";
import { LineChart, SplitBar, compactNumber, type Point } from "../../components/charts/Charts";
import { loadHistory, recordSample, seriesOf, type HistorySample } from "../../lib/validatorHistory";
import { DISCORD_URL } from "../testnet/validatorGuide";
import { SYNC_SLACK, type HubNode } from "./useHubNode";

const REWARD_POOL_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-STAKING-REWARD-POOL.md";
const TOKENOMICS_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md";
/** No new block for this long while behind looks stuck. */
const STALL_WARN_S = 10 * 60;
/** No peers for this long means the bootnode isn't reachable. */
const NO_PEERS_WARN_S = 3 * 60;
/** Loading saved blocks normally takes up to ~20 minutes on Windows; past this, point at the log. */
const LOADING_WARN_S = 45 * 60;
const IS_WINDOWS = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

const fmtTime = (t: number) =>
  new Date(t * 1000).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const fmtTick = (t: number) => new Date(t * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

/** Pool payout curve for validator counts 1..40 at a given uptime. */
function rewardCurve(uptimePct: number): Point[] {
  return Array.from({ length: 40 }, (_, i) => ({ x: i + 1, y: estimateMonthlyPoolReward(Math.max(uptimePct, 90), i + 1) }));
}

function Stat({ label, value, hint }: { label: string; value: React.ReactNode; hint?: React.ReactNode }) {
  return (
    <div className="tn__stat">
      <div className="tn__stat-label">{label}</div>
      <div className="tn__stat-value">{value}</div>
      {hint && <div className="tn__muted tn__small">{hint}</div>}
    </div>
  );
}

function Progress({ pct, label }: { pct: number | null; label?: string }) {
  return (
    <div className="vd__progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct ?? undefined} aria-label={label}>
      <div className={`vd__progress-fill${pct == null ? " vd__progress-fill--busy" : ""}`} style={pct == null ? undefined : { width: `${pct}%` }} />
    </div>
  );
}

function ago(seconds: number): string {
  return seconds < 60 ? `${Math.max(1, Math.round(seconds))}s` : formatDuration(seconds);
}

function snapshotAge(createdAt: string): string {
  const t = Date.parse(createdAt);
  if (!Number.isFinite(t)) return "";
  const h = (Date.now() - t) / 3_600_000;
  return h < 1 ? "less than an hour old" : h < 48 ? `${Math.round(h)} hours old` : `${Math.round(h / 24)} days old`;
}

/**
 * "Your node" dashboard: install and run the official boing-node from the Hub, fast-start it from the
 * published snapshot, and follow its sync with plain-language reassurance and fixes for the common
 * problems, then its on-chain status, uptime, blocks proposed and the mainnet reward rules.
 */
export function NodeDashboard({
  node,
  report,
  decimals,
  onRegister,
  onRefreshReport,
  onOpenServerGuide,
}: {
  node: HubNode;
  report: BoingValidatorsReport | null;
  decimals: number;
  /** Scroll to the registration form (which uses this Hub's node key). */
  onRegister: () => void;
  onRefreshReport: () => void;
  /** Testnet → Validators, where the manual and server steps are. */
  onOpenServerGuide: () => void;
}): React.ReactElement | null {
  const { desktop, info, health, refresh, localHeight, networkHeight, synced, syncPct, eta, snapshot } = node;
  const [installProgress, setInstallProgress] = useState<InstallProgress | null>(null);
  const [snapProgress, setSnapProgress] = useState<SnapshotProgress | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showLog, setShowLog] = useState(false);
  const [ports, setPorts] = useState<{ rpc: string; p2p: string } | null>(null);
  const [confirmReplace, setConfirmReplace] = useState(false);
  const [log, setLog] = useState("");
  const [history, setHistory] = useState<HistorySample[]>(() => loadHistory());

  useEffect(() => {
    if (!desktop) return;
    const uns: Array<() => void> = [];
    void nodeApi.onInstallProgress(setInstallProgress).then((u) => uns.push(u));
    void nodeApi.onSnapshotProgress(setSnapProgress).then((u) => uns.push(u));
    return () => uns.forEach((u) => u());
  }, [desktop]);

  // Read the log while it's shown, or while something looks wrong (to name the likely cause).
  const troubled =
    Boolean(info?.lastExit && !info.running) ||
    (node.stalledFor ?? 0) > STALL_WARN_S ||
    (node.noPeersFor ?? 0) > NO_PEERS_WARN_S ||
    (node.loadingFor ?? 0) > LOADING_WARN_S;
  useEffect(() => {
    if (!desktop || !(showLog || troubled)) return;
    let stop = false;
    const load = () => nodeApi.logTail().then((t) => !stop && setLog(t)).catch(() => {});
    void load();
    const t = window.setInterval(load, 5000);
    return () => {
      stop = true;
      window.clearInterval(t);
    };
  }, [showLog, troubled, desktop]);

  // When the node stops on its own, open the log so its last lines are right there.
  const crashed = Boolean(info?.lastExit && !info.running);
  useEffect(() => {
    if (crashed) setShowLog(true);
  }, [crashed]);

  // Record history (at most once a minute per series) whenever the inputs change.
  useEffect(() => {
    if (!info || !report) return;
    const id = info.nodeId?.toLowerCase();
    const v = id ? report.validators.find((x) => x.id.toLowerCase() === id) : undefined;
    const sample: HistorySample = { t: Math.floor(Date.now() / 1000) };
    if (info.running && health?.head_height != null) sample.behind = Math.max(0, report.height - health.head_height);
    if (v && v.scheduled_proposals > 0) sample.uptime = v.uptime_pct;
    setHistory((h) => recordSample(h, sample));
  }, [info, health, report]);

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

  const start = () =>
    act("Starting…", async () => {
      await nodeApi.ensureKey();
      await nodeApi.start(true);
    });
  const fastStart = (replace: boolean) =>
    act("Loading snapshot…", async () => {
      setConfirmReplace(false);
      await nodeApi.installSnapshot(replace);
      await nodeApi.ensureKey();
      await nodeApi.start(true);
    });

  if (!desktop) {
    return (
      <div className="tn__section">
        <h4 className="tn__h4">Your node</h4>
        <p className="tn__muted">Running a node from the Hub needs the desktop app.</p>
      </div>
    );
  }
  if (!info) return null;

  const mine: BoingValidatorInfo | undefined = info.nodeId
    ? report?.validators.find((v) => v.id.toLowerCase() === info.nodeId!.toLowerCase())
    : undefined;
  const proposed = mine ? Math.max(0, mine.scheduled_proposals - mine.missed_proposals) : null;
  const openInSet = report?.validators.filter((v) => v.kind === "open" && v.in_set).length ?? 0;
  const assumedValidators = Math.max(openInSet + (mine?.in_set ? 0 : 1), 1);
  const uptimeForEstimate = mine && mine.scheduled_proposals > 0 ? mine.uptime_pct : 100;
  const monthly = estimateMonthlyPoolReward(uptimeForEstimate, assumedValidators);

  const behind = info.running && localHeight != null && networkHeight != null ? Math.max(0, networkHeight - localHeight) : null;
  const uptimeNow = mine && mine.scheduled_proposals > 0 ? mine.uptime_pct : null;
  const installPct = installProgress?.total ? Math.round((installProgress.downloaded / installProgress.total) * 100) : null;
  const snapPct = snapProgress?.total ? Math.min(100, Math.round((snapProgress.done / snapProgress.total) * 100)) : null;
  const restoring = info.restoring || busy === "Loading snapshot…";
  const hint = troubled || error ? diagnoseLog(log) : null;
  const portProblem = /port/i.test(error ?? "") || /port/i.test(info.lastExit ?? "") || hint?.title.includes("port");
  const cloudFolder = inCloudSyncedFolder(info.dataDir);
  const freshNode = !info.running && !info.hasChainData && !restoring;
  // Stats and charts are empty noise until the node has run once.
  const showStats = info.running || info.hasChainData || Boolean(mine);

  const badge = restoring
    ? ["loading snapshot", "tn__badge--warn"]
    : info.running
      ? health == null
        ? ["starting", "tn__badge--warn"]
        : synced
          ? ["running, synced", "tn__badge--ok"]
          : ["running, catching up", "tn__badge--warn"]
      : [info.installed ? "stopped" : "not installed", ""];

  return (
    <div className="tn__section">
      <div className="tn__row">
        <h4 className="tn__h4">Your node</h4>
        <span className="tn__spacer" />
        <span className={`tn__badge ${badge[1]}`}>{badge[0]}</span>
      </div>

      {error && <p className="tn__error">{error}</p>}
      {info.lastExit && !info.running && !restoring && <p className="tn__warn">{info.lastExit}</p>}
      {hint && (
        <div className="vd__callout vd__callout--warn">
          <strong>{hint.title}</strong> {hint.fix}
        </div>
      )}
      {portProblem && !info.running && !ports && (
        <p className="tn__small">
          <button type="button" className="tn__link" onClick={() => setPorts({ rpc: String(info.rpcPort), p2p: String(info.p2pPort) })}>
            Change the node's ports
          </button>
        </p>
      )}

      {!info.supported ? (
        <div className="vd__callout">
          The Hub can't run a node on this computer yet: there's no {info.release} build for it (the Hub runs the node on
          Windows x86-64, macOS with Apple silicon and Linux x86-64; Intel Macs aren't supported). You can still run a
          node on a Linux server or with Docker and register it below.{" "}
          <button type="button" className="tn__link" onClick={onOpenServerGuide}>
            See the server steps
          </button>
        </div>
      ) : !info.installed ? (
        <div className="tn__card">
          <p className="tn__muted tn__small">
            The Hub downloads the official {info.release} node from GitHub, checks it against the release
            checksums and runs it for you. Closing the window keeps the Hub and the node running in the tray; Quit stops
            both.
          </p>
          <div className="tn__actions">
            <button
              type="button"
              className="tn__btn tn__btn--primary"
              disabled={!!busy || info.installing}
              onClick={() => void act("Installing…", nodeApi.install)}
            >
              {busy || info.installing
                ? installProgress?.stage === "verifying"
                  ? "Verifying…"
                  : installProgress?.stage === "installing"
                    ? "Installing…"
                    : `Downloading${installPct != null ? ` ${installPct}%` : "…"}`
                : `Install the node`}
            </button>
          </div>
        </div>
      ) : (
        <>
          {/* Start: fast start from the snapshot when this node has no chain data yet. */}
          {freshNode && (
            <div className="tn__card vd__start" style={{ marginBottom: 12 }}>
              {snapshot ? (
                <>
                  <strong>How do you want to start?</strong>
                  <div className="vd__choices">
                    <div className="vd__choice vd__choice--recommended">
                      <div className="tn__row">
                        <strong>Fast start</strong>
                        <span className="tn__badge tn__badge--ok">recommended</span>
                      </div>
                      <p className="tn__muted tn__small">
                        Download a recent copy of the chain ({formatBytes(snapshot.sizeBytes)}, block{" "}
                        {snapshot.height.toLocaleString()}, {snapshotAge(snapshot.createdAt)}) and continue from there.
                        Usually ready in under an hour.
                      </p>
                      <button type="button" className="tn__btn tn__btn--primary" disabled={!!busy} onClick={() => void fastStart(false)}>
                        Fast start
                      </button>
                    </div>
                    <div className="vd__choice">
                      <strong>Sync from the beginning</strong>
                      <p className="tn__muted tn__small">
                        Download and check every block yourself. A first sync takes {FIRST_SYNC_TIMES}.
                      </p>
                      <button type="button" className="tn__btn" disabled={!!busy} onClick={() => void start()}>
                        Start and sync everything
                      </button>
                    </div>
                  </div>
                  <p className="tn__muted tn__small">
                    The snapshot is published by the Boing team and checked against its SHA-256 before use. It has no
                    keys in it. Your node trusts it for the history up to block {snapshot.height.toLocaleString()} and
                    checks every block after that itself.
                  </p>
                </>
              ) : (
                <>
                  <p className="tn__muted tn__small">
                    Your node downloads and checks the whole chain first. That takes {FIRST_SYNC_TIMES}
                    {snapshot === undefined ? "." : ". You can keep using your computer meanwhile."}
                  </p>
                  <div className="tn__actions">
                    <button type="button" className="tn__btn tn__btn--primary" disabled={!!busy} onClick={() => void start()}>
                      Start my node
                    </button>
                  </div>
                </>
              )}
              {IS_WINDOWS && (
                <p className="tn__muted tn__small">
                  Windows may ask whether boing-node can use the network. Choose <strong>Allow</strong>, so other nodes
                  can reach yours.
                </p>
              )}
            </div>
          )}

          {restoring && (
            <div className="tn__card">
              <strong>
                {snapProgress?.stage === "unpacking" ? "Unpacking the snapshot" : "Downloading the snapshot"}
                {snapPct != null ? ` ${snapPct}%` : "…"}
              </strong>
              <Progress pct={snapPct} label="Snapshot" />
              <p className="tn__muted tn__small">
                {snapProgress?.stage === "unpacking"
                  ? "Writing a few hundred thousand small files; this is the slow part on Windows. The node starts by itself when it's done."
                  : `${snapProgress ? formatBytes(snapProgress.done) : "0 MB"}${snapProgress?.total ? ` of ${formatBytes(snapProgress.total)}` : ""}. The node starts by itself when it's done.`}
              </p>
            </div>
          )}

          {!freshNode && !restoring && (
            <div className="tn__actions" style={{ marginBottom: 12 }}>
              {info.running ? (
                <button type="button" className="tn__btn" disabled={!!busy} onClick={() => void act("Stopping…", nodeApi.stop)}>
                  Stop node
                </button>
              ) : (
                <button type="button" className="tn__btn tn__btn--primary" disabled={!!busy} onClick={() => void start()}>
                  Start my node
                </button>
              )}
              {busy && <span className="tn__muted">{busy}</span>}
            </div>
          )}

          {/* Sync status in plain words, so a long first sync never looks like a hang. */}
          {info.running && (
            <div className="tn__card vd__sync" style={{ marginBottom: 12 }}>
              {node.loadingFor != null ? (
                <>
                  <strong>Loading the chain from disk… ({formatDuration(node.loadingFor)})</strong>
                  <Progress pct={null} label="Loading" />
                  <p className="tn__muted tn__small">
                    After a restart or a fast start the node reads its saved blocks before it answers. That can take 15 to
                    20 minutes on Windows and a few minutes elsewhere. It's working, not stuck.
                  </p>
                  {node.loadingFor > LOADING_WARN_S && (
                    <p className="tn__warn tn__small">
                      This is taking longer than usual. A slow disk or antivirus scanning the data folder are the common
                      causes; see the tips below and the node log.
                    </p>
                  )}
                </>
              ) : synced ? (
                <>
                  <strong>Synced. Your node is up to date with the network.</strong>
                  <p className="tn__muted tn__small">
                    Block {localHeight?.toLocaleString()}.{" "}
                    {mine
                      ? "Keep it running so it doesn't miss its turns."
                      : "You can register it as a validator now (below)."}
                  </p>
                </>
              ) : (
                <>
                  <div className="tn__row">
                    <strong>Catching up with the network{syncPct != null ? `: ${syncPct.toFixed(1)}%` : "…"}</strong>
                    <span className="tn__spacer" />
                    {eta && <span className="tn__muted tn__small">about {eta} left</span>}
                  </div>
                  <Progress pct={syncPct} label="Sync" />
                  <p className="tn__muted tn__small">
                    {localHeight != null && networkHeight != null
                      ? `Block ${localHeight.toLocaleString()} of ${networkHeight.toLocaleString()}. `
                      : ""}
                    {node.stalledFor != null && node.stalledFor < STALL_WARN_S && localHeight
                      ? `Last new block ${ago(node.stalledFor)} ago. `
                      : ""}
                    {eta ? "The estimate settles after a few minutes. " : "Working out how long this will take… "}A first
                    sync from the beginning takes {FIRST_SYNC_TIMES}.
                  </p>
                  {(node.stalledFor ?? 0) > STALL_WARN_S && (node.noPeersFor ?? 0) <= NO_PEERS_WARN_S && (
                    <p className="tn__warn tn__small">
                      No new blocks for {formatDuration(node.stalledFor!)}. If it stays like this, stop and start the node.
                      Still stuck? Ask in the operators channel on{" "}
                      <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
                        Discord
                      </button>{" "}
                      with the last lines of the node log.
                    </p>
                  )}
                </>
              )}
              {(node.noPeersFor ?? 0) > NO_PEERS_WARN_S && (
                <p className="tn__warn tn__small">
                  Your node hasn't connected to any other node for {formatDuration(node.noPeersFor!)}. Some networks
                  (offices, schools, some ISPs and VPNs) block port 4001. Try turning off a VPN, allowing boing-node in
                  your firewall, or another network such as a phone hotspot.
                </p>
              )}
            </div>
          )}

          {/* Tips while catching up. */}
          {(info.running || info.hasChainData) && !synced && !restoring && (
            <details className="tn__card vd__tips" open={!synced}>
              <summary>
                <strong>Help your node sync faster</strong>
              </summary>
              <ul className="vd__tiplist">
                <li>
                  <label className="vd__toggle">
                    <input
                      type="checkbox"
                      checked={info.keepAwake}
                      onChange={(e) => void act("Saving…", () => nodeApi.setKeepAwake(e.target.checked))}
                    />{" "}
                    Keep this computer awake while the node runs
                  </label>
                  <span className="tn__muted tn__small">
                    {" "}
                    {info.keepAwake
                      ? info.keepingAwake
                        ? "(on now; the screen can still turn off)"
                        : "(turns on when the node runs)"
                      : "(a sleeping computer stops syncing and misses validator turns)"}
                  </span>
                </li>
                <li>
                  Close the window instead of quitting: the Hub and the node keep running in the tray. Quit stops both. On
                  a laptop, keep it plugged in.
                </li>
                <li>
                  Antivirus scanning slows the node a lot. Add the node's data folder as an exclusion
                  {IS_WINDOWS ? " (Windows Security → Virus & threat protection → Exclusions)" : ""}:{" "}
                  <button type="button" className="tn__link" onClick={() => void act("Opening…", nodeApi.openDataDir)}>
                    Open data folder
                  </button>{" "}
                  · <CopyText value={info.dataDir} label="Copy its path" />
                </li>
                {cloudFolder && (
                  <li className="tn__warn">
                    The data folder is inside a cloud-synced folder (OneDrive, Dropbox, Google Drive or iCloud). Pause
                    syncing for it, or the chain data will sync very slowly.
                  </li>
                )}
                <li>An SSD is much faster than a hard drive. The testnet needs about 10 GB of free space.</li>
              </ul>
            </details>
          )}

          {showStats && (
            <>
          <div className="tn__grid">
            <Stat
              label="Peers"
              value={health?.p2p ? health.p2p.peer_count : "—"}
              hint={
                health?.p2p
                  ? health.p2p.bootnodes_connected > 0
                    ? "connected to the bootnode"
                    : "not connected to the bootnode yet"
                  : undefined
              }
            />
            <Stat
              label="Node running for"
              value={info.running && info.startedAt ? formatDuration(node.now - info.startedAt) : "—"}
              hint={info.autostart ? "restarts when the Hub opens" : undefined}
            />
            <Stat
              label="On-chain uptime"
              value={mine ? `${mine.uptime_pct.toFixed(1)}%` : "—"}
              hint={mine ? `${mine.missed_proposals} missed of ${mine.scheduled_proposals} scheduled` : "after you register"}
            />
            <Stat
              label="Blocks proposed"
              value={proposed != null ? proposed.toLocaleString() : "—"}
              hint={
                mine
                  ? `in the liveness window (last ${report?.open?.liveness_window?.toLocaleString() ?? "1,000"} blocks)`
                  : "after you register"
              }
            />
            <Stat
              label="Validator status"
              value={mine ? `${mine.status}${mine.in_set ? ", in set" : ""}` : "not registered"}
              hint={mine ? `bond ${formatNativeAmount(mine.bond, decimals, { maxFractionDigits: 2 })} BOING` : undefined}
            />
          </div>

          <div className="hc-grid">
            <LineChart
              title="On-chain uptime"
              points={seriesOf(history, "uptime")}
              yDomain={[Math.min(80, ...seriesOf(history, "uptime").map((p) => Math.floor(p.y) - 2)), 100]}
              formatX={fmtTime}
              xTickFormat={fmtTick}
              formatY={(v) => `${v.toFixed(v % 1 === 0 ? 0 : 1)}%`}
              reference={{ y: 90, label: "90%: jail line and pool minimum" }}
              empty={mine ? "Recording. A point is added each minute while the Hub is open." : "Shows once your validator is registered and scheduled."}
              note={uptimeNow != null ? `Now ${uptimeNow.toFixed(1)}%, over the liveness window. Recorded by this Hub while it's open.` : "Recorded by this Hub while it's open."}
            />
            <LineChart
              title="Blocks behind the network"
              points={seriesOf(history, "behind")}
              formatX={fmtTime}
              xTickFormat={fmtTick}
              formatY={(v) => `${Math.round(v).toLocaleString()} blocks`}
              yTickFormat={compactNumber}
              empty={info.running ? "Recording. A point is added each minute." : "Start the node to track its sync."}
              note={behind != null ? (behind <= SYNC_SLACK ? "In sync with the public RPC." : `${behind.toLocaleString()} blocks to go.`) : "Local node height compared with the public RPC."}
            />
            <SplitBar
              title="Your proposals in the liveness window"
              parts={[
                { label: "Proposed", value: proposed ?? 0, tone: "series" },
                { label: "Missed", value: mine?.missed_proposals ?? 0, tone: "critical" },
              ]}
              note={`Last ${report?.open?.liveness_window?.toLocaleString() ?? "1,000"} produced blocks. Missing more than 10% jails the validator.`}
            />
          </div>

          <div className="tn__card" style={{ marginTop: 12 }}>
            <div className="tn__row">
              <span>Node id</span>
              <span className="tn__mono tn__small" title={info.nodeId ?? ""}>
                {info.nodeId ? shortHex(info.nodeId, 10, 8) : "created on first start"}
              </span>
              {info.nodeId && <CopyText value={info.nodeId} label="Copy" />}
              <span className="tn__spacer" />
              {info.nodeId && !mine && (
                <button type="button" className={`tn__btn${synced ? " tn__btn--primary" : ""}`} disabled={!!busy} onClick={onRegister}>
                  Register this node
                </button>
              )}
              <button type="button" className="tn__link" onClick={onRefreshReport}>
                Refresh
              </button>
            </div>
            <p className="tn__muted tn__small">
              The node key is kept in your system's credential store and passed to the node when it starts.
              {!mine && " Register once your node is synced, so it can produce its turns from the next epoch."}
              {mine && !info.running && " Your validator is registered but this node is stopped, so it's missing its turns."}
            </p>
          </div>
            </>
          )}
        </>
      )}

      {/* Mainnet beta rewards: real rules only, no promise. */}
      <details className="tn__card" style={{ marginTop: 12 }}>
        <summary className="tn__row">
          <strong>BOING to expect at mainnet beta</strong>
          <span className="tn__spacer" />
          <strong>0 BOING</strong>
        </summary>
        <p className="tn__muted tn__small">
          Testnet BOING has no value and running a testnet validator doesn't earn mainnet BOING. The mainnet beta
          (planned for mid-January 2027) runs only the team's validator, and the staking reward pool pays nothing until
          outside validators can join mainnet.
        </p>
        <p className="tn__muted tn__small">
          Once they can, the pool pays up to {REWARD_POOL.monthlyBudget.toLocaleString()} BOING a month, split between
          validators with at least {REWARD_POOL.uptimeThresholdPct}% uptime, at most 1/{REWARD_POOL.minShares} each.
          With {mine && mine.scheduled_proposals > 0 ? `an uptime like yours (${uptimeForEstimate.toFixed(1)}%)` : "100% uptime"}{" "}
          and {assumedValidators} validator
          {assumedValidators === 1 ? "" : "s"} qualifying, a mainnet validator would get about{" "}
          <strong>{monthly.toLocaleString()} BOING a month</strong>. This is an estimate under today's rules, not a
          promise; the rules can change before then.
        </p>
        <LineChart
          title="Estimated monthly pool reward by number of qualifying validators"
          points={rewardCurve(uptimeForEstimate)}
          step
          formatX={(n) => `${Math.round(n)} validator${Math.round(n) === 1 ? "" : "s"}`}
          xTickFormat={(n) => String(Math.round(n))}
          formatY={(v) => `${Math.round(v).toLocaleString()} BOING`}
          yTickFormat={compactNumber}
          marker={{ x: assumedValidators, label: `today's set: ${assumedValidators}` }}
          height={170}
          note="Mainnet only, after outside validators can join. Flat up to 10 validators (each capped at 1/10), then the budget is shared."
        />
        <div className="tn__row">
          <button type="button" className="tn__link" onClick={() => void openExternal(REWARD_POOL_DOC)}>
            Reward pool rules
          </button>
          <button type="button" className="tn__link" onClick={() => void openExternal(TOKENOMICS_DOC)}>
            Tokenomics and testnet
          </button>
        </div>
      </details>

      {info.installed && (
        <div style={{ marginTop: 12 }}>
          <div className="tn__row">
            <button type="button" className="tn__link" onClick={() => setShowLog((s) => !s)}>
              {showLog ? "Hide node log" : "Show node log"}
            </button>
            {!info.running && !ports && !restoring && (
              <button type="button" className="tn__link" onClick={() => setPorts({ rpc: String(info.rpcPort), p2p: String(info.p2pPort) })}>
                Change ports
              </button>
            )}
            {snapshot && info.hasChainData && !info.running && !restoring && !confirmReplace && (
              <button type="button" className="tn__link" onClick={() => setConfirmReplace(true)}>
                Start over from the latest snapshot
              </button>
            )}
          </div>
          {confirmReplace && snapshot && (
            <div className="vd__callout">
              Replace this node's chain data with the snapshot at block {snapshot.height.toLocaleString()}? Its node key,
              peer identity and validator safety records are kept.{" "}
              <button type="button" className="tn__btn" disabled={!!busy} onClick={() => void fastStart(true)}>
                Replace and start
              </button>{" "}
              <button type="button" className="tn__link" onClick={() => setConfirmReplace(false)}>
                Cancel
              </button>
            </div>
          )}
          {showLog && (
            <>
              <pre className="tn__code" style={{ maxHeight: 260, overflow: "auto", whiteSpace: "pre-wrap" }}>
                {log || "No output yet."}
              </pre>
              <p className="tn__muted tn__small">
                Log: <span className="tn__mono">{info.logPath}</span>
                <br />
                Data: <span className="tn__mono">{info.dataDir}</span>
              </p>
            </>
          )}
          <p className="tn__muted tn__small">
            Other nodes reach yours on TCP {info.p2pPort}; allow it if your firewall asks. Its RPC uses port{" "}
            {info.rpcPort}; keep that port closed to the internet.
          </p>
          {ports && !info.running && (
            <div className="tn__row">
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
                  void act("Saving…", async () => {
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
        </div>
      )}
    </div>
  );
}
