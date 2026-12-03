import { useState, type FormEvent } from "react";
import {
  boingToLedgerUnits,
  buildBoingTokenTransferTransaction,
  buildTransferTransaction,
  explainBoingRpcError,
  fetchNextNonce,
  formatNativeAmount,
  nativeDecimalsAt,
  type AccountState,
} from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { formatBoingAt, shortHex } from "../../lib/format";
import { formatTokenAmount, parseTokenAmount } from "../../lib/dex";
import type { TokenHolding } from "../../lib/tokens";
import {
  prepareBuiltTransaction,
  prepareTransaction,
  signAndSubmit,
  simulatedFeeText,
  walletErrorText,
  type PreparedTx,
  type WalletAccount,
} from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";

type Review = {
  prepared: PreparedTx;
  to: string;
  toName: string | null;
  amountText: string;
  symbol: string;
  feeText: string | null;
};

/** "native" for BOING, else a token id. */
export type SendAsset = string;

const HEX32 = /^(0x)?[0-9a-fA-F]{64}$/;

function errorText(e: unknown): string {
  // Wallet (Rust) errors are strings; RPC errors get the SDK's explanation.
  return typeof e === "string" ? e : explainBoingRpcError(e);
}

export function SendPanel({
  account,
  accountState,
  tokens,
  initialAsset = "native",
  onSent,
  onOpenInObserver,
}: {
  account: WalletAccount;
  accountState: AccountState | null;
  tokens: TokenHolding[];
  initialAsset?: SendAsset;
  onSent: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client, networkInfo } = useChain();
  const [asset, setAsset] = useState<SendAsset>(initialAsset);
  const token = asset === "native" ? null : (tokens.find((t) => t.id === asset) ?? null);
  const [to, setTo] = useState("");
  const [amount, setAmount] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [sentId, setSentId] = useState<string | null>(null);

  const onReview = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const recipient = to.trim();
      let toHex: string;
      let toName: string | null = null;
      if (HEX32.test(recipient)) {
        toHex = `0x${recipient.replace(/^0x/i, "").toLowerCase()}`;
      } else if (/^[a-z0-9][a-z0-9-]*(\.boing)?$/i.test(recipient)) {
        const name = recipient.toLowerCase().endsWith(".boing") ? recipient.toLowerCase() : `${recipient.toLowerCase()}.boing`;
        const record = await client.resolveName(name);
        if (!record) throw new Error(`No account is registered as ${name}.`);
        toHex = record.target.toLowerCase();
        toName = name;
      } else {
        throw new Error("Enter a 32-byte address (0x + 64 hex characters) or a .boing name.");
      }
      if (toHex === account.address.toLowerCase()) throw new Error("That's this account's own address.");

      if (token) {
        const units = parseTokenAmount(amount, token.decimals);
        if (units == null) {
          throw new Error(
            token.decimals === 0
              ? `Enter a whole number of ${token.symbol}.`
              : `Enter an amount like 1.5 (up to ${token.decimals} decimal places).`,
          );
        }
        if (units > token.balance) throw new Error(`Not enough ${token.symbol}.`);
        const nonce = await fetchNextNonce(client, account.address);
        const prepared = await prepareBuiltTransaction(
          client,
          buildBoingTokenTransferTransaction({ nonce, senderHex: account.address, tokenHex: token.id, toHex, amount: units }),
        );
        setReview({
          prepared,
          to: toHex,
          toName,
          amountText: formatTokenAmount(units, token.decimals, token.decimals),
          symbol: token.symbol,
          feeText: simulatedFeeText(prepared.simulation),
        });
        return;
      }

      const info = networkInfo ?? (await client.getNetworkInfo());
      const decimals = nativeDecimalsAt(info.native_currency, info.head_height);
      let units: bigint;
      try {
        units = boingToLedgerUnits(amount, decimals);
      } catch {
        throw new Error(
          decimals === 0 ? "Enter a whole number of BOING." : "Enter an amount like 1.5 (up to 18 decimal places).",
        );
      }
      if (units <= 0n) throw new Error("Enter an amount above zero.");

      const nonce = await fetchNextNonce(client, account.address);
      const prepared = await prepareTransaction(
        client,
        (accessList) => buildTransferTransaction({ nonce, senderHex: account.address, toHex, amount: units, accessList }),
        { read: [account.address, toHex], write: [account.address, toHex] },
      );
      const sim = prepared.simulation;
      const feeText =
        sim.network_fee != null
          ? `${formatNativeAmount(sim.network_fee, sim.network_fee_decimals ?? decimals, { maxFractionDigits: 8 })} BOING`
          : null;
      setReview({ prepared, to: toHex, toName, amountText: formatNativeAmount(units, decimals), symbol: "BOING", feeText });
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const onConfirm = async () => {
    if (!review) return;
    setError(null);
    setBusy(true);
    try {
      const id = await signAndSubmit(client, account.index, review.prepared.tx);
      setSentId(id);
      setReview(null);
      setTo("");
      setAmount("");
      onSent();
    } catch (err) {
      setError(walletErrorText(err) === "The wallet is locked." ? "The wallet locked. Unlock it and try again." : errorText(err));
    } finally {
      setBusy(false);
    }
  };

  if (review) {
    return (
      <div className="wallet__send">
        <h2 className="wallet__h2">Confirm transfer</h2>
        <dl className="wallet__summary">
          <dt>From</dt>
          <dd>
            {account.label} <span className="wallet__mono wallet__muted">{shortHex(account.address)}</span>
          </dd>
          <dt>To</dt>
          <dd>
            {review.toName && <div>{review.toName}</div>}
            <span className="wallet__mono wallet__break">{review.to}</span>
          </dd>
          <dt>Amount</dt>
          <dd className="wallet__strong">
            {review.amountText} {review.symbol}
          </dd>
          <dt>Network fee</dt>
          <dd>{review.feeText ?? "Shown by the node after sending"}</dd>
        </dl>
        <p className="wallet__muted">Transfers can't be reversed. Check the address before you send.</p>
        {error && <p className="wallet__error">{error}</p>}
        <div className="wallet__actions">
          <button type="button" className="wallet__btn" disabled={busy} onClick={() => setReview(null)}>
            Edit
          </button>
          <button type="button" className="wallet__btn wallet__btn--primary" disabled={busy} onClick={() => void onConfirm()}>
            {busy ? "Sending…" : "Sign and send"}
          </button>
        </div>
      </div>
    );
  }

  return (
    <form className="wallet__send" onSubmit={(e) => void onReview(e)}>
      {sentId && (
        <div className="wallet__success" role="status">
          Sent. Transaction{" "}
          <button type="button" className="wallet__link wallet__mono" onClick={() => onOpenInObserver({ kind: "tx", id: sentId })}>
            {shortHex(sentId)}
          </button>{" "}
          is on its way and should appear in a few seconds.
        </div>
      )}
      <label className="wallet__field">
        To
        <input
          value={to}
          onChange={(e) => setTo(e.target.value)}
          placeholder="0x… address or name.boing"
          autoComplete="off"
          spellCheck={false}
        />
      </label>
      {tokens.length > 0 && (
        <label className="wallet__field">
          Asset
          <select
            value={asset}
            onChange={(e) => {
              setAsset(e.target.value);
              setError(null);
            }}
          >
            <option value="native">BOING</option>
            {tokens.map((t) => (
              <option key={t.id} value={t.id}>
                {t.symbol} ({formatTokenAmount(t.balance, t.decimals)})
              </option>
            ))}
          </select>
        </label>
      )}
      <label className="wallet__field">
        Amount ({token?.symbol ?? "BOING"})
        <input
          value={amount}
          onChange={(e) => setAmount(e.target.value)}
          placeholder="0.0"
          inputMode="decimal"
          autoComplete="off"
        />
      </label>
      {token ? (
        <p className="wallet__muted wallet__small">
          Available: {formatTokenAmount(token.balance, token.decimals)} {token.symbol}. The network fee is paid in BOING.
        </p>
      ) : accountState && (
        <p className="wallet__muted wallet__small">
          Available:{" "}
          {accountState.balance_boing ??
            formatBoingAt(accountState.balance, networkInfo, networkInfo?.head_height ?? Number.MAX_SAFE_INTEGER)}{" "}
          BOING
        </p>
      )}
      {error && <p className="wallet__error">{error}</p>}
      <div className="wallet__actions">
        <button
          type="submit"
          className="wallet__btn wallet__btn--primary"
          disabled={busy || to.trim() === "" || amount.trim() === ""}
        >
          {busy ? "Checking…" : "Review"}
        </button>
      </div>
    </form>
  );
}
