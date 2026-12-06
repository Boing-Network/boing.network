import { useCallback, useEffect, useState } from "react";
import { useChain } from "../../lib/chain";
import { getPortalAccount, portalErrorText, type PortalAccount } from "../../lib/portal";
import { useWallet } from "../../lib/walletContext";
import type { ObserverRoute } from "../observer/ObserverView";
import { OverviewPanel } from "./OverviewPanel";
import { FaucetPanel } from "./FaucetPanel";
import { ProfilePanel } from "./ProfilePanel";
import { QuestsPanel, type HubTarget } from "./QuestsPanel";
import { PassportPanel } from "./PassportPanel";
import { ValidatorsPanel } from "./ValidatorsPanel";
import { DevelopersPanel } from "./DevelopersPanel";
import { getPassportProfile, getPassportRules, type PassportProfile, type PassportRules } from "../../lib/passport";
import type { HubView } from "../../config";
import "./testnet.css";

export type TestnetTab = "overview" | "faucet" | "quests" | "passport" | "validators" | "developers" | "profile";

const TABS: { id: TestnetTab; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "faucet", label: "Faucet" },
  { id: "quests", label: "Quests" },
  { id: "passport", label: "Passport" },
  { id: "validators", label: "Validators" },
  { id: "developers", label: "Developers" },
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
  requestedTab,
  onOpenWallet,
  onOpenInObserver,
  onNavigate,
}: {
  /** Switch to this tab when it changes (from another app's link). */
  requestedTab?: { tab: TestnetTab; n: number } | null;
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
  onNavigate: (view: HubView) => void;
}): React.ReactElement {
  const { networkInfo } = useChain();
  const { status, account } = useWallet();
  const [tab, setTab] = useState<TestnetTab>(requestedTab?.tab ?? "overview");
  useEffect(() => {
    if (requestedTab) setTab(requestedTab.tab);
  }, [requestedTab]);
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

  const [rules, setRules] = useState<PassportRules | null>(null);
  useEffect(() => {
    getPassportRules()
      .then(setRules)
      .catch(() => setRules(null));
  }, []);

  const [passport, setPassport] = useState<{ address: string | null; profile: PassportProfile | null }>({ address: null, profile: null });
  const [passportError, setPassportError] = useState<string | null>(null);
  useEffect(() => {
    if (!address) return;
    let cancelled = false;
    setPassportError(null);
    getPassportProfile(address)
      .then((p) => !cancelled && setPassport({ address, profile: p }))
      .catch((e: unknown) => !cancelled && setPassportError(portalErrorText(e)));
    return () => {
      cancelled = true;
    };
  }, [address, reloadKey]);
  const passportProfile = passport.address === address ? passport.profile : null;

  const hubTarget = (questId: string): HubTarget | null => {
    switch (questId) {
      case "faucet":
        return { label: "Open the faucet", go: () => setTab("faucet") };
      case "first_tx":
      case "express_wallet":
        return { label: "Open Wallet", go: onOpenWallet };
      case "finance_swap":
        return { label: "Open Finance", go: () => onNavigate("finance") };
      case "observer_lookup":
        return { label: "Open Observer", go: () => onNavigate("observer") };
      case "validator_connect":
      case "validator_joined":
      case "validator_steady":
      case "validator_veteran":
        return { label: "Open Validator", go: () => onNavigate("validator") };
      default:
        return null;
    }
  };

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
          <OverviewPanel
            account={walletAccount}
            portal={portalState}
            passport={passportProfile}
            onTab={setTab}
            onOpenWallet={onOpenWallet}
          />
        )}
        {tab === "quests" && (
          <QuestsPanel
            rules={rules}
            profile={passportProfile}
            account={walletAccount}
            unlocked={Boolean(status?.unlocked)}
            portal={portalState}
            hubTarget={hubTarget}
            onTab={setTab}
            onOpenWallet={onOpenWallet}
            onSubmitted={reload}
          />
        )}
        {tab === "passport" && (
          <PassportPanel rules={rules} profile={passportProfile} profileError={passportError} account={walletAccount} />
        )}
        {tab === "faucet" && <FaucetPanel account={walletAccount} onOpenWallet={onOpenWallet} onOpenInObserver={onOpenInObserver} />}
        {tab === "validators" && (
          <ValidatorsPanel account={walletAccount} onOpenValidatorApp={() => onNavigate("validator")} />
        )}
        {tab === "developers" && (
          <DevelopersPanel
            account={walletAccount}
            unlocked={Boolean(status?.unlocked)}
            portal={portalState}
            onOpenWallet={onOpenWallet}
            onOpenProfile={() => setTab("profile")}
            onOpenFaucet={() => setTab("faucet")}
            onOpenInObserver={onOpenInObserver}
          />
        )}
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
