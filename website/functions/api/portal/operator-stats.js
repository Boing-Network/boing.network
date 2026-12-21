// All-time proposal index. The leaderboard uses a different, rolling metric.
const HEX = /^0x[0-9a-f]{64}$/;
const headers = { 'cache-control': 'no-store' };

export function statsFor(snapshot, account) {
  const counts = snapshot.counts;
  const owners = snapshot.owners;
  const byOwner = new Map();
  let total = 0;
  for (const [id, row] of Object.entries(counts)) {
    const owner = owners[id] ?? id;
    if (!HEX.test(id) || !HEX.test(owner) || !Number.isSafeInteger(row.count) || row.count <= 0 ||
        !Number.isFinite(Date.parse(row.first)) || !Number.isFinite(Date.parse(row.last))) {
      throw new Error('Invalid proposer row');
    }
    total += row.count;
    const v = byOwner.get(owner) ?? { count: 0, first: row.first, last: row.last };
    v.count += row.count;
    if (row.first < v.first) v.first = row.first;
    if (row.last > v.last) v.last = row.last;
    byOwner.set(owner, v);
  }
  if (!total || total !== snapshot.end) throw new Error('Incomplete index');
  const entry = byOwner.get(account) ?? byOwner.get(owners[account]);
  return {
    ok: true, indexed_height: total, indexed_at: snapshot.updated,
    blocks_proposed: entry?.count ?? 0,
    rank: entry ? 1 + [...byOwner.values()].filter(v => v.count > entry.count).length : null,
    total_operators: byOwner.size,
    uptime_estimate: entry ? { first_block_at: entry.first, last_block_at: entry.last } : null,
  };
}

export async function onRequestGet({ env, request }) {
  const raw = new URL(request.url).searchParams.get('account_id_hex')?.trim().toLowerCase() ?? '';
  const id = raw.startsWith('0x') ? raw : '0x' + raw;
  if (!HEX.test(id)) return Response.json({ ok: false, message: 'Invalid account' }, { status: 400, headers });
  try {
    const row = await env.DB.prepare('SELECT payload FROM operator_proposal_index WHERE id = 1').first();
    const index = JSON.parse(row.payload);
    const age = Date.now() - Date.parse(index.updated);
    if (!Number.isFinite(age) || age < -60000 || age > 10 * 60000) throw new Error('Stale index');
    return Response.json(statsFor(index, id), { headers });
  } catch {
    return Response.json({ ok: false, message: 'Operator index unavailable' }, { status: 503, headers });
  }
}
