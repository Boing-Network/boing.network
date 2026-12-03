import { useEffect, useState } from "react";
import { explainBoingRpcError, getBoingPoolLpBalance, getBoingPoolState } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import {
  NATIVE_FEE_RESERVE,
  formatTokenAmount,
  isNativePool,
  parseTokenAmount,
  slippageToBps,
  toAmountInput,
  tokenBalance,
  type DexPool,
  type DexToken,
} from "../../lib/dex";
import {
  lpMinted,
  pairedAmount,
  planAddLiquidity,
  planRemoveLiquidity,
  removeAmounts,
  sharePercent,
  withSlippageFloor,
  type PoolSnapshot,
} from "../../lib/liquidity";
import { previewFirstStep, runSteps, type TxStep, type WalletAccount } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";

const SLIPPAGE_BPS = slippageToBps(0.5);
const REMOVE_PRESETS = [25, 50, 75, 100];

type Mode = "add" | "remove";
type Review = { steps: TxStep[]; fee: string | null };

function errorText(e: unknown): string {
  return typeof e === "string" ? e : explainBoingRpcError(e);
}

export function LiquidityPanel({
  pool,
  tokenA,
  tokenB,
  initialMode,
  account,
  unlocked,
  onOpenWallet,
  onOpenInObserver,
  onBack,
  onChanged,
}: {
  pool: DexPool;
  tokenA: DexToken;
  tokenB: DexToken;
  initialMode: Mode;
  account: WalletAccount | null;
  unlocked: boolean;
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
  onBack: () => void;
  onChanged: () => void;
}): React.ReactElement {
  const { client } = useChain();
  const [mode, setMode] = useState<Mode>(initialMode);
  const [snapshot, setSnapshot] = useState<PoolSnapshot | null>(null);
  const [lpBalance, setLpBalance] = useState<bigint | null>(null);
  const [balA, setBalA] = useState<bigint | null>(null);
  const [balB, setBalB] = useState<bigint | null>(null);
  const [textA, setTextA] = useState("");
  const [textB, setTextB] = useState("");
  const [pct, setPct] = useState(50);
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [doneId, setDoneId] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const state = await getBoingPoolState(client, pool.poolHex);
        if (cancelled) return;
        setSnapshot({ reserveA: state.reserveA, reserveB: state.reserveB, totalLp: state.totalLp });
        if (account) {
          const [lp, a, b] = await Promise.all([
            getBoingPoolLpBalance(client, pool.poolHex, account.address).catch(() => null),
            tokenBalance(client, tokenA, account.address).catch(() => null),
            tokenBalance(client, tokenB, account.address).catch(() => null),
          ]);
          if (cancelled) return;
          setLpBalance(lp);
          setBalA(a);
          setBalB(b);
        }
      } catch (e) {
        if (!cancelled) setError(errorText(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [client, pool.poolHex, account, tokenA, tokenB, reloadKey]);

  const empty = snapshot != null && (snapshot.reserveA === 0n || snapshot.reserveB === 0n);
  const amountA = parseTokenAmount(textA, tokenA.decimals);
  const amountB = parseTokenAmount(textB, tokenB.decimals);
  const minted = snapshot && amountA != null && amountB != null ? lpMinted(snapshot, amountA, amountB) : null;
  const burn =
    lpBalance != null && lpBalance > 0n ? (pct >= 100 ? lpBalance : (lpBalance * BigInt(Math.round(pct))) / 100n) : 0n;
  const out = snapshot ? removeAmounts(snapshot, burn) : { outA: 0n, outB: 0n };

  const reset = () => {
    setReview(null);
    setError(null);
  };

  const onAmount = (side: "a" | "b", text: string) => {
    reset();
    setDoneId(null);
    const [tIn, tOut, setIn, setOut] =
      side === "a" ? [tokenA, tokenB, setTextA, setTextB] : [tokenB, tokenA, setTextB, setTextA];
    setIn(text);
    if (!snapshot || empty) return;
    const n = parseTokenAmount(text, tIn.decimals);
    const other = n != null ? pairedAmount(snapshot, side, n) : null;
    setOut(other != null ? toAmountInput(other, tOut.decimals) : "");
  };

  const spendable = (t: DexToken, bal: bigint | null) =>
    bal == null ? null : t.native ? (bal > NATIVE_FEE_RESERVE ? bal - NATIVE_FEE_RESERVE : 0n) : bal;

  const onReview = async () => {
    if (!account || !snapshot) return;
    setBusy("Checking…");
    setError(null);
    setDoneId(null);
    try {
      const side = { poolHex: pool.poolHex, tokenAHex: pool.tokenAHex, tokenBHex: pool.tokenBHex };
      const steps =
        mode === "add"
          ? await planAddLiquidity(client, {
              ...side,
              senderHex: account.address,
              amountA: amountA!,
              amountB: amountB!,
              minLp: minted != null ? withSlippageFloor(minted, SLIPPAGE_BPS) : 1n,
              symbolA: tokenA.symbol,
              symbolB: tokenB.symbol,
            })
          : planRemoveLiquidity({
              ...side,
              senderHex: account.address,
              burn,
              minA: withSlippageFloor(out.outA, SLIPPAGE_BPS),
              minB: withSlippageFloor(out.outB, SLIPPAGE_BPS),
            });
      const fee = await previewFirstStep(client, account.address, steps);
      setReview({ steps, fee });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  const onConfirm = async () => {
    if (!account || !review) return;
    setError(null);
    try {
      const n = review.steps.length;
      const id = await runSteps(client, account, review.steps, (s, i) =>
        setBusy(n > 1 ? `${s.label} (${i + 1} of ${n})…` : `${s.label}…`),
      );
      setDoneId(id);
      setReview(null);
      setTextA("");
      setTextB("");
      setReloadKey((k) => k + 1);
      onChanged();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  let label = mode === "add" ? "Review deposit" : "Review withdrawal";
  let disabled = false;
  if (!account) label = "Set up a wallet first";
  else if (!unlocked) label = "Unlock your wallet first";
  else if (!snapshot) {
    label = "Loading pool…";
    disabled = true;
  } else if (mode === "add") {
    const sa = spendable(tokenA, balA);
    const sb = spendable(tokenB, balB);
    if (amountA == null || amountB == null) {
      label = "Enter both amounts";
      disabled = true;
    } else if (sa != null && amountA > sa) {
      label = `Not enough ${tokenA.symbol}`;
      disabled = true;
    } else if (sb != null && amountB > sb) {
      label = `Not enough ${tokenB.symbol}`;
      disabled = true;
    } else if (minted === 0n) {
      label = "Amount too small";
      disabled = true;
    }
  } else if (burn <= 0n) {
    label = "No liquidity to withdraw";
    disabled = true;
  }

  const native = isNativePool(pool);
  const myShare = snapshot && lpBalance != null ? sharePercent(lpBalance, snapshot.totalLp) : null;

  return (
    <div className="finance__liquidity">
      <div className="finance__liquidity-head">
        <button type="button" className="finance__link" onClick={onBack}>
          ← All pools
        </button>
        <h3 className="finance__h3">
          {tokenA.symbol} / {tokenB.symbol}
        </h3>
        <button
          type="button"
          className="finance__link finance__mono finance__small"
          onClick={() => onOpenInObserver({ kind: "account", address: pool.poolHex })}
        >
          View pool
        </button>
      </div>

      <dl className="finance__details">
        <dt>Reserves</dt>
        <dd>
          {snapshot
            ? `${formatTokenAmount(snapshot.reserveA, tokenA.decimals, 4)} ${tokenA.symbol} + ${formatTokenAmount(snapshot.reserveB, tokenB.decimals, 4)} ${tokenB.symbol}`
            : "…"}
        </dd>
        {account && (
          <>
            <dt>Your position</dt>
            <dd>
              {lpBalance != null && lpBalance > 0n && snapshot
                ? `${formatTokenAmount(removeAmounts(snapshot, lpBalance).outA, tokenA.decimals, 4)} ${tokenA.symbol} + ${formatTokenAmount(removeAmounts(snapshot, lpBalance).outB, tokenB.decimals, 4)} ${tokenB.symbol}${myShare ? ` (${myShare} of the pool)` : ""}`
                : "None yet"}
            </dd>
          </>
        )}
      </dl>

      <nav className="finance__tabs finance__tabs--small" role="tablist">
        {(["add", "remove"] as Mode[]).map((m) => (
          <button
            key={m}
            type="button"
            role="tab"
            aria-selected={mode === m}
            className={`finance__tab ${mode === m ? "active" : ""}`}
            onClick={() => {
              setMode(m);
              reset();
              setDoneId(null);
            }}
          >
            {m === "add" ? "Add liquidity" : "Remove liquidity"}
          </button>
        ))}
      </nav>

      {doneId && (
        <div className="finance__success" role="status">
          {mode === "add" ? "Liquidity added." : "Liquidity withdrawn."}{" "}
          <button type="button" className="finance__link" onClick={() => onOpenInObserver({ kind: "tx", id: doneId })}>
            View transaction
          </button>
        </div>
      )}

      {mode === "add" ? (
        <>
          {[
            { side: "a" as const, token: tokenA, text: textA, bal: balA },
            { side: "b" as const, token: tokenB, text: textB, bal: balB },
          ].map(({ side, token, text, bal }) => (
            <div className="finance__token-row" key={side}>
              <div className="finance__token-row-head">
                <span>{token.symbol}</span>
                {bal != null && (
                  <span>
                    Balance: {formatTokenAmount(bal, token.decimals)}
                    <button
                      type="button"
                      className="finance__link finance__max"
                      onClick={() => onAmount(side, toAmountInput(spendable(token, bal) ?? 0n, token.decimals))}
                    >
                      Max
                    </button>
                  </span>
                )}
              </div>
              <div className="finance__token-row-body">
                <input
                  className="finance__amount"
                  value={text}
                  onChange={(e) => onAmount(side, e.target.value)}
                  placeholder="0"
                  inputMode="decimal"
                  aria-label={`${token.symbol} amount`}
                />
                <span className="finance__token-label">{token.symbol}</span>
              </div>
            </div>
          ))}
          <p className="finance__muted finance__small">
            {empty
              ? "This pool is empty: your deposit sets its starting price."
              : "The other amount fills in at the pool's current ratio. You can withdraw any time."}
            {native && " BOING is wrapped automatically."}
          </p>
          {minted != null && minted > 0n && snapshot && (
            <dl className="finance__details">
              <dt>LP tokens received</dt>
              <dd>about {formatTokenAmount(minted, 0)}</dd>
              <dt>Your share after</dt>
              <dd>{sharePercent((lpBalance ?? 0n) + minted, snapshot.totalLp + minted) ?? "—"}</dd>
            </dl>
          )}
        </>
      ) : (
        <>
          <div className="finance__remove">
            <div className="finance__remove-pct">{pct}%</div>
            <input
              type="range"
              min={1}
              max={100}
              value={pct}
              onChange={(e) => {
                setPct(Number(e.target.value));
                reset();
              }}
              aria-label="Share of your liquidity to withdraw"
            />
            <div className="finance__slippage">
              {REMOVE_PRESETS.map((p) => (
                <button
                  key={p}
                  type="button"
                  className={`finance__chip ${pct === p ? "active" : ""}`}
                  onClick={() => {
                    setPct(p);
                    reset();
                  }}
                >
                  {p === 100 ? "Max" : `${p}%`}
                </button>
              ))}
            </div>
          </div>
          <dl className="finance__details">
            <dt>You receive</dt>
            <dd>
              {formatTokenAmount(out.outA, tokenA.decimals)} {tokenA.symbol} + {formatTokenAmount(out.outB, tokenB.decimals)}{" "}
              {tokenB.symbol}
            </dd>
            <dt>LP tokens burned</dt>
            <dd>{formatTokenAmount(burn, 0)}</dd>
          </dl>
          {native && <p className="finance__muted finance__small">The BOING side arrives as plain BOING.</p>}
        </>
      )}

      {review && (
        <div className="finance__review">
          <h3 className="finance__h3">{mode === "add" ? "Confirm deposit" : "Confirm withdrawal"}</h3>
          <p className="finance__muted">
            {review.steps.length > 1
              ? `This takes ${review.steps.length} transactions: ${review.steps.map((s) => s.label).join(", then ")}. Approvals cover exactly these amounts.`
              : `One transaction: ${review.steps[0].label}.`}
            {review.fee && ` ${review.steps.length > 1 ? "First network fee" : "Network fee"}: ${review.fee}.`} Minimums
            allow 0.5% slippage.
          </p>
        </div>
      )}

      {error && <p className="finance__error">{error}</p>}

      <div className="finance__actions">
        {review && (
          <button type="button" className="finance__btn" disabled={busy != null} onClick={reset}>
            Edit
          </button>
        )}
        <button
          type="button"
          className="finance__btn finance__btn--primary finance__btn--wide"
          disabled={busy != null || disabled}
          onClick={() => {
            if (!account || !unlocked) onOpenWallet();
            else if (review) void onConfirm();
            else void onReview();
          }}
        >
          {busy ?? (review ? "Sign and submit" : label)}
        </button>
      </div>
    </div>
  );
}
