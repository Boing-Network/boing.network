import { feeForGasBaseUnits, formatBoing, nativeDecimalsAt } from "@boing-network/boing-sdk";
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
} from "./common";
import type { ObserverNavigate } from "./ObserverView";

const HEX32 = /^0x[0-9a-f]{64}$/i;
/** Payload fields that hold an account id and should link to the account page. */
const ACCOUNT_FIELDS = new Set(["to", "contract", "node_id", "new_owner", "target"]);
const AMOUNT_FIELDS = new Set(["amount", "value"]);

function byteLength(hex: string): number {
  return Math.floor(hex.replace(/^0x/, "").length / 2);
}

export function TxPage({ txId, navigate }: { txId: string; navigate: ObserverNavigate }): React.ReactElement {
  const { client, networkInfo } = useChain();
  const { data, error, loading, reload } = useAsync(async () => {
    const receipt = await client.getTransactionReceipt(txId);
    if (!receipt) return null;
    const block = await client.getBlockByHeight(receipt.block_height, false, false);
    const tx = (block?.transactions[receipt.tx_index] ?? null) as {
      sender?: string;
      nonce?: number;
      payload?: unknown;
      access_list?: { read?: string[]; write?: string[] };
    } | null;
    return { receipt, block, tx };
  }, [client, txId]);

  if (loading && data === undefined) return <Loading what="transaction" />;
  if (error) return <ErrorNote message={error} onRetry={reload} />;
  if (!data) {
    return (
      <Panel title="Transaction not found">
        <p className="observer__muted observer__break">
          No committed transaction has id {txId}. If it was just sent, it may still be waiting to be included in a
          block.
        </p>
      </Panel>
    );
  }

  const { receipt, block, tx } = data;
  const height = receipt.block_height;
  const { kind, fields } = describePayload(tx?.payload);
  const decimals = nativeDecimalsAt(networkInfo?.native_currency ?? null, height);
  const fee = decimals === 18 && receipt.gas_used > 0 ? `${formatBoing(feeForGasBaseUnits(receipt.gas_used))} BOING` : null;

  return (
    <>
      <Panel title="Transaction">
        <Fields>
          <Field label="Id">
            <span className="observer__mono observer__break">{receipt.tx_id}</span> <CopyButton value={receipt.tx_id} />
          </Field>
          <Field label="Status">
            <StatusBadge success={receipt.success} error={receipt.error} />
            {receipt.error && <span className="observer__fail-reason"> {receipt.error}</span>}
          </Field>
          <Field label="Block">
            <BlockLink height={height} navigate={navigate} />{" "}
            <span className="observer__muted">position {receipt.tx_index}</span>
          </Field>
          {block && (
            <Field label="Time">
              {formatTimestamp(block.header.timestamp)}{" "}
              <span className="observer__muted">({timeAgo(block.header.timestamp)})</span>
            </Field>
          )}
          {tx?.sender && (
            <Field label="From">
              <AccountLink address={tx.sender} navigate={navigate} full />
            </Field>
          )}
          {tx?.nonce != null && <Field label="Nonce">{tx.nonce}</Field>}
          <Field label="Type">{humanizeKind(kind)}</Field>
          {Object.entries(fields).map(([key, value]) => (
            <Field key={key} label={humanizeKind(key)}>
              <PayloadValue
                name={key}
                value={value}
                navigate={navigate}
                format={(v) => `${formatBoingAt(v, networkInfo, height)} BOING`}
              />
            </Field>
          ))}
          <Field label="Gas used">{receipt.gas_used.toLocaleString()}</Field>
          {fee && <Field label="Network fee">{fee}</Field>}
          {receipt.return_data && receipt.return_data !== "0x" && (
            <Field label="Return data">
              <span className="observer__mono observer__break">{receipt.return_data}</span>
            </Field>
          )}
        </Fields>
      </Panel>

      {receipt.logs.length > 0 && (
        <Panel title={`Logs (${receipt.logs.length})`}>
          <ol className="observer__logs">
            {receipt.logs.map((log, i) => (
              <li key={i}>
                {log.topics.map((t, j) => (
                  <div key={j} className="observer__mono observer__break observer__small">
                    <span className="observer__muted">topic {j}: </span>
                    {t}
                  </div>
                ))}
                <div className="observer__mono observer__break observer__small">
                  <span className="observer__muted">data: </span>
                  {log.data || "0x"}
                </div>
              </li>
            ))}
          </ol>
        </Panel>
      )}

      {tx?.access_list && ((tx.access_list.read?.length ?? 0) > 0 || (tx.access_list.write?.length ?? 0) > 0) && (
        <Panel title="Accounts touched">
          <Fields>
            <Field label="Reads">
              <AccountList ids={tx.access_list.read ?? []} navigate={navigate} />
            </Field>
            <Field label="Writes">
              <AccountList ids={tx.access_list.write ?? []} navigate={navigate} />
            </Field>
          </Fields>
        </Panel>
      )}
    </>
  );
}

function AccountList({ ids, navigate }: { ids: string[]; navigate: ObserverNavigate }) {
  if (ids.length === 0) return <span className="observer__muted">None</span>;
  return (
    <span className="observer__list">
      {ids.map((id) => (
        <AccountLink key={id} address={id} navigate={navigate} />
      ))}
    </span>
  );
}

function PayloadValue({
  name,
  value,
  navigate,
  format,
}: {
  name: string;
  value: unknown;
  navigate: ObserverNavigate;
  format: (raw: string) => string;
}): React.ReactElement {
  if (typeof value === "string" && HEX32.test(value) && ACCOUNT_FIELDS.has(name)) {
    return <AccountLink address={value} navigate={navigate} full />;
  }
  if (AMOUNT_FIELDS.has(name) && (typeof value === "string" || typeof value === "number")) {
    return <>{format(String(value))}</>;
  }
  if (typeof value === "string" && /^0x[0-9a-f]*$/i.test(value) && value.length > 66) {
    return (
      <span className="observer__muted">
        {byteLength(value).toLocaleString()} bytes{" "}
        <span className="observer__mono observer__small observer__break">{value.slice(0, 74)}…</span>
      </span>
    );
  }
  if (value == null) return <span className="observer__muted">None</span>;
  if (typeof value === "object") {
    return <pre className="observer__pre">{JSON.stringify(value, null, 2)}</pre>;
  }
  return <span className="observer__break">{String(value)}</span>;
}
