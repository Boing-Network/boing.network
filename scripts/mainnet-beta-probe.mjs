#!/usr/bin/env node
/**
 * Mainnet beta (chain 6914) external probe — run every 10 minutes by
 * `.github/workflows/mainnet-beta-probe.yml`; a failing run is the alert (GitHub emails the
 * workflow's owner; see docs/MAINNET-BETA-LAUNCH-RUNBOOK.md §5).
 *
 * Checks, against the PUBLIC endpoint users hit:
 *   1. Gateway health (`/__gateway/health`) answers 200 — catches Worker outages and the Free-plan
 *      daily request cliff (Cloudflare error 1027 returns HTML, not JSON).
 *   2. `boing_health`: ok, chain_id 6914, at least MIN_PEERS peers (the hot standby).
 *   3. Beta rails have not drifted: liveness slash / bridge / governance txs null, equivocation
 *      slashing never (null or the u64::MAX sentinel), Blake3 opcode on from genesis (0; the fixed
 *      token templates need it).
 *   4. Head height is not below MAINNET_PROBE_MIN_HEIGHT (set it after launch; catches a validator
 *      that restarted from an empty data dir).
 *
 * Env: MAINNET_RPC_URL (required), MAINNET_PROBE_MIN_PEERS (default 1), MAINNET_PROBE_MIN_HEIGHT (default 0).
 * Exit 0 = healthy, 1 = alert, 2 = misconfigured.
 */
const raw = (process.env.MAINNET_RPC_URL || '').trim();
const base = `${raw.replace(/\/+$/, '')}/`;
const minPeers = Number(process.env.MAINNET_PROBE_MIN_PEERS || '1');
const minHeight = Number(process.env.MAINNET_PROBE_MIN_HEIGHT || '0');
const UA = 'boing-sdk/json-rpc boing-mainnet-beta-probe/1';
const problems = [];

async function withTimeout(p, ms = 15_000) {
  const ac = new AbortController();
  const t = setTimeout(() => ac.abort(), ms);
  try {
    return await p(ac.signal);
  } finally {
    clearTimeout(t);
  }
}

async function rpc(method, params = []) {
  return withTimeout(async (signal) => {
    const res = await fetch(base, {
      method: 'POST',
      signal,
      headers: { 'Content-Type': 'application/json', 'User-Agent': UA },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    const text = await res.text();
    if (!res.ok) throw new Error(`${method}: HTTP ${res.status} ${text.slice(0, 160)}`);
    let j;
    try {
      j = JSON.parse(text);
    } catch {
      throw new Error(`${method}: non-JSON response (Worker limit / error page?) ${text.slice(0, 160)}`);
    }
    if (j.error) throw new Error(`${method}: ${JSON.stringify(j.error)}`);
    return j.result;
  });
}

/** Pure: rail drift and identity checks over a `boing_health` result. Exported for tests. */
export function healthProblems(h, { minPeers: mp = 1, minHeight: mh = 0 } = {}) {
  const out = [];
  if (!h || h.ok !== true) out.push('boing_health.ok is not true');
  if (h?.chain_id !== 6914) out.push(`chain_id is ${h?.chain_id}, expected 6914`);
  if (typeof h?.peer_count === 'number' && h.peer_count < mp) out.push(`peer_count ${h.peer_count} < ${mp} (standby disconnected?)`);
  for (const k of [
    'liveness_slash_activation_height',
    'bridge_activation_height',
    'governance_consensus_tx_activation_height',
  ]) {
    if (h?.[k] != null) out.push(`rail drift: ${k} = ${h[k]} (must be null during the beta)`);
  }
  if (h?.blake3_opcode_activation_height !== 0) {
    out.push(`rail drift: blake3_opcode_activation_height = ${h?.blake3_opcode_activation_height} (must be 0: on from genesis)`);
  }
  const eq = h?.equivocation_slash_activation_height;
  if (eq != null && !(Number(eq) >= 1e18)) out.push(`rail drift: equivocation slashing activates at ${eq}`);
  if (typeof h?.head_height === 'number' && h.head_height < mh) out.push(`head_height ${h.head_height} < ${mh} (validator lost its chain?)`);
  return out;
}

async function main() {
  if (!raw) {
    console.error('MAINNET_RPC_URL is not set');
    process.exit(2);
  }
  try {
    await withTimeout(async (signal) => {
      const res = await fetch(new URL('__gateway/health', base), { signal, headers: { 'User-Agent': UA } });
      if (!res.ok) problems.push(`gateway health HTTP ${res.status}`);
    });
  } catch (e) {
    problems.push(`gateway health: ${e.message}`);
  }
  try {
    const h = await rpc('boing_health');
    if (typeof h?.head_height !== 'number') {
      h.head_height = Number(await rpc('boing_chainHeight'));
    }
    problems.push(...healthProblems(h, { minPeers, minHeight }));
    console.log(`head=${h.head_height} peers=${h.peer_count} version=${h.client_version}`);
  } catch (e) {
    problems.push(e.message);
  }
  if (problems.length) {
    console.error(`MAINNET BETA ALERT (${base}):\n - ${problems.join('\n - ')}`);
    process.exit(1);
  }
  console.log('mainnet beta probe: healthy');
}

if (import.meta.url === `file://${process.argv[1]}`) {
  await main();
}
