import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { BoingClient, type NetworkInfo } from "@boing-network/boing-sdk";
import { CHAIN_RPC_URL } from "../config";
import { useDocumentVisible } from "./activity";

/**
 * Public chain access for the built-in apps (Observer, Wallet, Finance).
 *
 * Separate from the operator RPC in `hubRpcConfig` (which defaults to a local node and may carry
 * an operator token): these screens always read the public network.
 */
export type ChainContextValue = {
  client: BoingClient;
  rpcUrl: string;
  /** `boing_getNetworkInfo`, refreshed every 30 s; null until the first answer. */
  networkInfo: NetworkInfo | null;
  networkError: string | null;
};

const ChainContext = createContext<ChainContextValue | null>(null);

const NETWORK_INFO_POLL_MS = 30_000;

export function ChainProvider({ children }: { children: ReactNode }): React.ReactElement {
  const client = useMemo(() => new BoingClient({ baseUrl: CHAIN_RPC_URL }), []);
  const [networkInfo, setNetworkInfo] = useState<NetworkInfo | null>(null);
  const [networkError, setNetworkError] = useState<string | null>(null);
  // No polling while the window is minimized or hidden to the tray.
  const visible = useDocumentVisible();

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const info = await client.getNetworkInfo();
        if (cancelled) return;
        setNetworkInfo(info);
        setNetworkError(null);
      } catch (e) {
        if (!cancelled) setNetworkError(e instanceof Error ? e.message : String(e));
      }
    };
    if (!visible) return;
    void load();
    const timer = setInterval(() => void load(), NETWORK_INFO_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [client, visible]);

  const value = useMemo(
    () => ({ client, rpcUrl: CHAIN_RPC_URL, networkInfo, networkError }),
    [client, networkInfo, networkError],
  );
  return <ChainContext.Provider value={value}>{children}</ChainContext.Provider>;
}

export function useChain(): ChainContextValue {
  const ctx = useContext(ChainContext);
  if (ctx == null) throw new Error("useChain must be used within ChainProvider");
  return ctx;
}
