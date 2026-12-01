#!/usr/bin/env node
/**
 * Mainnet beta block archive (off-site backup of the chain).
 *
 * Dumps every block from genesis to the tip as JSON Lines (one `boing_getBlockByHeight(h, true)`
 * result per line, the same format `crates/boing-node/tests/testnet_replay.rs` replays) and checks
 * the archive before it is kept:
 *   - heights run 0..tip with no gaps,
 *   - every block's parent_hash is the previous block's hash,
 *   - the archived tip hash equals the tip hash the public RPC reports (so the node we copied from
 *     is on the same chain users see).
 *
 * The state can be rebuilt by replaying these blocks, so together with the hot standby and Fly
 * volume snapshots this is the third copy of the chain (docs/MAINNET-BETA-LAUNCH-RUNBOOK.md §6).
 *
 * Reads from the standby's Fly origin (with the origin-gate header) so the dump does not spend the
 * Cloudflare Workers free-plan request budget; only the final tip check goes through the gateway.
 *
 * Env:
 *   ARCHIVE_RPC_URL           RPC to dump from, normally https://boing-mainnet-standby.fly.dev/ (required)
 *   ARCHIVE_ORIGIN_GATE_TOKEN value for X-Boing-Origin-Gate when dumping from a gated Fly origin
 *   ARCHIVE_PUBLIC_RPC_URL    public RPC for the tip cross-check (optional; skipped when unset)
 *   ARCHIVE_OUT               output file (default mainnet-blocks.jsonl)
 *   ARCHIVE_BATCH             JSON-RPC batch size (default 25)
 *
 * Exit 0 = archive written and verified, 1 = verification failed, 2 = misconfigured.
 */
import { createWriteStream } from 'node:fs';

const UA = 'boing-sdk/json-rpc boing-mainnet-block-archive/1';

/** Normalise a hash that may be `0x…` hex, bare hex, or a byte array (older dumps). */
export function hashHex(v) {
  if (Array.isArray(v)) return v.map((b) => Number(b).toString(16).padStart(2, '0')).join('');
  if (typeof v === 'string') return v.toLowerCase().replace(/^0x/, '');
  return '';
}

/** Pure: verify a list of blocks forms one unbroken chain from height 0. Exported for tests. */
export function verifyChain(blocks) {
  const problems = [];
  let prevHash = null;
  blocks.forEach((b, i) => {
    const h = Number(b?.header?.height);
    if (h !== i) problems.push(`expected height ${i}, found ${b?.header?.height}`);
    if (!hashHex(b?.hash)) problems.push(`block ${i} has no hash`);
    if (i > 0 && hashHex(b?.header?.parent_hash) !== prevHash) {
      problems.push(`block ${i} parent_hash does not match block ${i - 1} hash`);
    }
    prevHash = hashHex(b?.hash);
  });
  return problems;
}

async function rpcBatch(url, headers, calls) {
  const body = calls.map(([method, params], i) => ({ jsonrpc: '2.0', id: i, method, params }));
  const res = await fetch(url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'User-Agent': UA, ...headers },
    body: JSON.stringify(body.length === 1 ? body[0] : body),
    signal: AbortSignal.timeout(60_000),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`HTTP ${res.status} from ${url}: ${text.slice(0, 160)}`);
  const parsed = JSON.parse(text);
  const list = Array.isArray(parsed) ? parsed : [parsed];
  list.sort((a, b) => a.id - b.id);
  return list.map((r) => {
    if (r.error) throw new Error(JSON.stringify(r.error));
    return r.result;
  });
}

async function main() {
  const url = (process.env.ARCHIVE_RPC_URL || '').trim();
  if (!url) {
    console.error('ARCHIVE_RPC_URL is required');
    process.exit(2);
  }
  const headers = process.env.ARCHIVE_ORIGIN_GATE_TOKEN
    ? { 'X-Boing-Origin-Gate': process.env.ARCHIVE_ORIGIN_GATE_TOKEN }
    : {};
  const out = process.env.ARCHIVE_OUT || 'mainnet-blocks.jsonl';
  const batch = Math.max(1, Number(process.env.ARCHIVE_BATCH || '25'));

  const [tipRaw] = await rpcBatch(url, headers, [['boing_chainHeight', []]]);
  const tip = Number(tipRaw);
  const blocks = [];
  for (let start = 0; start <= tip; start += batch) {
    const calls = [];
    for (let h = start; h <= Math.min(tip, start + batch - 1); h++) calls.push(['boing_getBlockByHeight', [h, true]]);
    blocks.push(...(await rpcBatch(url, headers, calls)));
  }

  const problems = verifyChain(blocks);
  const publicUrl = (process.env.ARCHIVE_PUBLIC_RPC_URL || '').trim();
  if (publicUrl && blocks.length) {
    const [pub] = await rpcBatch(publicUrl, {}, [['boing_getBlockByHeight', [tip, false]]]);
    if (hashHex(pub?.hash) !== hashHex(blocks[blocks.length - 1].hash)) {
      problems.push(`tip ${tip}: archived hash differs from the public RPC's (standby on a different chain?)`);
    }
  }
  if (problems.length) {
    console.error(`BLOCK ARCHIVE FAILED:\n - ${problems.slice(0, 20).join('\n - ')}`);
    process.exit(1);
  }

  const ws = createWriteStream(out);
  for (const b of blocks) ws.write(`${JSON.stringify(b)}\n`);
  await new Promise((r, j) => ws.end((e) => (e ? j(e) : r())));
  console.log(`archived ${blocks.length} blocks (0..${tip}), tip hash 0x${hashHex(blocks[blocks.length - 1]?.hash)} -> ${out}`);
}

if (import.meta.url === `file://${process.argv[1]}`) {
  main().catch((e) => {
    console.error(`BLOCK ARCHIVE FAILED: ${e.message}`);
    process.exit(1);
  });
}
