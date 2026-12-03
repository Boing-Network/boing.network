import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "../../lib/tauri";
import { walletApi, walletErrorText, type WalletStatus } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";
import { WalletSetup } from "./WalletSetup";
import { WalletUnlock } from "./WalletUnlock";
import { WalletDashboard } from "./WalletDashboard";
import "./wallet.css";

/** Lock after this long without any interaction in the Hub (Rust also locks after 15 min unused). */
const UI_IDLE_LOCK_MS = 10 * 60 * 1000;

type Props = {
  /** Show a transaction or account in the built-in Observer. */
  onOpenInObserver: (route: ObserverRoute) => void;
};

export function WalletView({ onOpenInObserver }: Props): React.ReactElement {
  const [status, setStatus] = useState<WalletStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const lastActivity = useRef(Date.now());

  const refresh = useCallback(async () => {
    try {
      setStatus(await walletApi.status());
      setError(null);
    } catch (e) {
      setError(walletErrorText(e));
    }
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  const lock = useCallback(async () => {
    await walletApi.lock().catch(() => {});
    await refresh();
  }, [refresh]);

  // Idle auto-lock: any key or pointer activity in the Hub counts.
  useEffect(() => {
    if (!status?.unlocked) return;
    const bump = () => {
      lastActivity.current = Date.now();
    };
    bump();
    window.addEventListener("pointerdown", bump);
    window.addEventListener("keydown", bump);
    const timer = setInterval(() => {
      if (Date.now() - lastActivity.current > UI_IDLE_LOCK_MS) void lock();
    }, 30_000);
    return () => {
      window.removeEventListener("pointerdown", bump);
      window.removeEventListener("keydown", bump);
      clearInterval(timer);
    };
  }, [status?.unlocked, lock]);

  if (!isTauri()) {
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
