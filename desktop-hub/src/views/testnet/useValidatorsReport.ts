import { useCallback, useEffect, useState } from "react";
import { explainBoingRpcError, getBoingValidators, type BoingValidatorsReport } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";

/** `boing_getValidators` from the chain RPC, with a manual reload. */
export function useValidatorsReport(): {
  report: BoingValidatorsReport | null;
  error: string | null;
  reload: () => void;
  reloadKey: number;
} {
  const { client } = useChain();
  const [report, setReport] = useState<BoingValidatorsReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const reload = useCallback(() => setReloadKey((k) => k + 1), []);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    getBoingValidators(client)
      .then((r) => !cancelled && setReport(r))
      .catch((e: unknown) => !cancelled && setError(explainBoingRpcError(e)));
    return () => {
      cancelled = true;
    };
  }, [client, reloadKey]);

  return { report, error, reload, reloadKey };
}
