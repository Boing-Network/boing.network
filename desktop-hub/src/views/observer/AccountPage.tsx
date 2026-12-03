import { useCallback, useEffect, useState } from "react";
import { explainBoingRpcError, type BoingAccountTransaction } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { useAsync } from "../../hooks/useAsync";
import { formatBoingAt, humanizeKind, timeAgo } from "../../lib/format";
import { AccountLink, BlockLink, CopyButton, ErrorNote, Field, Fields, Loading, Panel, StatusBadge, TxLink } from "./common";
import type { ObserverNavigate } from "./ObserverView";

const PAGE_SIZE = 25;

export function AccountPage({ address, navigate }: { address: string; navigate: ObserverNavigate }) {
  const { client, networkInfo } = useChain();
  const head = networkInfo?.head_height ?? Number.MAX_SAFE_INTEGER;
  const fmt = (raw: string | undefined, preformatted?: string) =>
    preformatted ?? (raw != null ? formatBoingAt(raw, networkInfo, head) : "—");

  const summary = useAsync(async () => {
    const [account, name, code] = await Promise.all([
      client.getAccount(address),
      client.reverseName(address).catch(() => null),
      client.getContractCode(address).catch(() => null),
    ]);
    return { account, name, code };
  }, [client, address]);

  const [txs, setTxs] = useState<BoingAccountTransaction[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [txError, setTxError] = useState<string | null>(null);
  const [txLoading, setTxLoading] = useState(false);
  const [txLoaded, setTxLoaded] = useState(false);

  const loadTxs = useCallback(
    async (from: string | null) => {
      setTxLoading(true);
      setTxError(null);
      try {
        const page = await client.getAccountTransactions(address, { cursor: from, limit: PAGE_SIZE });
        setTxs((prev) => (from == null ? page.transactions : [...prev, ...page.transactions]));
        setCursor(page.next_cursor);
        setTxLoaded(true);
      } catch (e) {
        setTxError(explainBoingRpcError(e));
      } finally {
        setTxLoading(false);
      }
    },
    [client, address],
  );

  useEffect(() => {
    void loadTxs(null);
  }, [loadTxs]);

  const { data, error, loading, reload } = summary;

  return (
    <>
      <Panel title={data?.code ? "Contract" : "Account"}>
        {loading && data === undefined ? (
          <Loading what="account" />
        ) : error ? (
          <ErrorNote message={error} onRetry={reload} />
        ) : data ? (
          <Fields>
            <Field label="Address">
              <span className="observer__mono observer__break">{address}</span> <CopyButton value={address} />
            </Field>
            {data.name && <Field label="Name">{data.name.display || data.name.name}</Field>}
            <Field label="Balance">{fmt(data.account.balance, data.account.balance_boing)} BOING</Field>
            {data.account.stake !== "0" && (
              <Field label="Staked">{fmt(data.account.stake, data.account.stake_boing)} BOING</Field>
            )}
            {data.account.pending_unbond && data.account.pending_unbond !== "0" && (
              <Field label="Unbonding">
                {fmt(data.account.pending_unbond, data.account.pending_unbond_boing)} BOING
                {data.account.unbond_unlock_height != null && (
                  <span className="observer__muted">
                    {" "}
                    (unlocks at <BlockLink height={data.account.unbond_unlock_height} navigate={navigate} />)
                  </span>
                )}
              </Field>
            )}
            <Field label="Nonce">{data.account.nonce}</Field>
            {data.code && (
              <>
                <Field label="Code size">
                  {Math.floor(data.code.bytecode.replace(/^0x/, "").length / 2).toLocaleString()} bytes
                </Field>
                <Field label="Code hash">
                  <span className="observer__mono observer__break">{data.code.code_hash}</span>
                </Field>
              </>
            )}
          </Fields>
        ) : null}
      </Panel>

      <Panel title="Transactions">
        {txError && <ErrorNote message={txError} onRetry={() => void loadTxs(null)} />}
        {!txLoaded && !txError ? (
          <Loading what="transactions" />
        ) : txs.length === 0 && !txError ? (
          <p className="observer__muted">No transactions for this account yet.</p>
        ) : (
          <table className="observer__table">
            <thead>
              <tr>
                <th>Transaction</th>
                <th>Block</th>
                <th>Type</th>
                <th>Counterparty</th>
                <th className="observer__num">Amount</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {txs.map((t) => {
                const counterparty = t.direction === "out" ? (t.payload.to ?? t.payload.contract) : t.sender;
                return (
                  <tr key={t.tx_id}>
                    <td>
                      <TxLink id={t.tx_id} navigate={navigate} />
                      <div className="observer__muted observer__small">{timeAgo(t.timestamp)}</div>
                    </td>
                    <td>
                      <BlockLink height={t.block_height} navigate={navigate} />
                    </td>
                    <td>
                      <span className={`observer__dir observer__dir--${t.direction}`}>
                        {t.direction === "out" ? "Out" : "In"}
                      </span>{" "}
                      {humanizeKind(t.payload.kind)}
                    </td>
                    <td>
                      {counterparty ? <AccountLink address={counterparty} navigate={navigate} /> : "—"}
                    </td>
                    <td className="observer__num">
                      {t.payload.amount != null ? formatBoingAt(t.payload.amount, networkInfo, t.block_height, 4) : "—"}
                    </td>
                    <td>
                      <StatusBadge success={t.success} error={t.error} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
        {cursor && (
          <div className="observer__more">
            <button type="button" className="observer__btn" disabled={txLoading} onClick={() => void loadTxs(cursor)}>
              {txLoading ? "Loading…" : "Load more"}
            </button>
          </div>
        )}
      </Panel>
    </>
  );
}
