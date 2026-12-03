import { useState, type FormEvent } from "react";
import { useChain } from "../../lib/chain";
import { formatTokenAmount } from "../../lib/dex";
import { shortHex } from "../../lib/format";
import { normalizeTokenId, setWatched, tokenMetadata, type TokenHolding } from "../../lib/tokens";
import type { ObserverRoute } from "../observer/ObserverView";

export function TokensPanel({
  tokens,
  loading,
  error,
  onReload,
  onSend,
  onOpenInObserver,
}: {
  tokens: TokenHolding[] | undefined;
  loading: boolean;
  error: string | null;
  onReload: () => void;
  onSend: (tokenId: string) => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client } = useChain();
  const [watchText, setWatchText] = useState("");
  const [watchError, setWatchError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const onWatch = async (e: FormEvent) => {
    e.preventDefault();
    setWatchError(null);
    const id = normalizeTokenId(watchText);
    if (!id) {
      setWatchError("Enter a token id: 0x followed by 64 hex characters.");
      return;
    }
    setAdding(true);
    try {
      const code = await client.getContractCode(id).catch(() => null);
      const meta = await tokenMetadata(client, id);
      if (!code && !meta.symbol) {
        setWatchError("No contract was found at that id on this network.");
        return;
      }
      setWatched(id, true);
      setWatchText("");
      onReload();
    } finally {
      setAdding(false);
    }
  };

  return (
    <div className="wallet__tokens">
      <div className="wallet__tokens-head">
        <p className="wallet__muted wallet__small">
          Tokens this account holds, found from the network's token directory and the tokens you watch.
        </p>
        <button type="button" className="wallet__btn" onClick={onReload} disabled={loading}>
          {loading ? "Loading…" : "Refresh"}
        </button>
      </div>
      {error && <p className="wallet__error">{error}</p>}
      {tokens && tokens.length === 0 && !loading && <p className="wallet__muted">No tokens yet.</p>}
      {!tokens && loading && <p className="wallet__muted">Looking for tokens…</p>}
      {tokens && tokens.length > 0 && (
        <table className="wallet__table">
          <thead>
            <tr>
              <th>Token</th>
              <th className="wallet__num">Balance</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {tokens.map((t) => (
              <tr key={t.id}>
                <td>
                  <strong>{t.symbol}</strong> <span className="wallet__muted">{t.name}</span>
                  <div>
                    <button
                      type="button"
                      className="wallet__link wallet__mono wallet__small"
                      onClick={() => onOpenInObserver({ kind: "account", address: t.id })}
                    >
                      {shortHex(t.id)}
                    </button>
                  </div>
                </td>
                <td className="wallet__num">{formatTokenAmount(t.balance, t.decimals)}</td>
                <td className="wallet__row-actions">
                  <button type="button" className="wallet__btn wallet__btn--small" disabled={t.balance <= 0n} onClick={() => onSend(t.id)}>
                    Send
                  </button>
                  {t.watched && (
                    <button
                      type="button"
                      className="wallet__btn wallet__btn--small"
                      onClick={() => {
                        setWatched(t.id, false);
                        onReload();
                      }}
                    >
                      Unwatch
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <form className="wallet__watch" onSubmit={(e) => void onWatch(e)}>
        <label className="wallet__field">
          Watch a token
          <input
            value={watchText}
            onChange={(e) => setWatchText(e.target.value)}
            placeholder="0x… token id"
            autoComplete="off"
            spellCheck={false}
          />
        </label>
        <button type="submit" className="wallet__btn" disabled={adding || watchText.trim() === ""}>
          {adding ? "Checking…" : "Watch"}
        </button>
      </form>
      {watchError && <p className="wallet__error">{watchError}</p>}
    </div>
  );
}
