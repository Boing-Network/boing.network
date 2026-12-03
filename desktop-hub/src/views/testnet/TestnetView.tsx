import { useCallback, useEffect, useState } from "react";
import { useChain } from "../../lib/chain";
import { getPortalAccount, portalErrorText, type PortalAccount } from "../../lib/portal";
import { useWallet } from "../../lib/walletContext";
import type { ObserverRoute } from "../observer/ObserverView";
import { OverviewPanel } from "./OverviewPanel";
import { FaucetPanel } from "./FaucetPanel";
import { ProfilePanel } from "./ProfilePanel";
import "./testnet.css";

export type TestnetTab = "overview" | "faucet" | "profile";

const TABS: { id: TestnetTab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "faucet", label: "Faucet" },
  { id: "profile", label: "Profile" },
];

/** Portal registration of the selected wallet account, shared by every tab. */
export type PortalState = {
  account: PortalAccount | null;
  loading: boolean;
  error: string | null;
  reload: () => void;
};

export function TestnetView({
  onOpenWallet,
  onOpenInObserver,
}: {
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { networkInfo } = useChain();
  const { status, account } = useWallet();
  const [tab, setTab] = useState<TestnetTab>("overview");
  const walletAccount = status?.exists ? account : null;
  const address = walletAccount?.address ?? null;

  const [portal, setPortal] = useState<{ address: string | null; account: PortalAccount | null }>({ address: null, account: null });
  const [portalLoading, setPortalLoading] = useState(false);
  const [portalError, setPortalError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const reload = useCallback(() => setReloadKey((k) => k + 1), []);

  useEffect(() => {
    if (!address) return;
    let cancelled = false;
    setPortalLoading(true);
    setPortalError(null);
    getPortalAccount(address)
      .then((a) => !cancelled && setPortal({ address, account: a }))
      .catch((e: unknown) => !cancelled && setPortalError(portalErrorText(e)))
      .finally(() => !cancelled && setPortalLoading(false));
    return () => {
      cancelled = true;
    };
  }, [address, reloadKey]);

  const portalState: PortalState = {
    account: portal.address === address ? portal.account : null,
    loading: portalLoading,
    error: portalError,
    reload,
  };

  return (
    <div className="tn">
      <header className="tn__header">
        <div>
          <h1 className="tn__title">Testnet</h1>
          <p className="tn__muted">
            Join {networkInfo?.chain_name ?? "the Boing testnet"} as a community member, validator or developer, using
            your Hub wallet.
          </p>
        </div>
      </header>

      <nav className="tn__tabs" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            className={`tn__tab ${tab === t.id ? "active" : ""}`}
            onClick={() => setTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </nav>

      <div className="tn__panel">
        {tab === "overview" && (
          <OverviewPanel account={walletAccount} portal={portalState} onTab={setTab} onOpenWallet={onOpenWallet} />
        )}
        {tab === "faucet" && <FaucetPanel account={walletAccount} onOpenWallet={onOpenWallet} onOpenInObserver={onOpenInObserver} />}
        {tab === "profile" && (
          <ProfilePanel
            account={walletAccount}
            unlocked={Boolean(status?.unlocked)}
            portal={portalState}
            onOpenWallet={onOpenWallet}
          />
        )}
      </div>
    </div>
  );
}
