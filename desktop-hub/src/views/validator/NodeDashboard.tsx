import { useCallback, useEffect, useRef, useState } from "react";
import { formatNativeAmount, type BoingValidatorInfo, type BoingValidatorsReport } from "@boing-network/boing-sdk";
import { isTauri } from "../../lib/tauri";
import { shortHex } from "../../lib/format";
import { openExternal } from "../../lib/openExternal";
import {
  REWARD_POOL,
  estimateMonthlyPoolReward,
  fetchLocalHealth,
  formatDuration,
  nodeApi,
  type InstallProgress,
  type LocalHealth,
  type NodeInfo,
} from "../../lib/node";
import { CopyText } from "../testnet/CodeBlock";
import { LineChart, SplitBar, compactNumber, type Point } from "../../components/charts/Charts";
import { loadHistory, recordSample, seriesOf, type HistorySample } from "../../lib/validatorHistory";

const REWARD_POOL_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-STAKING-REWARD-POOL.md";
const TOKENOMICS_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md";
/** Within this many blocks of the public tip counts as synced. */
const SYNC_SLACK = 3;
const POLL_MS = 5000;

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

/**
 * "Your validator node" dashboard: install and run the official boing-node from the Hub with one click,
 * then follow sync, on-chain status, uptime, blocks proposed and the mainnet reward rules.
 */
export function NodeDashboard({
  report,
  decimals,
  onRegisterWithNodeKey,
  onRefreshReport,
}: {
  report: BoingValidatorsReport | null;
  decimals: number;
  /** Fill the registration form below with the Hub node's key. */
  onRegisterWithNodeKey: (keyHex: string) => void;
  onRefreshReport: () => void;
}): React.ReactElement | null {
  const desktop = isTauri();
  const [info, setInfo] = useState<NodeInfo | null>(null);
  const [health, setHealth] = useState<LocalHealth | null>(null);
  const [progress, setProgress] = useState<InstallProgress | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showLog, setShowLog] = useState(false);
  const [ports, setPorts] = useState<{ rpc: string; p2p: string } | null>(null);
  const [log, setLog] = useState("");
  const [now, setNow] = useState(() => Date.now() / 1000);
  const firstHealthy = useRef<{ t: number; h: number } | null>(null);
  const [history, setHistory] = useState<HistorySample[]>(() => loadHistory());

  const refresh = useCallback(async () => {
    if (!desktop) return;
    try {
      const i = await nodeApi.info();
      setInfo(i);
      setHealth(i.running ? await fetchLocalHealth() : null);
    } catch (e) {
      setError(String(e));
    }
    setNow(Date.now() / 1000);
  }, [desktop]);

  useEffect(() => {
    void refresh();
    const t = window.setInterval(() => void refresh(), POLL_MS);
    return () => window.clearInterval(t);
  }, [refresh]);

  useEffect(() => {
    if (!desktop) return;
    let un: (() => void) | undefined;
    void nodeApi.onInstallProgress(setProgress).then((u) => (un = u));
    return () => un?.();
  }, [desktop]);

  useEffect(() => {
    if (!showLog || !desktop) return;
    let stop = false;
    const load = () => nodeApi.logTail().then((t) => !stop && setLog(t)).catch(() => {});
    void load();
    const t = window.setInterval(load, POLL_MS);
    return () => {
      stop = true;
      window.clearInterval(t);
    };
  }, [showLog, desktop]);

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
      setProgress(null);
      void refresh();
    }
  };

  if (!desktop) {
    return (
      <div className="tn__section">
        <h4 className="tn__h4">Your validator node</h4>
        <p className="tn__muted">Running a node from the Hub needs the desktop app.</p>
      </div>
    );
  }
  if (!info) return null;

  const networkHeight = report?.height ?? null;
  const localHeight = health?.head_height ?? null;
  const synced = localHeight != null && networkHeight != null && localHeight + SYNC_SLACK >= networkHeight;
  const syncPct =
    localHeight != null && networkHeight ? Math.min(100, (localHeight / Math.max(networkHeight, 1)) * 100) : null;

  // Catch-up rate since this dashboard first saw the node answering, for a rough ETA.
  if (localHeight != null && firstHealthy.current == null) firstHealthy.current = { t: now, h: localHeight };
  if (!info.running) firstHealthy.current = null;
  let eta: string | null = null;
  if (firstHealthy.current && localHeight != null && networkHeight != null && !synced) {
    const dt = now - firstHealthy.current.t;
    const dh = localHeight - firstHealthy.current.h;
    if (dt > 30 && dh > 0) eta = formatDuration(((networkHeight - localHeight) / dh) * dt);
  }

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
  const pct = progress?.total ? Math.round((progress.downloaded / progress.total) * 100) : null;

  return (
    <div className="tn__section">
      <div className="tn__row">
        <h4 className="tn__h4">Your validator node</h4>
        <span className="tn__spacer" />
        {info.running ? (
          <span className={`tn__badge ${synced ? "tn__badge--ok" : "tn__badge--warn"}`}>
            {health == null ? "starting" : synced ? "running, synced" : "running, syncing"}
          </span>
        ) : (
          <span className="tn__badge">{info.installed ? "stopped" : "not installed"}</span>
        )}
      </div>

      {error && <p className="tn__error">{error}</p>}
      {info.lastExit && !info.running && <p className="tn__warn">{info.lastExit}</p>}

      {!info.supported ? (
        <p className="tn__warn">
          There's no {info.release} build for this computer yet (Linux x86-64, macOS Apple silicon and Windows x86-64
          only). Use the manual steps below.
        </p>
      ) : !info.installed ? (
        <div className="tn__card">
          <p className="tn__muted tn__small">
            The Hub downloads the official {info.release} node from GitHub, checks it against the release checksums
            and runs it for you. Closing the window keeps the Hub and the node running in the tray; Quit stops both.
          </p>
          <div className="tn__actions">
            <button
              type="button"
              className="tn__btn tn__btn--primary"
              disabled={!!busy || info.installing}
              onClick={() => void act("Installing…", nodeApi.install)}
            >
              {busy || info.installing
                ? progress?.stage === "verifying"
                  ? "Verifying…"
                  : progress?.stage === "installing"
                    ? "Installing…"
                    : `Downloading${pct != null ? ` ${pct}%` : "…"}`
                : `Install node (${info.release})`}
            </button>
          </div>
        </div>
      ) : (
        <>
          <div className="tn__actions" style={{ marginBottom: 12 }}>
            {info.running ? (
              <button type="button" className="tn__btn" disabled={!!busy} onClick={() => void act("Stopping…", nodeApi.stop)}>
                Stop node
              </button>
            ) : (
              <button
                type="button"
                className="tn__btn tn__btn--primary"
                disabled={!!busy}
                onClick={() =>
                  void act("Starting…", async () => {
                    await nodeApi.ensureKey();
                    await nodeApi.start(true);
                  })
                }
              >
                Start validator node
              </button>
            )}
            {busy && <span className="tn__muted">{busy}</span>}
          </div>

          <div className="tn__grid">
            <Stat
              label="Sync"
              value={
                !info.running
                  ? "—"
                  : localHeight == null
                    ? "starting…"
                    : synced
                      ? "synced"
                      : syncPct != null
                        ? `${syncPct.toFixed(1)}%`
                        : `block ${localHeight.toLocaleString()}`
              }
              hint={
                localHeight != null && networkHeight != null
                  ? `block ${localHeight.toLocaleString()} of ${networkHeight.toLocaleString()}${eta ? `, about ${eta} left` : ""}`
                  : info.running
                    ? "a fresh node takes about 6 to 7 hours to catch up"
                    : undefined
              }
            />
            <Stat
              label="Peers"
              value={health?.p2p ? health.p2p.peer_count : "—"}
              hint={health?.p2p && health.p2p.bootnodes_connected === 0 ? "not connected to the bootnode yet" : undefined}
            />
            <Stat
              label="Node running for"
              value={info.running && info.startedAt ? formatDuration(now - info.startedAt) : "—"}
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
                <button
                  type="button"
                  className="tn__btn tn__btn--primary"
                  disabled={!!busy}
                  onClick={() =>
                    void act("Loading key…", async () => {
                      onRegisterWithNodeKey(await nodeApi.revealKey());
                    })
                  }
                >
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
              {!mine && !synced && info.running && " It's still catching up."}
              {mine && !info.running && " Your validator is registered but this node is stopped, so it's missing its turns."}
            </p>
          </div>
        </>
      )}

      {/* Mainnet beta rewards: real rules only, no promise. */}
      <div className="tn__card" style={{ marginTop: 12 }}>
        <div className="tn__row">
          <strong>BOING to expect at mainnet beta</strong>
          <span className="tn__spacer" />
          <strong>0 BOING</strong>
        </div>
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
      </div>

      {info.installed && (
        <div style={{ marginTop: 12 }}>
          <button type="button" className="tn__link" onClick={() => setShowLog((s) => !s)}>
            {showLog ? "Hide node log" : "Show node log"}
          </button>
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
            {info.rpcPort}; keep that port closed to the internet.{" "}
            {!info.running && !ports && (
              <button
                type="button"
                className="tn__link"
                onClick={() => setPorts({ rpc: String(info.rpcPort), p2p: String(info.p2pPort) })}
              >
                Change ports
              </button>
            )}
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
