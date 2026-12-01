#!/usr/bin/env node
/**
 * Mainnet beta (chain 6914) canary transaction.
 *
 * Blocks are produced only when there are transactions, so the 10-minute probe cannot tell a quiet
 * chain from a stalled one. This script sends one tiny self-transfer from a dedicated canary account
 * and waits for it to land in a block. If it does not land in time, the run fails and GitHub emails
 * the alert (see `.github/workflows/mainnet-beta-canary.yml` and docs/MAINNET-BETA-LAUNCH-RUNBOOK.md §5).
 *
 * Env:
 *   MAINNET_RPC_URL                 public RPC (required)
 *   MAINNET_CANARY_SECRET_HEX       0x + 64 hex, Ed25519 secret of the canary account (required).
 *                                   Fund it with a small amount only; it holds nothing else.
 *   MAINNET_CANARY_MAX_WAIT_SECONDS how long to wait for inclusion (default 120)
 *   MAINNET_CANARY_LOW_BALANCE_RUNS warn when the balance covers fewer runs than this (default 120, ~30 days at 4 runs a day)
 *   MAINNET_CANARY_EXPECT_CHAIN_ID  default 6914
 *
 * Exit 0 = landed, 1 = alert (not included, failed, or the chain looks wrong), 2 = misconfigured.
 */
import {
  createClient,
  estimateMicroTransferFee,
  explainBoingRpcError,
  hexToBytes,
  senderHexFromSecretKey,
  submitTransferWithSimulationRetry,
} from '@boing-network/boing-sdk';

const UA = 'boing-sdk/json-rpc boing-mainnet-beta-canary/1';

/** Pure: decide what a finished wait means. Exported for tests. */
export function judgeReceipt(receipt, { waitedSeconds, maxWaitSeconds }) {
  if (!receipt) {
    return {
      ok: false,
      message: `canary tx not included after ${waitedSeconds}s (limit ${maxWaitSeconds}s): the validator may be stalled or the mempool is not draining`,
    };
  }
  if (receipt.success !== true) {
    return { ok: false, message: `canary tx included at height ${receipt.block_height} but failed: ${receipt.error ?? 'unknown error'}` };
  }
  return { ok: true, message: `canary tx landed at height ${receipt.block_height} after ~${waitedSeconds}s` };
}

/** Pure: how many more runs the balance pays for, given the fee per run. Exported for tests. */
export function runsLeft(balanceBaseUnits, feePerRun) {
  const fee = feePerRun > 0n ? feePerRun : 1n;
  return balanceBaseUnits / fee;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  const rpcUrl = (process.env.MAINNET_RPC_URL || '').trim();
  const secretHex = (process.env.MAINNET_CANARY_SECRET_HEX || '').trim();
  const maxWaitSeconds = Number(process.env.MAINNET_CANARY_MAX_WAIT_SECONDS || '120');
  const lowRuns = BigInt(process.env.MAINNET_CANARY_LOW_BALANCE_RUNS || '120');
  const expectChainId = Number(process.env.MAINNET_CANARY_EXPECT_CHAIN_ID || '6914');
  if (!rpcUrl || !/^0x[0-9a-fA-F]{64}$/.test(secretHex)) {
    console.error('MAINNET_RPC_URL and MAINNET_CANARY_SECRET_HEX (0x + 64 hex) are required');
    process.exit(2);
  }

  const client = createClient({ baseUrl: rpcUrl, extraHeaders: { 'User-Agent': UA } });
  const secret = hexToBytes(secretHex);
  const senderHex = await senderHexFromSecretKey(secret);

  const health = await client.health();
  if (health?.chain_id !== expectChainId) {
    console.error(`MAINNET CANARY ALERT: chain_id is ${health?.chain_id}, expected ${expectChainId}`);
    process.exit(1);
  }

  // Leave a margin over the micro fee: the declared fee schedule can change by release.
  const feePerRun = estimateMicroTransferFee() * 2n + 1n;
  const balance = BigInt((await client.getBalance(senderHex)).balance);
  const left = runsLeft(balance, feePerRun);
  if (left < lowRuns) {
    // A GitHub warning annotation, visible on the run; the run itself still passes.
    console.log(`::warning title=Canary balance low::canary account ${senderHex} covers about ${left} more runs; top it up from the treasury`);
  }

  const { tx_hash } = await submitTransferWithSimulationRetry({
    client,
    secretKey32: secret,
    senderHex,
    toHex: senderHex,
    amount: 1n,
  });
  console.log(`submitted canary ${tx_hash} from ${senderHex}`);

  const started = Date.now();
  let receipt = null;
  while ((Date.now() - started) / 1000 < maxWaitSeconds) {
    await sleep(6_000);
    receipt = await client.getTransactionReceipt(tx_hash).catch(() => null);
    if (receipt) break;
  }
  const verdict = judgeReceipt(receipt, { waitedSeconds: Math.round((Date.now() - started) / 1000), maxWaitSeconds });
  if (!verdict.ok) {
    console.error(`MAINNET CANARY ALERT (${rpcUrl}): ${verdict.message}`);
    process.exit(1);
  }
  console.log(verdict.message);
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch((e) => {
    console.error(`MAINNET CANARY ALERT: ${explainBoingRpcError(e)}`);
    process.exit(1);
  });
}
