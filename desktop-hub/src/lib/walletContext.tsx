import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { isTauri } from "./tauri";
import { walletApi, walletErrorText, type WalletAccount, type WalletStatus } from "./wallet";

/** Lock after this long without any interaction in the Hub (Rust also locks after 15 min unused). */
const UI_IDLE_LOCK_MS = 10 * 60 * 1000;
const LS_SELECTED = "boing-hub-wallet-account";

export type WalletContextValue = {
  /** False outside the desktop app (no keychain). */
  available: boolean;
  status: WalletStatus | null;
  error: string | null;
  /** The selected account (first account if the stored choice is gone). */
  account: WalletAccount | null;
  selectAccount: (index: number) => void;
  setStatus: (s: WalletStatus) => void;
  refresh: () => Promise<void>;
  lock: () => Promise<void>;
};

const WalletContext = createContext<WalletContextValue | null>(null);

/** Shared Hub wallet state, so Wallet and Finance agree on the lock state and the selected account. */
export function WalletProvider({ children }: { children: ReactNode }): React.ReactElement {
  const available = isTauri();
  const [status, setStatus] = useState<WalletStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<number>(() => {
    try {
      return Number(localStorage.getItem(LS_SELECTED) ?? 0) || 0;
    } catch {
      return 0;
    }
  });
  const lastActivity = useRef(Date.now());

  const refresh = useCallback(async () => {
    if (!available) return;
    try {
      setStatus(await walletApi.status());
      setError(null);
    } catch (e) {
      setError(walletErrorText(e));
    }
  }, [available]);

  useEffect(() => {
    if (!available) return;
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [available, refresh]);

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

  const selectAccount = useCallback((index: number) => {
    setSelected(index);
    try {
      localStorage.setItem(LS_SELECTED, String(index));
    } catch {
      /* ignore */
    }
  }, []);

  const account = status?.accounts.find((a) => a.index === selected) ?? status?.accounts[0] ?? null;

  const value = useMemo(
    () => ({ available, status, error, account, selectAccount, setStatus, refresh, lock }),
    [available, status, error, account, selectAccount, refresh, lock],
  );
  return <WalletContext.Provider value={value}>{children}</WalletContext.Provider>;
}

export function useWallet(): WalletContextValue {
  const ctx = useContext(WalletContext);
  if (ctx == null) throw new Error("useWallet must be used within WalletProvider");
  return ctx;
}
