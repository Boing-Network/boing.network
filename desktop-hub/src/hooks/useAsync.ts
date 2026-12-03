import { useCallback, useEffect, useRef, useState } from "react";
import { explainBoingRpcError } from "@boing-network/boing-sdk";

export type AsyncState<T> = {
  data: T | undefined;
  error: string | null;
  loading: boolean;
  reload: () => void;
};

/**
 * Run `load` on mount and whenever `deps` change; ignore results from superseded runs.
 * Errors are turned into user-facing text with the SDK's RPC error explainer.
 */
export function useAsync<T>(load: () => Promise<T>, deps: readonly unknown[]): AsyncState<T> {
  const [data, setData] = useState<T | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [nonce, setNonce] = useState(0);
  const runRef = useRef(0);

  useEffect(() => {
    const run = ++runRef.current;
    setLoading(true);
    setError(null);
    load()
      .then((v) => {
        if (run === runRef.current) setData(v);
      })
      .catch((e: unknown) => {
        if (run === runRef.current) setError(explainBoingRpcError(e));
      })
      .finally(() => {
        if (run === runRef.current) setLoading(false);
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce]);

  const reload = useCallback(() => setNonce((n) => n + 1), []);
  return { data, error, loading, reload };
}
