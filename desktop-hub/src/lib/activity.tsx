import { createContext, useContext, useEffect, useState, type ReactNode } from "react";

/**
 * Whether the enclosing app screen is the one on screen. Built-in apps stay mounted when the user
 * switches away (so their state survives), so polling must check this to stop while hidden.
 */
const ViewActiveContext = createContext(true);

export function ViewActive({ active, children }: { active: boolean; children: ReactNode }): React.ReactElement {
  return <ViewActiveContext.Provider value={active}>{children}</ViewActiveContext.Provider>;
}

/** True while the Hub window is visible (not minimized or hidden to the tray). */
export function useDocumentVisible(): boolean {
  const [visible, setVisible] = useState(() => typeof document === "undefined" || document.visibilityState !== "hidden");
  useEffect(() => {
    const onChange = () => setVisible(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", onChange);
    return () => document.removeEventListener("visibilitychange", onChange);
  }, []);
  return visible;
}

/** True while this screen is shown and the window is visible: the only time it should poll the RPC. */
export function useIsActive(): boolean {
  const viewActive = useContext(ViewActiveContext);
  const visible = useDocumentVisible();
  return viewActive && visible;
}

/**
 * Run `fn` now and every `ms` while `enabled`; stop when disabled, and run again right away when
 * re-enabled. `fn` should be stable (useCallback) or the timer restarts on every render.
 */
export function usePolling(fn: () => void, ms: number, enabled: boolean): void {
  useEffect(() => {
    if (!enabled) return;
    fn();
    const timer = setInterval(fn, ms);
    return () => clearInterval(timer);
  }, [fn, ms, enabled]);
}
