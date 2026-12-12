import { useEffect, useState } from "react";
import { type BoingValidatorInfo, type BoingValidatorsReport } from "@boing-network/boing-sdk";
import { shortHex } from "../../lib/format";
import { openExternal } from "../../lib/openExternal";
import { REWARD_POOL, estimateMonthlyPoolReward, formatDuration } from "../../lib/node";
import { CopyText } from "../testnet/CodeBlock";
import { LineChart, SplitBar, compactNumber, type Point } from "../../components/charts/Charts";
import { loadHistory, recordSample, seriesOf, type HistorySample } from "../../lib/validatorHistory";
import { SYNC_SLACK, type HubNode } from "./useHubNode";
import { NodeHelp, NodeProblems, SyncStatus, type NodeActions } from "./NodeParts";

const REWARD_POOL_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-STAKING-REWARD-POOL.md";
const TOKENOMICS_DOC = "https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md";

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
 * The node dashboard shown once setup is done: status, numbers and charts, with tips and settings
 * folded away. Problems show up as short callouts only when they happen.
 */
export function NodeDashboard({
  node,
  actions,
  report,
}: {
  node: HubNode;
  actions: NodeActions;
  report: BoingValidatorsReport | null;
}): React.ReactElement | null {
  const { info, health, localHeight, networkHeight, synced } = node;
  const [history, setHistory] = useState<HistorySample[]>(() => loadHistory());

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

  if (!info) return null;
  const { busy } = actions;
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
  const restoring = info.restoring || busy === "Loading snapshot…";
  const badge = restoring
    ? ["loading snapshot", "tn__badge--warn"]
    : info.running
      ? health == null
        ? ["starting", "tn__badge--warn"]
        : synced
          ? ["running, synced", "tn__badge--ok"]
          : ["running, catching up", "tn__badge--warn"]
      : [info.installed ? "stopped" : "not installed", "tn__badge--warn"];

  return (
    <div className="tn__section">
      <div className="tn__row">
        <h4 className="tn__h4">Your node</h4>
        <span className={`tn__badge ${badge[1]}`}>{badge[0]}</span>
        {info.nodeId && (
          <span className="tn__muted tn__small">
            <span className="tn__mono">{shortHex(info.nodeId, 8, 6)}</span> <CopyText value={info.nodeId} label="Copy id" />
          </span>
        )}
        {info.peerId && (
          <span className="tn__muted tn__small" title={`Peer ID: ${info.peerId}`}>
            Peer ID <span className="tn__mono">{`${info.peerId.slice(0, 8)}…${info.peerId.slice(-6)}`}</span>{" "}
            <CopyText value={info.peerId} label="Copy peer ID" />
          </span>
        )}
        <span className="tn__spacer" />
        {info.installed &&
          !restoring &&
          (info.running ? (
            <button type="button" className="tn__btn" disabled={!!busy} onClick={() => void actions.stop()}>
              Stop
            </button>
          ) : (
            <button type="button" className="tn__btn tn__btn--primary" disabled={!!busy} onClick={() => void actions.start()}>
              {busy ?? "Start"}
            </button>
          ))}
        {!info.installed && (
          <button type="button" className="tn__btn tn__btn--primary" disabled={!!busy || info.installing} onClick={() => void actions.install()}>
            {busy ?? "Install node"}
          </button>
        )}
      </div>

      <div style={{ height: 10 }} />
      <NodeProblems node={node} actions={actions} />
      {mine && !info.running && !restoring && (
        <div className="vd__callout vd__callout--warn">Your validator is registered but this node is stopped, so it's missing its turns.</div>
      )}
      {(info.running || restoring) && !synced && (
        <div className="tn__card" style={{ margin: "10px 0 12px" }}>
          <SyncStatus node={node} actions={actions} />
        </div>
      )}

          <div className="tn__grid">
            <Stat
              label="Sync"
              value={!info.running ? "—" : synced ? "synced" : node.syncPct != null ? `${node.syncPct.toFixed(1)}%` : "starting"}
              hint={localHeight != null ? `block ${localHeight.toLocaleString()}` : undefined}
            />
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


      <NodeHelp node={node} actions={actions} />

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
    </div>
  );
}
