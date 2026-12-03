import { useEffect, useState } from "react";
import { getBoingPoolLpBalance } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { formatTokenAmount, tokenBalance, type DexMarket } from "../../lib/dex";
import type { WalletAccount } from "../../lib/wallet";

type Row = { key: string; label: string; detail: string; amount: string };

export function PortfolioPanel({
  market,
  account,
  refreshNonce,
}: {
  market: DexMarket;
  account: WalletAccount | null;
  refreshNonce: number;
}): React.ReactElement {
  const { client } = useChain();
  const [rows, setRows] = useState<Row[] | null>(null);

  useEffect(() => {
    if (!account) return;
    let cancelled = false;
    const byId = new Map(market.tokens.map((t) => [t.id, t]));
    void (async () => {
      const tokenRows = await Promise.all(
        market.tokens.map(async (t): Promise<Row | null> => {
          const bal = await tokenBalance(client, t, account.address).catch(() => null);
          if (bal == null || (bal === 0n && !t.native)) return null;
          return { key: t.id, label: t.symbol, detail: t.name, amount: formatTokenAmount(bal, t.decimals) };
        }),
      );
      const lpRows = await Promise.all(
        market.pools.map(async (p): Promise<Row | null> => {
          const bal = await getBoingPoolLpBalance(client, p.poolHex, account.address).catch(() => null);
          if (bal == null || bal === 0n) return null;
          const a = byId.get(p.tokenAHex.toLowerCase())?.symbol ?? "?";
          const b = byId.get(p.tokenBHex.toLowerCase())?.symbol ?? "?";
          return { key: p.poolHex, label: `${a} / ${b} LP`, detail: "Liquidity position", amount: formatTokenAmount(bal, 0) };
        }),
      );
      if (!cancelled) setRows([...tokenRows, ...lpRows].filter((r): r is Row => r != null));
    })();
    return () => {
      cancelled = true;
    };
  }, [client, market, account, refreshNonce]);

  if (!account) return <p className="finance__muted">Set up a wallet to see your holdings.</p>;
  if (rows == null) return <p className="finance__muted">Loading balances…</p>;
  if (rows.length === 0) return <p className="finance__muted">No tokens or liquidity positions yet.</p>;

  return (
    <table className="finance__table">
      <thead>
        <tr>
          <th>Asset</th>
          <th className="finance__num">Amount</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.key}>
            <td>
              <strong>{r.label}</strong>
              <div className="finance__muted finance__small">{r.detail}</div>
            </td>
            <td className="finance__num">{r.amount}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
