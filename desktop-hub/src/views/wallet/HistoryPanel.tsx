import { useCallback, useEffect, useState } from "react";
import { explainBoingRpcError, type BoingAccountTransaction } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { formatBoingAt, humanizeKind, shortHex, timeAgo } from "../../lib/format";
import type { ObserverRoute } from "../observer/ObserverView";
import { StatusBadge } from "../observer/common";

export function HistoryPanel({
  address,
  onOpenInObserver,
}: {
  address: string;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client, networkInfo } = useChain();
  const [txs, setTxs] = useState<BoingAccountTransaction[] | null>(null);
  const [cursor, setCursor] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  const load = useCallback(
    async (from: string | null) => {
      setLoading(true);
      setError(null);
      try {
        const page = await client.getAccountTransactions(address, { cursor: from, limit: 25 });
        setTxs((prev) => (from == null || prev == null ? page.transactions : [...prev, ...page.transactions]));
        setCursor(page.next_cursor);
      } catch (e) {
        setError(explainBoingRpcError(e));
      } finally {
        setLoading(false);
      }
    },
    [client, address],
  );

  useEffect(() => {
    void load(null);
  }, [load]);

  if (error && txs == null) return <p className="wallet__error">{error}</p>;
  if (txs == null) return <p className="wallet__muted">Loading history…</p>;
  if (txs.length === 0) return <p className="wallet__muted">No transactions yet.</p>;

  return (
    <div>
      <ul className="wallet__history">
        {txs.map((t) => {
          const counterparty = t.direction === "out" ? (t.payload.to ?? t.payload.contract) : t.sender;
          const amount = t.payload.amount != null ? formatBoingAt(t.payload.amount, networkInfo, t.block_height, 6) : null;
          return (
            <li key={t.tx_id}>
              <button type="button" className="wallet__history-row" onClick={() => onOpenInObserver({ kind: "tx", id: t.tx_id })}>
                <span className={`wallet__dir wallet__dir--${t.direction}`}>{t.direction === "out" ? "Sent" : "Received"}</span>
                <span className="wallet__history-main">
                  <span>{humanizeKind(t.payload.kind)}</span>
                  <span className="wallet__muted wallet__small">
                    {counterparty ? `${t.direction === "out" ? "to" : "from"} ${shortHex(counterparty)} · ` : ""}
                    {timeAgo(t.timestamp)}
                  </span>
                </span>
                <span className="wallet__history-amount">
                  {amount != null ? `${t.direction === "out" ? "−" : "+"}${amount}` : ""}
                </span>
                <StatusBadge success={t.success} error={t.error} />
              </button>
            </li>
          );
        })}
      </ul>
      {error && <p className="wallet__error">{error}</p>}
      {cursor && (
        <div className="wallet__actions">
          <button type="button" className="wallet__btn" disabled={loading} onClick={() => void load(cursor)}>
            {loading ? "Loading…" : "Load more"}
          </button>
        </div>
      )}
    </div>
  );
}
