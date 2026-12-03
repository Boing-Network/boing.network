import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./tauri";
import { CHAIN_RPC_URL } from "../config";

/** RPC for Operator tools and diagnostics until the user picks another (public testnet by default). */
export const DEFAULT_OPERATOR_RPC_URL = CHAIN_RPC_URL;

/**
 * A browser "Failed to fetch" means the request never reached a node (nothing listening, wrong
 * URL, offline). Say that, with the URL, instead of the bare fetch error.
 */
export function unreachableRpcHint(e: unknown, url: string): string | null {
  const msg = e instanceof Error ? e.message : String(e);
  if (!/failed to fetch|networkerror|load failed|network request failed/i.test(msg)) return null;
  const local = /^https?:\/\/(localhost|127\.0\.0\.1)/i.test(url.trim());
  return local
    ? `Couldn't reach ${url}. No node seems to be running there. Start your local node, or switch to the public testnet RPC (${DEFAULT_OPERATOR_RPC_URL}).`
    : `Couldn't reach ${url}. Check the address and your connection, or switch to the public testnet RPC (${DEFAULT_OPERATOR_RPC_URL}).`;
}

/** Shared with QA operator view and Settings → RPC diagnostics. */
export const HUB_LS_RPC_URL = "boing-hub-qa-rpc-url";
/** Legacy plaintext key — cleared after migration to OS keychain (item 61). */
export const HUB_LS_OPERATOR_TOKEN = "boing-hub-qa-operator-token";

function loadStored(key: string, fallback: string): string {
  try {
    const v = localStorage.getItem(key);
    return v != null && v !== "" ? v : fallback;
  } catch {
    return fallback;
  }
}

async function loadOperatorToken(): Promise<string> {
  if (isTauri()) {
    try {
      const fromKeychain = await invoke<string>("get_operator_token");
      if (fromKeychain) return fromKeychain;
    } catch {
      /* fall through to migrate legacy localStorage */
    }
  }
  const legacy = loadStored(HUB_LS_OPERATOR_TOKEN, "");
  if (legacy && isTauri()) {
    try {
      await invoke("set_operator_token", { token: legacy });
      try {
        localStorage.removeItem(HUB_LS_OPERATOR_TOKEN);
      } catch {
        /* ignore */
      }
    } catch {
      /* keep legacy in memory for this session if keychain write fails */
    }
  }
  return legacy;
}

async function persistOperatorToken(value: string): Promise<void> {
  if (isTauri()) {
    await invoke("set_operator_token", { token: value });
    try {
      localStorage.removeItem(HUB_LS_OPERATOR_TOKEN);
    } catch {
      /* ignore */
    }
    return;
  }
  // Browser / vite preview: sessionStorage only (never durable plaintext on disk via localStorage).
  try {
    if (value) sessionStorage.setItem(HUB_LS_OPERATOR_TOKEN, value);
    else sessionStorage.removeItem(HUB_LS_OPERATOR_TOKEN);
    localStorage.removeItem(HUB_LS_OPERATOR_TOKEN);
  } catch {
    /* ignore */
  }
}

export type HubRpcConfig = {
  rpcUrl: string;
  setRpcUrl: (value: string) => void;
  operatorToken: string;
  setOperatorToken: (value: string) => void;
  operatorTokenReady: boolean;
};

const HubRpcConfigContext = createContext<HubRpcConfig | null>(null);

export function HubRpcConfigProvider({ children }: { children: ReactNode }): React.ReactElement {
  const [rpcUrl, setRpcUrlState] = useState(() => loadStored(HUB_LS_RPC_URL, DEFAULT_OPERATOR_RPC_URL));
  const [operatorToken, setOperatorTokenState] = useState("");
  const [operatorTokenReady, setOperatorTokenReady] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const token = await loadOperatorToken();
      if (!cancelled) {
        setOperatorTokenState(token);
        setOperatorTokenReady(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const setRpcUrl = useCallback((value: string) => {
    setRpcUrlState(value);
    try {
      localStorage.setItem(HUB_LS_RPC_URL, value.trim());
    } catch {
      /* ignore */
    }
  }, []);

  // Debounced: the token field calls this on every keystroke, and each persist is an
  // OS keychain write (and a prompt on some Linux keyrings).
  const pendingTokenRef = useRef<string | null>(null);
  const persistTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const flushOperatorToken = useCallback(() => {
    if (persistTimerRef.current != null) {
      clearTimeout(persistTimerRef.current);
      persistTimerRef.current = null;
    }
    const pending = pendingTokenRef.current;
    if (pending == null) return;
    pendingTokenRef.current = null;
    void persistOperatorToken(pending).catch(() => {
      /* ignore persistence errors; in-memory value still used */
    });
  }, []);

  useEffect(() => flushOperatorToken, [flushOperatorToken]);

  const setOperatorToken = useCallback(
    (value: string) => {
      setOperatorTokenState(value);
      pendingTokenRef.current = value;
      if (persistTimerRef.current != null) clearTimeout(persistTimerRef.current);
      persistTimerRef.current = setTimeout(flushOperatorToken, 800);
    },
    [flushOperatorToken],
  );

  const value = useMemo(
    () => ({ rpcUrl, setRpcUrl, operatorToken, setOperatorToken, operatorTokenReady }),
    [rpcUrl, setRpcUrl, operatorToken, setOperatorToken, operatorTokenReady],
  );

  return <HubRpcConfigContext.Provider value={value}>{children}</HubRpcConfigContext.Provider>;
}

export function useHubRpcConfig(): HubRpcConfig {
  const ctx = useContext(HubRpcConfigContext);
  if (ctx == null) {
    throw new Error("useHubRpcConfig must be used within HubRpcConfigProvider");
  }
  return ctx;
}
