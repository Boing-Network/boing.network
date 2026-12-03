import { useEffect, useMemo, useState } from "react";
import {
  explainBoingRpcError,
  formatNativeAmount,
  getBoingPoolState,
  planBoingNativeSwap,
  quoteBoingCustodySwap,
  type TransactionInput,
} from "@boing-network/boing-sdk";
import { CUSTODY_ROUTER_HEX, WBOING_HEX } from "../../config";
import { useChain } from "../../lib/chain";
import {
  NATIVE_FEE_RESERVE,
  formatRate,
  formatTokenAmount,
  isNativePool,
  parseTokenAmount,
  pickBestPool,
  slippageToBps,
  toAmountInput,
  tokenBalance,
  type DexMarket,
  type DexToken,
} from "../../lib/dex";
import { shortHex } from "../../lib/format";
import { prepareBuiltTransaction, signAndSubmit, waitForInclusion, type WalletAccount } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";

const SLIPPAGE_OPTIONS = [0.1, 0.5, 1];

/** One signed step of a swap (approve, then swap; or a single wrap+swap batch). */
type Step = { label: string; tx: TransactionInput };

type Review = {
  steps: Step[];
  /** Fee of the first step from simulation (later steps depend on the first landing). */
  firstFee: string | null;
  amountOut: bigint;
  minOut: bigint;
  native: boolean;
};

function errorText(e: unknown): string {
  return typeof e === "string" ? e : explainBoingRpcError(e);
}

export function SwapPanel({
  market,
  account,
  unlocked,
  onOpenWallet,
  onOpenInObserver,
  onSwapped,
}: {
  market: DexMarket;
  account: WalletAccount | null;
  unlocked: boolean;
  onOpenWallet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
  onSwapped: () => void;
}): React.ReactElement {
  const { client } = useChain();
  const { tokens, pools } = market;
  const [tokenInId, setTokenInId] = useState<string>(() => tokens[0]?.id ?? "");
  const [tokenOutId, setTokenOutId] = useState<string>(() => tokens[1]?.id ?? "");
  const [amountText, setAmountText] = useState("");
  const [slippage, setSlippage] = useState(0.5);
  const [balances, setBalances] = useState<Record<string, bigint>>({});
  const [review, setReview] = useState<Review | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [doneId, setDoneId] = useState<string | null>(null);
  const [balanceNonce, setBalanceNonce] = useState(0);

  const tokenIn = tokens.find((t) => t.id === tokenInId) ?? null;
  const tokenOut = tokens.find((t) => t.id === tokenOutId) ?? null;
  const amountIn = tokenIn ? parseTokenAmount(amountText, tokenIn.decimals) : null;
  const best = useMemo(
    () => (tokenIn && tokenOut ? pickBestPool(pools, tokenIn.id, tokenOut.id, amountIn) : null),
    [pools, tokenIn, tokenOut, amountIn],
  );
  const quote = best?.quote ?? null;
  const minOut = quote ? (quote.amountOut * (10000n - slippageToBps(slippage))) / 10000n : null;
  const balanceIn = tokenIn ? balances[tokenIn.id] : undefined;

  useEffect(() => {
    if (!account) return;
    let cancelled = false;
    void Promise.all(
      tokens.map(async (t) => [t.id, await tokenBalance(client, t, account.address).catch(() => null)] as const),
    ).then((rows) => {
      if (cancelled) return;
      const next: Record<string, bigint> = {};
      for (const [id, v] of rows) if (v != null) next[id] = v;
      setBalances(next);
    });
    return () => {
      cancelled = true;
    };
  }, [client, tokens, account, balanceNonce]);

  const resetReview = () => {
    setReview(null);
    setError(null);
  };

  const flip = () => {
    setTokenInId(tokenOutId);
    setTokenOutId(tokenInId);
    setAmountText(quote && tokenOut ? toAmountInput(quote.amountOut, tokenOut.decimals) : "");
    resetReview();
  };

  const setMax = () => {
    if (!tokenIn || balanceIn == null) return;
    const max = tokenIn.native ? (balanceIn > NATIVE_FEE_RESERVE ? balanceIn - NATIVE_FEE_RESERVE : 0n) : balanceIn;
    setAmountText(toAmountInput(max, tokenIn.decimals));
    resetReview();
  };

  /** Build the swap with fresh pool state and nonce, then simulate its first step. */
  const onReview = async () => {
    if (!account || !best || !tokenIn || !tokenOut || amountIn == null) return;
    setBusy("Checking…");
    setError(null);
    setDoneId(null);
    try {
      const slippageBps = slippageToBps(slippage);
      let steps: Step[];
      let amountOut: bigint;
      let planMinOut: bigint;
      const native = isNativePool(best.pool);
      if (native) {
        const [state, acct] = await Promise.all([
          getBoingPoolState(client, best.pool.poolHex),
          client.getAccount(account.address),
        ]);
        const plan = planBoingNativeSwap({
          poolHex: best.pool.poolHex,
          wboingHex: WBOING_HEX,
          state,
          assetIn: tokenIn.native ? "native" : tokenIn.id,
          assetOut: tokenOut.native ? "native" : tokenOut.id,
          amountIn,
          slippageBps,
          senderHex: account.address,
          nonce: BigInt(acct.nonce),
          poolVersion: 10,
        });
        steps = [{ label: plan.steps.join(", "), tx: plan.tx }];
        amountOut = plan.amountOut;
        planMinOut = plan.minOut;
      } else {
        const plan = await quoteBoingCustodySwap(client, {
          poolHex: best.pool.poolHex,
          tokenInHex: tokenIn.id,
          amountIn,
          slippageBps,
          senderHex: account.address,
          routerHex: CUSTODY_ROUTER_HEX,
        });
        steps = plan.approveTx
          ? [
              { label: `Approve ${tokenIn.symbol}`, tx: plan.approveTx },
              { label: "Swap", tx: plan.swapTx },
            ]
          : [{ label: "Swap", tx: plan.swapTx }];
        amountOut = plan.amountOut;
        planMinOut = plan.minOut;
      }
      const first = await prepareBuiltTransaction(client, steps[0].tx);
      steps[0] = { ...steps[0], tx: first.tx };
      const sim = first.simulation;
      const firstFee =
        sim.network_fee != null
          ? `${formatNativeAmount(sim.network_fee, sim.network_fee_decimals ?? 18, { maxFractionDigits: 8 })} BOING`
          : null;
      setReview({ steps, firstFee, amountOut, minOut: planMinOut, native });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  const onConfirm = async () => {
    if (!review || !account || !best || !tokenIn || amountIn == null) return;
    setError(null);
    try {
      let lastId = "";
      for (let i = 0; i < review.steps.length; i++) {
        const step = review.steps[i];
        setBusy(review.steps.length > 1 ? `${step.label} (${i + 1} of ${review.steps.length})…` : "Swapping…");
        let tx = step.tx;
        if (i > 0) {
          // The approval has landed: re-plan the swap for a fresh nonce and reserves, then simulate it.
          const plan = await quoteBoingCustodySwap(client, {
            poolHex: best.pool.poolHex,
            tokenInHex: tokenIn.id,
            amountIn,
            slippageBps: slippageToBps(slippage),
            senderHex: account.address,
            routerHex: CUSTODY_ROUTER_HEX,
          });
          if (plan.approveTx) throw new Error("The approval isn't visible yet. Try again in a moment.");
          tx = (await prepareBuiltTransaction(client, plan.swapTx)).tx;
        }
        lastId = await signAndSubmit(client, account.index, tx);
        await waitForInclusion(client, lastId);
      }
      setDoneId(lastId);
      setReview(null);
      setAmountText("");
      setBalanceNonce((n) => n + 1);
      onSwapped();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  if (tokens.length < 2) {
    return <p className="finance__muted">No pools with liquidity were found on this network yet.</p>;
  }

  const insufficient = amountIn != null && balanceIn != null && amountIn > balanceIn;
  let buttonLabel = "Review swap";
  let disabled = false;
  if (!account) {
    buttonLabel = "Set up a wallet to swap";
  } else if (!unlocked) {
    buttonLabel = "Unlock your wallet to swap";
  } else if (amountIn == null) {
    buttonLabel = "Enter an amount";
    disabled = true;
  } else if (!best) {
    buttonLabel = "No pool for this pair";
    disabled = true;
  } else if (insufficient) {
    buttonLabel = `Not enough ${tokenIn?.symbol}`;
    disabled = true;
  }

  return (
    <div className="finance__swap">
      {doneId && (
        <div className="finance__success" role="status">
          Swap complete.{" "}
          <button type="button" className="finance__link" onClick={() => onOpenInObserver({ kind: "tx", id: doneId })}>
            View transaction
          </button>
        </div>
      )}

      <TokenAmountRow
        label="You pay"
        tokens={tokens}
        tokenId={tokenInId}
        onToken={(id) => {
          if (id === tokenOutId) setTokenOutId(tokenInId);
          setTokenInId(id);
          resetReview();
        }}
        balance={balanceIn}
        decimals={tokenIn?.decimals ?? 0}
        onMax={account ? setMax : undefined}
      >
        <input
          className="finance__amount"
          value={amountText}
          onChange={(e) => {
            setAmountText(e.target.value);
            resetReview();
          }}
          placeholder="0"
          inputMode="decimal"
          aria-label="Amount to pay"
        />
      </TokenAmountRow>

      <div className="finance__flip-row">
        <button type="button" className="finance__flip" onClick={flip} aria-label="Swap direction" title="Swap direction">
          ⇅
        </button>
      </div>

      <TokenAmountRow
        label="You receive"
        tokens={tokens}
        tokenId={tokenOutId}
        onToken={(id) => {
          if (id === tokenInId) setTokenInId(tokenOutId);
          setTokenOutId(id);
          resetReview();
        }}
        balance={tokenOut ? balances[tokenOut.id] : undefined}
        decimals={tokenOut?.decimals ?? 0}
      >
        <div className="finance__amount finance__amount--out">
          {quote && tokenOut ? formatTokenAmount(quote.amountOut, tokenOut.decimals) : "0"}
        </div>
      </TokenAmountRow>

      <div className="finance__slippage">
        <span>Slippage</span>
        {SLIPPAGE_OPTIONS.map((s) => (
          <button
            key={s}
            type="button"
            className={`finance__chip ${slippage === s ? "active" : ""}`}
            onClick={() => {
              setSlippage(s);
              resetReview();
            }}
          >
            {s}%
          </button>
        ))}
      </div>

      {quote && tokenIn && tokenOut && amountIn != null && minOut != null && best && (
        <dl className="finance__details">
          <dt>Rate</dt>
          <dd>
            1 {tokenIn.symbol} ≈ {formatRate(amountIn, quote.amountOut, tokenIn.decimals, tokenOut.decimals) ?? "—"}{" "}
            {tokenOut.symbol}
          </dd>
          <dt>Minimum received</dt>
          <dd>
            {formatTokenAmount(minOut, tokenOut.decimals)} {tokenOut.symbol}
          </dd>
          <dt>Price impact</dt>
          <dd className={quote.priceImpactBps > 500 ? "finance__warn" : undefined}>
            {(quote.priceImpactBps / 100).toFixed(2)}%
          </dd>
          <dt>Pool fee</dt>
          <dd>{(quote.feeBps / 100).toFixed(2)}%</dd>
          <dt>Pool</dt>
          <dd>
            <button
              type="button"
              className="finance__link finance__mono"
              onClick={() => onOpenInObserver({ kind: "account", address: best.pool.poolHex })}
            >
              {shortHex(best.pool.poolHex)}
            </button>
            {isNativePool(best.pool) && <span className="finance__muted"> · BOING is wrapped automatically</span>}
          </dd>
        </dl>
      )}

      {review && tokenOut && (
        <div className="finance__review">
          <h3 className="finance__h3">Confirm swap</h3>
          <p>
            You'll receive about{" "}
            <strong>
              {formatTokenAmount(review.amountOut, tokenOut.decimals)} {tokenOut.symbol}
            </strong>
            , and at least {formatTokenAmount(review.minOut, tokenOut.decimals)} {tokenOut.symbol}.
          </p>
          {review.steps.length > 1 ? (
            <p className="finance__muted">
              This takes {review.steps.length} transactions: {review.steps.map((s) => s.label).join(", then ")}. The
              approval covers exactly this amount.
              {review.firstFee && ` First network fee: ${review.firstFee}.`}
            </p>
          ) : (
            <p className="finance__muted">
              {review.native ? "One transaction: " + review.steps[0].label + "." : "One transaction."}
              {review.firstFee && ` Network fee: ${review.firstFee}.`}
            </p>
          )}
        </div>
      )}

      {error && <p className="finance__error">{error}</p>}

      <div className="finance__actions">
        {review && (
          <button type="button" className="finance__btn" disabled={busy != null} onClick={resetReview}>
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
          {busy ?? (review ? "Sign and swap" : buttonLabel)}
        </button>
      </div>
    </div>
  );
}

function TokenAmountRow({
  label,
  tokens,
  tokenId,
  onToken,
  balance,
  decimals,
  onMax,
  children,
}: {
  label: string;
  tokens: DexToken[];
  tokenId: string;
  onToken: (id: string) => void;
  balance: bigint | undefined;
  decimals: number;
  onMax?: () => void;
  children: React.ReactNode;
}) {
  return (
    <div className="finance__token-row">
      <div className="finance__token-row-head">
        <span>{label}</span>
        {balance != null && (
          <span>
            Balance: {formatTokenAmount(balance, decimals)}
            {onMax && (
              <button type="button" className="finance__link finance__max" onClick={onMax}>
                Max
              </button>
            )}
          </span>
        )}
      </div>
      <div className="finance__token-row-body">
        {children}
        <select value={tokenId} onChange={(e) => onToken(e.target.value)} aria-label={`${label} token`}>
          {tokens.map((t) => (
            <option key={t.id} value={t.id}>
              {t.symbol}
            </option>
          ))}
        </select>
      </div>
    </div>
  );
}
