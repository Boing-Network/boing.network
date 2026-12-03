import {
  buildBatchTransaction,
  buildBoingPoolCallTransaction,
  buildBoingTokenApproveTransaction,
  encodeBoingPoolV8AddLiquidityCalldata,
  encodeBoingPoolV8RemoveLiquidityCalldata,
  encodeReferenceApproveCalldata,
  encodeWboingDepositCalldata,
  encodeWboingWithdrawAllCalldata,
  getBoingTokenAllowance,
  type BoingClient,
  type BuildBatchCall,
} from "@boing-network/boing-sdk";
import { WBOING_HEX } from "../config";
import { isNativeBoingId } from "./dex";
import type { TxStep } from "./wallet";

/**
 * Add / remove liquidity on custody pools, ported from boing.finance `boingLiquidityTx.js`.
 * Pools that pair native BOING (wBOING) use one batch:
 *   add:    wBOING.deposit (BOING sent as value) → approve wBOING → approve other token → add_liquidity
 *   remove: remove_liquidity → wBOING.withdraw_all (the BOING side arrives as native BOING)
 * Token/token pools approve each side that lacks allowance (exactly the deposit), then call the pool.
 */

const lc = (h: string) => h.toLowerCase();

export type PoolSide = { poolHex: string; tokenAHex: string; tokenBHex: string };

/** One signed step. `build` takes the nonce at signing time, since earlier steps move it. */
export type LiquidityStep = TxStep;

export type PoolSnapshot = { reserveA: bigint; reserveB: bigint; totalLp: bigint };

export const isNativePair = (p: PoolSide): boolean => isNativeBoingId(p.tokenAHex) || isNativeBoingId(p.tokenBHex);

function uniqueIds(...ids: string[]): string[] {
  return ids.map(lc).filter((v, i, a) => /^0x[0-9a-f]{64}$/.test(v) && a.indexOf(v) === i);
}

/** Amount of the other token for `amount` of `side`, at the pool ratio (rounded up, as boing.finance does). */
export function pairedAmount(pool: PoolSnapshot, side: "a" | "b", amount: bigint): bigint | null {
  if (amount <= 0n || pool.reserveA <= 0n || pool.reserveB <= 0n) return null;
  const [rIn, rOut] = side === "a" ? [pool.reserveA, pool.reserveB] : [pool.reserveB, pool.reserveA];
  return (amount * rOut + rIn - 1n) / rIn;
}

/** LP minted by `add_liquidity` (v8–v10): first mint min(a, b); then min(a·T/ra, b·T/rb). */
export function lpMinted(pool: PoolSnapshot, a: bigint, b: bigint): bigint {
  if (a <= 0n || b <= 0n) return 0n;
  if (pool.totalLp === 0n) return a < b ? a : b;
  if (pool.reserveA === 0n || pool.reserveB === 0n) return 0n;
  const x = (a * pool.totalLp) / pool.reserveA;
  const y = (b * pool.totalLp) / pool.reserveB;
  return x < y ? x : y;
}

/** Tokens paid out for burning `burn` LP. */
export function removeAmounts(pool: PoolSnapshot, burn: bigint): { outA: bigint; outB: bigint } {
  if (burn <= 0n || pool.totalLp <= 0n) return { outA: 0n, outB: 0n };
  return { outA: (burn * pool.reserveA) / pool.totalLp, outB: (burn * pool.reserveB) / pool.totalLp };
}

/** `floor(x · (10000 − bps) / 10000)`. */
export function withSlippageFloor(x: bigint, slippageBps: bigint): bigint {
  return (x * (10000n - slippageBps)) / 10000n;
}

/** Share of the pool as a percentage string ("12.34%", "<0.01%"). */
export function sharePercent(mine: bigint, total: bigint): string | null {
  if (total <= 0n || mine <= 0n) return null;
  const bps = (mine * 1_000_000n) / total; // 1e-4 %
  if (bps === 0n) return "<0.01%";
  return `${(Number(bps) / 10_000).toFixed(2)}%`;
}

export async function planAddLiquidity(
  client: BoingClient,
  p: PoolSide & { senderHex: string; amountA: bigint; amountB: bigint; minLp: bigint; symbolA: string; symbolB: string },
): Promise<LiquidityStep[]> {
  const pool = lc(p.poolHex);
  const addCd = encodeBoingPoolV8AddLiquidityCalldata(p.amountA, p.amountB, p.minLp > 0n ? p.minLp : 1n, 0n);
  if (isNativePair(p)) {
    const w = WBOING_HEX;
    const aIsBoing = isNativeBoingId(p.tokenAHex);
    const [boingAmount, otherHex, otherAmount] = aIsBoing
      ? [p.amountA, p.tokenBHex, p.amountB]
      : [p.amountB, p.tokenAHex, p.amountA];
    const calls: BuildBatchCall[] = [
      { kind: "contractCallWithValue", contractHex: w, calldata: encodeWboingDepositCalldata(), value: boingAmount },
      { kind: "contractCall", contractHex: w, calldata: encodeReferenceApproveCalldata(pool, boingAmount) },
      { kind: "contractCall", contractHex: lc(otherHex), calldata: encodeReferenceApproveCalldata(pool, otherAmount) },
      { kind: "contractCall", contractHex: pool, calldata: addCd },
    ];
    const ids = uniqueIds(p.senderHex, pool, p.tokenAHex, p.tokenBHex, w);
    return [
      {
        label: "Wrap BOING, approve and add liquidity",
        build: (nonce) => buildBatchTransaction({ nonce, senderHex: p.senderHex, calls, accessList: { read: ids, write: ids } }),
      },
    ];
  }
  const steps: LiquidityStep[] = [];
  const legs: [string, bigint, string][] = [
    [p.tokenAHex, p.amountA, p.symbolA],
    [p.tokenBHex, p.amountB, p.symbolB],
  ];
  for (const [token, amount, symbol] of legs) {
    const have = await getBoingTokenAllowance(client, token, p.senderHex, pool).catch(() => 0n);
    if (have >= amount) continue;
    steps.push({
      label: `Approve ${symbol}`,
      build: (nonce) => buildBoingTokenApproveTransaction({ nonce, senderHex: p.senderHex, tokenHex: token, toHex: pool, amount }),
    });
  }
  steps.push({
    label: "Add liquidity",
    build: (nonce) =>
      buildBoingPoolCallTransaction({
        nonce,
        senderHex: p.senderHex,
        poolHex: pool,
        calldata: addCd,
        extraAccountsHex: [p.tokenAHex, p.tokenBHex],
      }),
  });
  return steps;
}

export function planRemoveLiquidity(p: PoolSide & { senderHex: string; burn: bigint; minA: bigint; minB: bigint }): LiquidityStep[] {
  const pool = lc(p.poolHex);
  const removeCd = encodeBoingPoolV8RemoveLiquidityCalldata(p.burn, p.minA, p.minB, 0n);
  if (isNativePair(p)) {
    const w = WBOING_HEX;
    const ids = uniqueIds(p.senderHex, pool, p.tokenAHex, p.tokenBHex, w);
    return [
      {
        label: "Remove liquidity and unwrap BOING",
        build: (nonce) =>
          buildBatchTransaction({
            nonce,
            senderHex: p.senderHex,
            calls: [
              { kind: "contractCall", contractHex: pool, calldata: removeCd },
              { kind: "contractCall", contractHex: w, calldata: encodeWboingWithdrawAllCalldata() },
            ],
            accessList: { read: ids, write: ids },
          }),
      },
    ];
  }
  return [
    {
      label: "Remove liquidity",
      build: (nonce) =>
        buildBoingPoolCallTransaction({
          nonce,
          senderHex: p.senderHex,
          poolHex: pool,
          calldata: removeCd,
          extraAccountsHex: [p.tokenAHex, p.tokenBHex],
        }),
    },
  ];
}
