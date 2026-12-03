import { useChain } from "../../lib/chain";
import { useAsync } from "../../hooks/useAsync";
import { describePayload, formatBoingAt, formatTimestamp, humanizeKind, timeAgo } from "../../lib/format";
import {
  AccountLink,
  BlockLink,
  CopyButton,
  ErrorNote,
  Field,
  Fields,
  Loading,
  Panel,
  StatusBadge,
  TxLink,
} from "./common";
import type { ObserverNavigate } from "./ObserverView";

type Props = { height?: number; hash?: string; navigate: ObserverNavigate };

export function BlockPage({ height, hash, navigate }: Props): React.ReactElement {
  const { client, networkInfo } = useChain();
  const { data: block, error, loading, reload } = useAsync(
    () =>
      hash != null ? client.getBlockByHash(hash, true, false) : client.getBlockByHeight(height ?? 0, true, false),
    [client, height, hash],
  );

  if (loading && block === undefined) return <Loading what="block" />;
  if (error) return <ErrorNote message={error} onRetry={reload} />;
  if (!block) {
    return (
      <Panel title="Block not found">
        <p className="observer__muted">
          {hash != null
            ? `No block has hash ${hash}.`
            : `Block #${height?.toLocaleString()} doesn't exist yet. The chain may not have reached it.`}
        </p>
      </Panel>
    );
  }

  const h = block.header;
  return (
    <>
      <Panel
        title={`Block #${h.height.toLocaleString()}`}
        actions={
          <div className="observer__pager">
            {h.height > 0 && (
              <button
                type="button"
                className="observer__btn"
                onClick={() => navigate({ kind: "block", height: h.height - 1 })}
              >
                ← Previous
              </button>
            )}
            <button
              type="button"
              className="observer__btn"
              onClick={() => navigate({ kind: "block", height: h.height + 1 })}
            >
              Next →
            </button>
          </div>
        }
      >
        <Fields>
          {block.hash && (
            <Field label="Hash">
              <span className="observer__mono observer__break">{block.hash}</span> <CopyButton value={block.hash} />
            </Field>
          )}
          <Field label="Time">
            {formatTimestamp(h.timestamp)} <span className="observer__muted">({timeAgo(h.timestamp)})</span>
          </Field>
          <Field label="Proposer">
            <AccountLink address={h.proposer} navigate={navigate} full />
          </Field>
          <Field label="Transactions">{block.transactions.length}</Field>
          <Field label="Parent">
            {h.height > 0 ? <BlockLink height={h.height - 1} navigate={navigate} /> : "Genesis"}{" "}
            <span className="observer__mono observer__muted observer__break">{h.parent_hash}</span>
          </Field>
          <Field label="State root">
            <span className="observer__mono observer__break">{h.state_root}</span>
          </Field>
          <Field label="Tx root">
            <span className="observer__mono observer__break">{h.tx_root}</span>
          </Field>
          <Field label="Receipts root">
            <span className="observer__mono observer__break">{h.receipts_root}</span>
          </Field>
        </Fields>
      </Panel>

      <Panel title="Transactions">
        {block.transactions.length === 0 ? (
          <p className="observer__muted">This block has no transactions.</p>
        ) : (
          <table className="observer__table">
            <thead>
              <tr>
                <th>#</th>
                <th>Transaction</th>
                <th>Type</th>
                <th>From</th>
                <th className="observer__num">Amount</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {block.transactions.map((raw, i) => {
                const tx = raw as { sender?: string; payload?: unknown };
                const receipt = block.receipts?.[i] ?? null;
                const { kind, fields } = describePayload(tx.payload);
                return (
                  <tr key={receipt?.tx_id ?? i}>
                    <td className="observer__muted">{i}</td>
                    <td>{receipt?.tx_id ? <TxLink id={receipt.tx_id} navigate={navigate} /> : "—"}</td>
                    <td>{humanizeKind(kind)}</td>
                    <td>{tx.sender ? <AccountLink address={tx.sender} navigate={navigate} /> : "—"}</td>
                    <td className="observer__num">
                      {fields.amount != null ? formatBoingAt(String(fields.amount), networkInfo, h.height, 4) : "—"}
                    </td>
                    <td>
                      <StatusBadge success={receipt ? receipt.success : null} error={receipt?.error} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </Panel>
    </>
  );
}
