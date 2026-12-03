import { useWallet } from "../../lib/walletContext";
import type { ObserverRoute } from "../observer/ObserverView";
import { WalletSetup } from "./WalletSetup";
import { WalletUnlock } from "./WalletUnlock";
import { WalletDashboard } from "./WalletDashboard";
import "./wallet.css";

type Props = {
  /** Show a transaction or account in the built-in Observer. */
  onOpenInObserver: (route: ObserverRoute) => void;
};

export function WalletView({ onOpenInObserver }: Props): React.ReactElement {
  const { available, status, error, setStatus, refresh, lock } = useWallet();

  if (!available) {
    return (
      <div className="wallet wallet--center">
        <div className="wallet__card">
          <h1 className="wallet__title">Wallet</h1>
          <p className="wallet__muted">
            The wallet keeps keys in the system keychain, so it only runs in the desktop app.
          </p>
        </div>
      </div>
    );
  }

  if (status == null) {
    return (
      <div className="wallet wallet--center">
        {error ? (
          <div className="wallet__card">
            <p className="wallet__error">{error}</p>
            <button type="button" className="wallet__btn" onClick={() => void refresh()}>
              Try again
            </button>
          </div>
        ) : (
          <p className="wallet__muted">Opening wallet…</p>
        )}
      </div>
    );
  }

  if (!status.exists) return <WalletSetup onDone={setStatus} />;
  if (!status.unlocked) return <WalletUnlock onUnlocked={setStatus} onForgotten={() => void refresh()} />;
  return (
    <WalletDashboard
      status={status}
      onStatus={setStatus}
      onLock={() => void lock()}
      onRemoved={() => void refresh()}
      onOpenInObserver={onOpenInObserver}
    />
  );
}
