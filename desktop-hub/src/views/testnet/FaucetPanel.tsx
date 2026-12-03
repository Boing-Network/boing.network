import { useState } from "react";
import { explainBoingRpcError } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { shortHex } from "../../lib/format";
import type { WalletAccount } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";

const FAUCET_AMOUNT = 20;
const COOLDOWN_LABEL = "24 hours";

export function FaucetPanel({
  account,
  onOpenWallet,
  onOpenInObserver,
}: {
  account: WalletAccount | null;
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client } = useChain();
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const request = async () => {
    if (!account) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const r = await client.faucetRequest(account.address);
      setResult(r.message || `Sent ${r.amount} BOING to ${shortHex(r.to)}.`);
    } catch (e) {
      setError(explainBoingRpcError(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <h3 className="tn__h3">Testnet faucet</h3>
      <p className="tn__muted">
        Get {FAUCET_AMOUNT} testnet BOING for fees, swaps and the validator bond. One request per address every{" "}
        {COOLDOWN_LABEL}. Testnet BOING has no value.
      </p>
      <div className="tn__section">
        {!account ? (
          <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet}>
            Set up a wallet first
          </button>
        ) : (
          <div className="tn__card">
            <div className="tn__row">
              <span>Send to</span>
              <strong>{account.label}</strong>
              <span className="tn__mono tn__muted">{account.address}</span>
            </div>
            <div className="tn__row">
              <button type="button" className="tn__btn tn__btn--primary" disabled={busy} onClick={() => void request()}>
                {busy ? "Requesting…" : "Request testnet BOING"}
              </button>
              <button
                type="button"
                className="tn__link"
                onClick={() => onOpenInObserver({ kind: "account", address: account.address })}
              >
                View account in Observer
              </button>
            </div>
          </div>
        )}
        {result && (
          <div className="tn__success" role="status" style={{ marginTop: 12 }}>
            {result} It arrives with the next block, usually within a few seconds.
          </div>
        )}
        {error && <p className="tn__error">{error}</p>}
      </div>
    </div>
  );
}
