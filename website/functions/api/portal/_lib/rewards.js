/**
 * Quest Rewards: anti-farming signals, eligibility and amounts. Pure functions, no I/O.
 * Shared by the credibility indexer (funding signals), the payout script (rounds) and the checker API.
 * Rules: website/src/config/rewards-rules-v1.json. Plan: docs/QUEST-REWARDS.md.
 */
import { REWARDS_RULES } from './rewardsRules.js';
import { PASSPORT_RULES } from './quests.js';

const lc = (s) => String(s || '').toLowerCase();
export const BASE_UNITS_PER_BOING = 10n ** 18n;
const TIERS = ['none', 'bronze', 'silver', 'gold'];

/** Native BOING moved by a tx row from `boing_getAccountTransactions`: [{ to, amount }] (base units). */
function transfersOf(tx) {
  const p = tx.payload || {};
  const out = [];
  const amt = (v) => {
    try { return BigInt(String(v ?? '0').split('.')[0]); } catch { return 0n; }
  };
  if (p.kind === 'transfer' && p.to) out.push({ to: lc(p.to), amount: amt(p.amount) });
  if (p.kind === 'batch' && Array.isArray(p.steps)) {
    for (const s of p.steps) if (s && s.to) out.push({ to: lc(s.to), amount: amt(s.amount) });
  }
  return out;
}

/**
 * Funding signals for one account from its tx history (any order).
 * - first_funder: sender of the oldest successful tx that sent BOING to the account
 * - sweep_to: account that received the most BOING from it, with its share of everything sent (bps)
 */
export function computeFunding(account, txs, faucetHex = PASSPORT_RULES.verification.faucet_account_hex) {
  const acct = lc(account);
  const faucet = lc(faucetHex);
  const ordered = [...(txs || [])].filter((t) => t && t.success)
    .sort((a, b) => (a.block_height - b.block_height) || (a.tx_index - b.tx_index));
  let first = null;
  let faucetDrips = 0;
  let nonFaucetIn = 0;
  let inTotal = 0n;
  const outBy = new Map();
  let outTotal = 0n;
  for (const t of ordered) {
    const sender = lc(t.sender);
    for (const tr of transfersOf(t)) {
      if (sender !== acct && tr.to === acct) {
        if (!first) first = { from: sender, at: t.timestamp ? new Date(t.timestamp * 1000).toISOString() : null, height: t.block_height };
        if (sender === faucet) faucetDrips++;
        else nonFaucetIn++;
        inTotal += tr.amount;
      }
      if (sender === acct && tr.to !== acct) {
        outBy.set(tr.to, (outBy.get(tr.to) || 0n) + tr.amount);
        outTotal += tr.amount;
      }
    }
  }
  let sweepTo = null;
  let sweepAmt = 0n;
  for (const [to, a] of outBy) if (a > sweepAmt) { sweepTo = to; sweepAmt = a; }
  return {
    first_funder: first?.from || null,
    first_funded_at: first?.at || null,
    first_funder_is_faucet: !!first && first.from === faucet,
    faucet_drips_in: faucetDrips,
    non_faucet_in: nonFaucetIn,
    sweep_to: sweepTo,
    sweep_bps: outTotal > 0n ? Number((sweepAmt * 10000n) / outTotal) : 0,
    sent_out_base: outTotal.toString(),
    received_in_base: inTotal.toString(),
    // Share of everything received that was sent on (relay hops forward ~99.6%).
    pass_through_bps: inTotal > 0n ? Number(((outTotal > inTotal ? inTotal : outTotal) * 10000n) / inTotal) : 0,
  };
}

/** Creation time (ms) of a Discord account from its snowflake id; null when it is not a snowflake. */
export function discordCreatedMs(discordId) {
  try {
    const id = BigInt(String(discordId));
    if (id <= 0n) return null;
    return Number((id >> 22n) + 1420070400000n);
  } catch {
    return null;
  }
}

/**
 * Cohorts: accounts first funded in the same UTC hour that also reached the exact same tiers. Real people
 * rarely line up like that; a scripted wave (faucet drip, then the same quest actions) does.
 * Returns Map(account -> { key, size }) for cohorts of at least minSize.
 */
export function findCohorts(rows, minSize) {
  const groups = new Map();
  for (const r of rows) {
    if (!r.first_funded_at) continue;
    const hour = String(r.first_funded_at).slice(0, 13);
    const sig = Object.entries(r.tiers || {}).sort(([x], [y]) => (x < y ? -1 : 1)).map(([t, v]) => `${t}=${v}`).join(',');
    const key = `cohort:${hour}:${sig}`;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(lc(r.account_id_hex));
  }
  const out = new Map();
  for (const [key, list] of groups) if (list.length >= minSize) for (const a of list) out.set(a, { key, size: list.length });
  return out;
}

/** Weight of one account: sum over its tracks of the tier weight. */
export function accountWeight(tiersByTrack, weights = REWARDS_RULES.allocation.weights) {
  let w = 0;
  for (const [track, tier] of Object.entries(tiersByTrack || {})) w += weights[track]?.[tier] || 0;
  return w;
}

/**
 * Group accounts that share a non-faucet first funder or a sweep destination (sweep_bps >= 5000).
 * Returns Map(account -> { key, size }) for every account in a group of at least minSize.
 */
export function findClusters(fundingRows, minSize = REWARDS_RULES.eligibility.funding_cluster.min_cluster_size) {
  const groups = new Map();
  // Root funder: follow first_funder links through known accounts (A funded B funded C ...), so a chain of
  // fresh relay addresses groups under its seed even though every hop has a different direct funder.
  const parent = new Map(fundingRows.filter((f) => f.first_funder && !f.first_funder_is_faucet).map((f) => [lc(f.account_id_hex), lc(f.first_funder)]));
  const rootOf = (a) => {
    let cur = a;
    const seen = new Set();
    while (parent.has(cur) && !seen.has(cur)) { seen.add(cur); cur = parent.get(cur); }
    return cur;
  };
  const add = (key, acct) => {
    if (!groups.has(key)) groups.set(key, new Set());
    groups.get(key).add(acct);
  };
  for (const f of fundingRows) {
    const acct = lc(f.account_id_hex);
    if (f.first_funder && !f.first_funder_is_faucet) {
      add(`funder:${lc(f.first_funder)}`, acct);
      const root = rootOf(acct);
      if (root !== lc(f.first_funder)) add(`root:${root}`, acct);
    }
    if (f.sweep_to && Number(f.sweep_bps || 0) >= 5000) add(`sweep:${lc(f.sweep_to)}`, acct);
  }
  const out = new Map();
  for (const [key, set] of groups) {
    if (set.size < minSize) continue;
    for (const a of set) {
      const prev = out.get(a);
      if (!prev || set.size > prev.size) out.set(a, { key, size: set.size });
    }
  }
  return out;
}

/**
 * Eligibility for every account in a snapshot.
 * @param {object} p
 * @param {{account_id_hex:string, track:string, tier:string, score:number}[]} p.entries snapshot rows
 * @param {Map<string,object>} p.signals account -> passport_signals row
 * @param {Map<string,object>} p.funding account -> passport_funding row
 * @param {Set<string>} p.registered registered accounts
 * @param {Map<string,string>} p.discordOf account -> discord_id
 * @param {Map<string,string>} [p.guildJoinedOf] account -> ISO time its Discord user joined the Boing server
 * @param {string|null} p.asOf ISO time account and Discord ages are measured at (activity cutoff or snapshot time)
 * @returns {{account_id_hex, tiers, weight, status: 'eligible'|'held'|'ineligible', reasons: string[], group: string|null}[]}
 */
export function evaluateEligibility({ entries, signals, funding, registered, discordOf, guildJoinedOf = new Map(), asOf = null, rules = REWARDS_RULES }) {
  const el = rules.eligibility;
  const minRank = TIERS.indexOf(el.min_tier);
  const byAcct = new Map();
  for (const e of entries) {
    const a = lc(e.account_id_hex);
    if (!byAcct.has(a)) byAcct.set(a, {});
    if (TIERS.indexOf(e.tier) >= minRank) byAcct.get(a)[e.track] = e.tier;
  }
  const clusters = findClusters([...funding.values()].filter((f) => byAcct.has(lc(f.account_id_hex))), el.funding_cluster.min_cluster_size);
  const cohorts = el.cohort
    ? findCohorts([...byAcct.entries()].map(([a, tiers]) => ({ account_id_hex: a, tiers, first_funded_at: funding.get(a)?.first_funded_at })), el.cohort.min_size)
    : new Map();
  const asOfMs = asOf ? Date.parse(asOf) : null;
  // One account per Discord: the account that linked first keeps it (discordOf is unique by design; this guards copies).
  const seenDiscord = new Set();
  const out = [];
  for (const [a, tiers] of [...byAcct.entries()].sort(([x], [y]) => (x < y ? -1 : 1))) {
    const reasons = [];
    let status = 'eligible';
    const sig = signals.get(a);
    const weight = accountWeight(tiers, rules.allocation.weights);
    if (weight <= 0) { reasons.push('below_min_tier'); status = 'ineligible'; }
    if (el.registration_required && !registered.has(a)) { reasons.push('not_registered'); status = 'ineligible'; }
    if (el.requires_non_faucet_tx && !(Number(sig?.tx_sent || 0) >= 1)) { reasons.push('no_own_tx'); status = 'ineligible'; }
    if (Number(sig?.active_days || 0) < el.min_active_days) { reasons.push('few_active_days'); status = 'ineligible'; }
    const d = discordOf.get(a);
    if (el.requires_verified_discord && !d) { reasons.push('no_discord'); status = 'ineligible'; }
    if (el.one_account_per_discord && d) {
      if (seenDiscord.has(d)) { reasons.push('duplicate_discord'); status = 'ineligible'; }
      seenDiscord.add(d);
    }
    const minDiscordAge = el.min_discord_account_age_days;
    if (d && minDiscordAge && asOfMs) {
      const born = discordCreatedMs(d);
      if (born == null || asOfMs - born < minDiscordAge * 86400000) { reasons.push('discord_too_new'); status = 'ineligible'; }
    }
    // Joined the Boing Discord server long enough before the cutoff: bought aged Discord accounts still have to
    // join early, and a late wave of joins is visible to moderators.
    const minGuildDays = el.min_guild_member_days;
    let guildUnknown = false;
    if (d && minGuildDays && asOfMs) {
      const joined = guildJoinedOf.get(a);
      if (!joined) guildUnknown = true;
      else if (asOfMs - Date.parse(joined) < minGuildDays * 86400000) { reasons.push('discord_joined_late'); status = 'ineligible'; }
    }
    const f = funding.get(a);
    const relayBps = el.relay?.max_pass_through_bps;
    if (relayBps != null && f && !f.first_funder_is_faucet && Number(f.pass_through_bps || 0) >= relayBps) {
      reasons.push('relay_account'); status = 'ineligible';
    }
    const minAge = el.min_account_age_days;
    if (minAge && asOf && f?.first_funded_at && Date.parse(asOf) - Date.parse(f.first_funded_at) < minAge * 86400000) {
      reasons.push('account_too_new'); status = 'ineligible';
    }
    let group = null;
    if (status === 'eligible') {
      const c = clusters.get(a);
      if (c) { reasons.push(`cluster:${c.key}:${c.size}`); status = 'held'; group = c.key; }
      const h = cohorts.get(a);
      if (h) { reasons.push(`cluster:${h.key}:${h.size}`); status = 'held'; group = group || h.key; }
      // No funding row, or a row without a first funder: the indexer stores first_funder / first_funded_at as
      // null when it could not read the whole history (credibility-indexer max_history_pages or page budget).
      // Without them the age, cohort and funder-cluster checks above silently pass, so hold instead.
      const fr = funding.get(a);
      if (!fr || !fr.first_funder) { reasons.push('funding_unknown'); status = 'held'; }
      // Not in the server, or the sync has not read the join date yet.
      if (guildUnknown) { reasons.push('discord_join_unknown'); status = 'held'; }
      if (Object.values(tiers).includes('gold')) reasons.push('review_gold');
    }
    out.push({ account_id_hex: a, tiers, weight: status === 'ineligible' ? 0 : weight, status, reasons, group });
  }
  return out;
}

/**
 * Split `budget` (base units) by weight with a per-account cap; excess over the cap is shared among the
 * others by weight until nobody is over. Integer math: remainders go to the largest weights first, so the
 * sum is exactly min(budget, cap x n). Returns Map(account -> bigint).
 */
export function allocate(weighted, budget, cap) {
  const out = new Map();
  let open = weighted.filter((x) => x.weight > 0).map((x) => ({ a: x.account_id_hex, w: BigInt(Math.round(x.weight * 1000)) }));
  let left = budget;
  for (;;) {
    if (!open.length || left <= 0n) break;
    const W = open.reduce((s, x) => s + x.w, 0n);
    const over = open.filter((x) => (left * x.w) / W >= cap);
    if (!over.length) {
      let given = 0n;
      const shares = open.map((x) => ({ ...x, s: (left * x.w) / W }));
      for (const x of shares) given += x.s;
      let rem = left - given;
      shares.sort((p, q) => (q.w > p.w ? 1 : q.w < p.w ? -1 : p.a < q.a ? -1 : 1));
      for (const x of shares) {
        const extra = rem > 0n && x.s < cap ? 1n : 0n;
        rem -= extra;
        out.set(x.a, x.s + extra);
      }
      break;
    }
    for (const x of over) { out.set(x.a, cap); left -= cap; }
    const capped = new Set(over.map((x) => x.a));
    open = open.filter((x) => !capped.has(x.a));
  }
  return out;
}

/** True when every track the account qualifies in is Bronze. */
export const isBronzeOnly = (tiers) => {
  const t = Object.values(tiers || {});
  return t.length > 0 && t.every((x) => x === 'bronze');
};

/**
 * Round allocation with a ceiling on what Bronze-only accounts receive together (`limit`, base units; null for
 * none). If the plain split gives them more, they share `limit` and everyone else shares the rest, each with the
 * per-account cap. Bronze is the tier scripts reach most easily, so this keeps volume from outweighing depth.
 */
export function allocateRound(weighted, budget, cap, limit = null) {
  const plain = allocate(weighted, budget, cap);
  if (limit == null) return plain;
  const bronze = weighted.filter((x) => isBronzeOnly(x.tiers));
  const bronzeTotal = bronze.reduce((s, x) => s + (plain.get(x.account_id_hex) || 0n), 0n);
  if (bronzeTotal <= limit) return plain;
  const rest = weighted.filter((x) => !isBronzeOnly(x.tiers));
  return new Map([...allocate(bronze, limit, cap), ...allocate(rest, budget - limit, cap)]);
}

/**
 * Cap what one linked group (a funding cluster or cohort) can receive in a round, even if review releases
 * it: members are scaled down in proportion so the group total is at most `groupCap`. The difference is not
 * redistributed; it stays in community_quests. Returns a new Map.
 */
export function capGroups(amounts, evals, groupCap) {
  const out = new Map(amounts);
  const byGroup = new Map();
  for (const e of evals) {
    if (!e.group || !out.has(e.account_id_hex)) continue;
    if (!byGroup.has(e.group)) byGroup.set(e.group, []);
    byGroup.get(e.group).push(e.account_id_hex);
  }
  for (const members of byGroup.values()) {
    const total = members.reduce((s, a) => s + out.get(a), 0n);
    if (total <= groupCap) continue;
    for (const a of members) out.set(a, (out.get(a) * groupCap) / total);
  }
  return out;
}

/** Immediate and vested parts of an amount (base units). */
export function splitVesting(amount, vesting = REWARDS_RULES.vesting) {
  const vested = (amount * BigInt(vesting.vested_bps)) / 10000n;
  return { immediate: amount - vested, vested };
}

export const boingToBase = (s) => {
  const [i, f = ''] = String(s).split('.');
  return BigInt(i) * BASE_UNITS_PER_BOING + BigInt((f + '0'.repeat(18)).slice(0, 18) || '0');
};

export function formatBoing(base) {
  const b = BigInt(base);
  const i = b / BASE_UNITS_PER_BOING;
  const f = (b % BASE_UNITS_PER_BOING).toString().padStart(18, '0').replace(/0+$/, '').slice(0, 4);
  return f ? `${i}.${f}` : `${i}`;
}

const ISO_DATE = /^\d{4}-\d{2}-\d{2}$/;
const ISO_WEEK = /^\d{4}-W(0[1-9]|[1-4]\d|5[0-3])$/;

/** Monday 00:00 UTC that starts ISO week `2026-W51`. */
export function isoWeekStartMs(week) {
  const [y, w] = String(week).split('-W').map(Number);
  const jan4 = Date.UTC(y, 0, 4);
  const jan4Day = new Date(jan4).getUTCDay() || 7;
  return jan4 - (jan4Day - 1) * 86400000 + (w - 1) * 7 * 86400000;
}

/**
 * Problems with a rules file, as plain sentences; empty when it is consistent. A live file must also name the
 * activity cutoff, the publish date and the snapshot week of every round that is not still planned.
 */
export function validateRules(rules, tracks = PASSPORT_RULES.tracks.map((t) => t.id)) {
  const p = [];
  const live = rules.live === true;
  if (live !== (rules.status === 'live')) p.push('live and status disagree: live must be true exactly when status is "live"');
  if (live && /draft/.test(String(rules.rules_version))) p.push('a live rules_version must not say draft');
  if (!/^\d+\.\d+\.\d+(-[a-z0-9.]+)?$/.test(String(rules.rules_version))) p.push('rules_version must look like 2.0.0');
  if (rules.changelog?.[0]?.version !== rules.rules_version) p.push('the first changelog entry must be the current rules_version');

  const v = rules.vesting || {};
  if (v.immediate_bps + v.vested_bps !== 10000) p.push('vesting immediate_bps + vested_bps must be 10000');
  if (v.vested_bps > 0 && !(v.period_count >= 1 && v.period_secs > 0)) p.push('vested BOING needs period_count >= 1 and period_secs > 0');

  const al = rules.allocation || {};
  for (const t of tracks) {
    const w = al.weights?.[t];
    if (!w) { p.push(`no weights for track ${t}`); continue; }
    const ws = ['bronze', 'silver', 'gold'].map((tier) => w[tier]);
    if (!ws.every((x) => Number.isInteger(x) && x > 0)) p.push(`${t} weights must be whole numbers above 0`);
    else if (!(ws[0] < ws[1] && ws[1] < ws[2])) p.push(`${t} weights must rise from bronze to silver to gold`);
  }
  if (!(al.max_group_share_bps > 0 && al.max_group_share_bps <= 10000)) p.push('max_group_share_bps must be 1..10000');
  if (al.max_bronze_only_share_bps != null && !(al.max_bronze_only_share_bps > 0 && al.max_bronze_only_share_bps <= 10000)) {
    p.push('max_bronze_only_share_bps must be 1..10000');
  }
  const mg = rules.eligibility?.min_guild_member_days;
  if (mg != null && !(Number.isInteger(mg) && mg >= 0)) p.push('min_guild_member_days must be a whole number of days');
  let cap = null;
  try { cap = boingToBase(al.per_account_cap_boing); } catch { p.push('per_account_cap_boing must be a number'); }

  const ids = new Set();
  for (const r of rules.rounds || []) {
    if (ids.has(r.id)) p.push(`round ${r.id} is listed twice`);
    ids.add(r.id);
    let budget = null;
    try { budget = boingToBase(r.budget_boing); } catch { p.push(`round ${r.id}: budget_boing must be a number`); }
    if (budget != null && cap != null && cap > budget) p.push(`round ${r.id}: the per-account cap is larger than the budget`);
    if (r.snapshot_week != null && !ISO_WEEK.test(r.snapshot_week)) p.push(`round ${r.id}: snapshot_week must look like 2026-W51`);
    if (live && r.status !== 'planned' && !r.snapshot_week) p.push(`round ${r.id}: a live round needs snapshot_week`);
    if (rules.activity_cutoff && r.snapshot_week && ISO_WEEK.test(r.snapshot_week) && ISO_DATE.test(rules.activity_cutoff)
      && isoWeekStartMs(r.snapshot_week) < Date.parse(`${rules.activity_cutoff}T00:00:00Z`) && r.id === rules.rounds[0].id) {
      p.push(`round ${r.id}: the snapshot week starts before the activity cutoff, so it would miss activity that counts`);
    }
  }
  if (!ids.size) p.push('no rounds');

  if (rules.activity_cutoff != null && !ISO_DATE.test(rules.activity_cutoff)) p.push('activity_cutoff must be YYYY-MM-DD');
  if (rules.published != null && !ISO_DATE.test(rules.published)) p.push('published must be YYYY-MM-DD');
  if (live && !rules.activity_cutoff) p.push('live rules need activity_cutoff');
  if (live && !rules.published) p.push('live rules need a published date');
  if (rules.payout_chain_id !== 6914) p.push('payout_chain_id must be 6914 (mainnet)');
  for (const d of rules.distribution?.distributor_accounts_hex || []) {
    if (!/^0x[0-9a-f]{64}$/.test(d)) p.push(`distributor ${d} must be 0x + 64 lowercase hex`);
  }
  return p;
}
