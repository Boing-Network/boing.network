import { useMemo } from "react";
import { formatNativeAmount, type BoingValidatorInfo } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { CodeBlock } from "./CodeBlock";
import { openExternal } from "../../lib/openExternal";
import { shortHex } from "../../lib/format";
import type { WalletAccount } from "../../lib/wallet";
import { useValidatorsReport } from "./useValidatorsReport";
import { CellBar } from "../../components/charts/Charts";
import { BOOTNODES, DISCORD_URL, PEER_JOIN_PAUSED, GUIDE, GUIDE_URL, NODE_RELEASE, NODE_RELEASE_URL, OPERATOR_MANUAL_URL } from "./validatorGuide";

function amount(raw: string | bigint | undefined, decimals: number): string {
  if (raw == null) return "0";
  return formatNativeAmount(raw, decimals, { maxFractionDigits: 4 });
}

function statusBadge(v: BoingValidatorInfo): React.ReactElement {
  const cls = v.status === "active" ? "tn__badge tn__badge--ok" : v.status === "jailed" ? "tn__badge tn__badge--warn" : "tn__badge";
  return <span className={cls}>{v.status}</span>;
}

/**
 * Public validator info: the set ranked by uptime (leaderboard), network parameters and the manual node
 * guide. Running and managing your own validator is in the Validator app.
 */
export function ValidatorsPanel({
  account,
  onOpenValidatorApp,
}: {
  account: WalletAccount | null;
  onOpenValidatorApp: () => void;
}): React.ReactElement {
  const { networkInfo } = useChain();
  const decimals = networkInfo?.native_currency?.decimals ?? 18;
  const { report, error: reportError, reload } = useValidatorsReport();
  const bond = report?.open ? BigInt(report.open.bond) : 100n * 10n ** 18n;
  const ranked = useMemo(
    () =>
      report
        ? [...report.validators].sort(
            (a, b) =>
              Number(b.in_set) - Number(a.in_set) ||
              b.uptime_pct - a.uptime_pct ||
              b.scheduled_proposals - b.missed_proposals - (a.scheduled_proposals - a.missed_proposals),
          )
        : [],
    [report],
  );

  return (
    <div>
      <h3 className="tn__h3">Validators</h3>
      <p className="tn__muted" style={{ marginBottom: 16 }}>
        Anyone can validate the testnet: run a synced node, then register it in the Validator app with a{" "}
        {amount(bond, decimals)} BOING bond from your Hub wallet. You join the set at the next epoch (every{" "}
        {report?.open?.epoch_len ?? 100} blocks). Missing more than 10% of your proposals jails you; the bond is kept
        and you can unjail after {report?.open?.jail_cooldown ?? 500} blocks.
      </p>

      <div className="tn__card" style={{ marginBottom: 16 }}>
        <div className="tn__row">
          <span>Run your own validator from the Hub with one click, then follow its uptime and blocks.</span>
          <span className="tn__spacer" />
          <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenValidatorApp}>
            Open Validator
          </button>
        </div>
      </div>

      {/* Network set */}
      <div className="tn__section">
        <div className="tn__row">
          <h4 className="tn__h4">Validator set and leaderboard</h4>
          <span className="tn__spacer" />
          <button type="button" className="tn__link" onClick={reload}>
            Refresh
          </button>
        </div>
        {reportError && <p className="tn__error">{reportError}</p>}
        {report && (
          <>
            <p className="tn__muted tn__small">
              Ranked by uptime over the liveness window; the tick on each bar marks 90%, below which a validator is
              jailed.
            </p>
            <p className="tn__muted tn__small">
              {report.validators.filter((v) => v.in_set).length} in the set, quorum {report.quorum}, height{" "}
              {report.height.toLocaleString()}
              {report.open?.next_epoch_height != null && `, next epoch at ${report.open.next_epoch_height.toLocaleString()}`}.
            </p>
            <table className="tn__table">
              <thead>
                <tr>
                  <th className="tn__num">#</th>
                  <th>Node</th>
                  <th>Kind</th>
                  <th>Status</th>
                  <th className="tn__num">Uptime</th>
                  <th className="tn__num">Proposed</th>
                  <th className="tn__num">Missed</th>
                  <th className="tn__num">Bond</th>
                </tr>
              </thead>
              <tbody>
                {ranked.map((v, i) => {
                  const own = account && v.owner?.toLowerCase() === account.address.toLowerCase();
                  return (
                    <tr key={v.id} style={own ? { background: "rgba(80, 220, 140, 0.06)" } : undefined}>
                      <td className="tn__num">{i + 1}</td>
                      <td className="tn__mono" title={v.id}>
                        {shortHex(v.id)}
                        {own && " (yours)"}
                      </td>
                      <td>{v.kind}</td>
                      <td>{statusBadge(v)}</td>
                      <td className="tn__num" style={{ whiteSpace: "nowrap" }}>
                        <CellBar value={v.uptime_pct} threshold={90} />
                        {v.uptime_pct.toFixed(1)}%
                      </td>
                      <td className="tn__num">{Math.max(0, v.scheduled_proposals - v.missed_proposals)}</td>
                      <td className="tn__num">
                        {v.missed_proposals}/{v.scheduled_proposals}
                      </td>
                      <td className="tn__num">{amount(v.bond, decimals)}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </>
        )}
      </div>

      {/* Guide */}
      <div className="tn__section">
        <h4 className="tn__h4">Run a node on a server</h4>
        <p className="tn__muted tn__small">
          The Validator app runs the node on this computer. To run it on a server or another machine instead:
        </p>
        <ol className="tn__steps tn__muted">
          <li>
            <strong>Hardware.</strong> At least 2 vCPU, 2 GB RAM and a 10 GB SSD (4 vCPU, 4 GB and 50 GB recommended).
            Inbound TCP 4001 must be reachable; RPC 8545 can stay local.
          </li>
          <li>
            <strong>Get the node.</strong> Download{" "}
            <button type="button" className="tn__link" onClick={() => void openExternal(NODE_RELEASE_URL)}>
              {NODE_RELEASE}
            </button>{" "}
            or newer (Windows and macOS zips are on the same page), or build the Docker image.
            <CodeBlock code={GUIDE.getBinary} />
            <CodeBlock code={GUIDE.getDocker} />
          </li>
          <li>
            <strong>Sync from the bootnodes</strong>{" "}
            {PEER_JOIN_PAUSED
              ? "(none published right now: joining as a peer is paused, so a new node can't sync the public testnet yet; watch boing.network/bootnodes)"
              : `(${BOOTNODES.join(", ")})`}{" "}
            and wait until your height matches the network.
            <CodeBlock code={GUIDE.syncBinary} />
            <CodeBlock code={GUIDE.syncDocker} />
          </li>
          <li>
            <strong>Run as a validator</strong> with your node key in validator.env, then register it in the Validator app.
            <CodeBlock code={GUIDE.runValidator} />
          </li>
          <li>
            <strong>Monitor</strong> and keep it online. If it gets jailed, fix the node, wait out the cooldown and
            unjail in the Validator app.
            <CodeBlock code={GUIDE.monitor} />
          </li>
        </ol>
        <p className="tn__muted tn__small">
          Full details in the{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(GUIDE_URL)}>
            validator guide
          </button>{" "}
          and the{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(OPERATOR_MANUAL_URL)}>
            Node Operator Manual (PDF)
          </button>
          . Questions go to the operators channel on{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
            Discord
          </button>
          .
        </p>
      </div>
    </div>
  );
}
