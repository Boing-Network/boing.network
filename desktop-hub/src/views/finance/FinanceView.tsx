import { useState } from "react";
import { useChain } from "../../lib/chain";
import { loadDexMarket } from "../../lib/dex";
import { useWallet } from "../../lib/walletContext";
import { useAsync } from "../../hooks/useAsync";
import type { ObserverRoute } from "../observer/ObserverView";
import { SwapPanel } from "./SwapPanel";
import { PoolsPanel } from "./PoolsPanel";
import { PortfolioPanel } from "./PortfolioPanel";
import "./finance.css";

type Tab = "swap" | "pools" | "portfolio";

export function FinanceView({
  onOpenWallet,
  onOpenInObserver,
}: {
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client, networkInfo } = useChain();
  const { status, account } = useWallet();
  const [tab, setTab] = useState<Tab>("swap");
  const [nonce, setNonce] = useState(0);
  const market = useAsync(() => loadDexMarket(client), [client, nonce]);
  const walletAccount = status?.exists ? account : null;

  return (
    <div className="finance">
      <header className="finance__header">
        <div>
          <h1 className="finance__title">Finance</h1>
          <p className="finance__muted">
            Swap and track tokens on the Boing DEX{networkInfo?.chain_name ? ` (${networkInfo.chain_name})` : ""}, signed
            with your Hub wallet.
          </p>
        </div>
        <button type="button" className="finance__btn" onClick={() => setNonce((n) => n + 1)} disabled={market.loading}>
          {market.loading ? "Loading…" : "Refresh"}
        </button>
      </header>

      <nav className="finance__tabs" role="tablist">
        {(["swap", "pools", "portfolio"] as Tab[]).map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            aria-selected={tab === t}
            className={`finance__tab ${tab === t ? "active" : ""}`}
            onClick={() => setTab(t)}
          >
            {t[0].toUpperCase() + t.slice(1)}
          </button>
        ))}
      </nav>

      <div className="finance__panel">
        {market.error && !market.data ? (
          <div className="finance__error">
            {market.error}{" "}
            <button type="button" className="finance__btn" onClick={market.reload}>
              Retry
            </button>
          </div>
        ) : !market.data ? (
          <p className="finance__muted">Loading pools…</p>
        ) : tab === "swap" ? (
          <SwapPanel
            market={market.data}
            account={walletAccount}
            unlocked={Boolean(status?.unlocked)}
            onOpenWallet={onOpenWallet}
            onOpenInObserver={onOpenInObserver}
            onSwapped={() => setNonce((n) => n + 1)}
          />
        ) : tab === "pools" ? (
          <PoolsPanel
            market={market.data}
            account={walletAccount}
            unlocked={Boolean(status?.unlocked)}
            onOpenWallet={onOpenWallet}
            onOpenInObserver={onOpenInObserver}
            onChanged={() => setNonce((n) => n + 1)}
          />
        ) : (
          <PortfolioPanel market={market.data} account={walletAccount} refreshNonce={nonce} />
        )}
      </div>
    </div>
  );
}
