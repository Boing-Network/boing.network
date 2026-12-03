import { useEffect, useRef, useState } from "react";
import { explainBoingRpcError, type Block } from "@boing-network/boing-sdk";
import { useIsActive } from "../../lib/activity";
import { useChain } from "../../lib/chain";
import { describePayload, formatBoingAt, humanizeKind, timeAgo } from "../../lib/format";
import { AccountLink, BlockLink, ErrorNote, Loading, Panel, TxLink } from "./common";
import type { ObserverNavigate } from "./ObserverView";

const LATEST_BLOCKS = 10;
/** New blocks every ~2 s; refreshing the list every 10 s is plenty and halves RPC load. */
const POLL_MS = 10_000;

type RecentTx = {
  id: string;
  height: number;
  timestamp: number;
  sender: string;
  kind: string;
  amount?: unknown;
  success: boolean | null;
};

function recentTxs(blocks: Block[]): RecentTx[] {
  const out: RecentTx[] = [];
  for (const b of blocks) {
    b.transactions.forEach((raw, i) => {
      const tx = raw as { sender?: string; payload?: unknown };
      const receipt = b.receipts?.[i];
      if (!receipt?.tx_id) return;
      const { kind, fields } = describePayload(tx.payload);
      out.push({
        id: receipt.tx_id,
        height: b.header.height,
        timestamp: b.header.timestamp,
        sender: tx.sender ?? "",
        kind,
        amount: fields.amount,
        success: receipt.success,
      });
    });
  }
  return out.slice(0, 12);
}

export function ObserverOverview({ navigate }: { navigate: ObserverNavigate }): React.ReactElement {
  const { client, networkInfo } = useChain();
  const [blocks, setBlocks] = useState<Block[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const cache = useRef(new Map<number, Block>());
  // Stop polling while Observer is hidden behind another screen or the window is in the tray.
  const active = useIsActive();

  useEffect(() => {
    let cancelled = false;
    const tick = async () => {
      try {
        const head = await client.chainHeight();
        const heights: number[] = [];
        for (let h = head; h >= 0 && heights.length < LATEST_BLOCKS; h--) heights.push(h);
        const missing = heights.filter((h) => !cache.current.has(h));
        const fetched = await Promise.all(missing.map((h) => client.getBlockByHeight(h, true, false)));
        fetched.forEach((b, i) => {
          if (b) cache.current.set(missing[i], b);
        });
        for (const h of cache.current.keys()) if (!heights.includes(h)) cache.current.delete(h);
        if (cancelled) return;
        setBlocks(heights.map((h) => cache.current.get(h)).filter((b): b is Block => b != null));
        setError(null);
      } catch (e) {
        if (!cancelled) setError(explainBoingRpcError(e));
      } finally {
        if (!cancelled) setNow(Date.now());
      }
    };
    if (!active) return;
    void tick();
    const timer = setInterval(() => void tick(), POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [client, active]);

  const txs = recentTxs(blocks);
  const head = blocks[0]?.header.height ?? networkInfo?.head_height;

  return (
    <>
      <div className="observer__stats">
        <Stat label="Network" value={networkInfo?.chain_name ?? (networkInfo ? `Chain ${networkInfo.chain_id ?? "?"}` : "…")} />
        <Stat label="Latest block" value={head != null ? `#${head.toLocaleString()}` : "…"} />
        <Stat
          label="Finalized"
          value={networkInfo ? `#${networkInfo.finalized_height.toLocaleString()}` : "…"}
        />
        <Stat label="Validators" value={networkInfo ? String(networkInfo.consensus.validator_count) : "…"} />
        <Stat
          label="Block time"
          value={networkInfo ? `${networkInfo.target_block_time_secs}s target` : "…"}
        />
      </div>

      {error && <ErrorNote message={error} />}

      <div className="observer__columns">
        <Panel title="Latest blocks">
          {blocks.length === 0 && !error ? (
            <Loading what="blocks" />
          ) : (
            <table className="observer__table">
              <thead>
                <tr>
                  <th>Block</th>
                  <th>Age</th>
                  <th>Proposer</th>
                  <th className="observer__num">Txs</th>
                </tr>
              </thead>
              <tbody>
                {blocks.map((b) => (
                  <tr key={b.header.height}>
                    <td>
                      <BlockLink height={b.header.height} navigate={navigate} />
                    </td>
                    <td className="observer__muted">{timeAgo(b.header.timestamp, now)}</td>
                    <td>
                      <AccountLink address={b.header.proposer} navigate={navigate} />
                    </td>
                    <td className="observer__num">{b.transactions.length}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>

        <Panel title="Recent transactions">
          {txs.length === 0 ? (
            <p className="observer__muted">
              {blocks.length === 0 ? "Loading…" : `No transactions in the last ${blocks.length} blocks.`}
            </p>
          ) : (
            <table className="observer__table">
              <thead>
                <tr>
                  <th>Transaction</th>
                  <th>Type</th>
                  <th>From</th>
                  <th className="observer__num">Amount</th>
                </tr>
              </thead>
              <tbody>
                {txs.map((t) => (
                  <tr key={t.id} className={t.success === false ? "observer__row--failed" : undefined}>
                    <td>
                      <TxLink id={t.id} navigate={navigate} />
                      <div className="observer__muted observer__small">{timeAgo(t.timestamp, now)}</div>
                    </td>
                    <td>{humanizeKind(t.kind)}</td>
                    <td>{t.sender ? <AccountLink address={t.sender} navigate={navigate} /> : "—"}</td>
                    <td className="observer__num">
                      {t.amount != null ? formatBoingAt(String(t.amount), networkInfo, t.height, 4) : "—"}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
      </div>
    </>
  );
}

function Stat({ label, value }: { label: string; value: string }): React.ReactElement {
  return (
    <div className="observer__stat">
      <div className="observer__stat-label">{label}</div>
      <div className="observer__stat-value">{value}</div>
    </div>
  );
}
