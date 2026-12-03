import { useEffect, useState } from "react";
import { getBoingPoolLpBalance } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { formatTokenAmount, isNativePool, type DexMarket } from "../../lib/dex";
import { shortHex } from "../../lib/format";
import type { WalletAccount } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";

export function PoolsPanel({
  market,
  account,
  onOpenInObserver,
}: {
  market: DexMarket;
  account: WalletAccount | null;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client } = useChain();
  const [lp, setLp] = useState<Record<string, bigint>>({});
  const byId = new Map(market.tokens.map((t) => [t.id, t]));

  useEffect(() => {
    if (!account) return;
    let cancelled = false;
    void Promise.all(
      market.pools.map(async (p) => [p.poolHex, await getBoingPoolLpBalance(client, p.poolHex, account.address).catch(() => null)] as const),
    ).then((rows) => {
      if (cancelled) return;
      const next: Record<string, bigint> = {};
      for (const [id, v] of rows) if (v != null && v > 0n) next[id] = v;
      setLp(next);
    });
    return () => {
      cancelled = true;
    };
  }, [client, market.pools, account]);

  if (market.pools.length === 0) return <p className="finance__muted">No pools found on this network yet.</p>;

  return (
    <table className="finance__table">
      <thead>
        <tr>
          <th>Pair</th>
          <th className="finance__num">Reserves</th>
          <th className="finance__num">Fee</th>
          {account && <th className="finance__num">Your LP</th>}
          <th>Pool</th>
        </tr>
      </thead>
      <tbody>
        {market.pools.map((p) => {
          const a = byId.get(p.tokenAHex.toLowerCase());
          const b = byId.get(p.tokenBHex.toLowerCase());
          return (
            <tr key={p.poolHex}>
              <td>
                <strong>
                  {a?.symbol ?? "?"} / {b?.symbol ?? "?"}
                </strong>
                {isNativePool(p) && <div className="finance__muted finance__small">Native BOING pool</div>}
              </td>
              <td className="finance__num">
                {formatTokenAmount(p.reserveA, a?.decimals ?? 0, 2)} {a?.symbol}
                <div>
                  {formatTokenAmount(p.reserveB, b?.decimals ?? 0, 2)} {b?.symbol}
                </div>
              </td>
              <td className="finance__num">{p.feeBps != null ? `${(p.feeBps / 100).toFixed(2)}%` : "—"}</td>
              {account && <td className="finance__num">{lp[p.poolHex] != null ? formatTokenAmount(lp[p.poolHex], 0) : "—"}</td>}
              <td>
                <button
                  type="button"
                  className="finance__link finance__mono"
                  onClick={() => onOpenInObserver({ kind: "account", address: p.poolHex })}
                >
                  {shortHex(p.poolHex)}
                </button>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
