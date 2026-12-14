/**
 * GET /api/rewards/check?account_id_hex=0x...
 * Quest Rewards for one account: rules status plus every published round it appears in (amounts, status,
 * tx hashes, vesting schedule id). Draft rounds are never shown. Read-only.
 */
import { isAccountHex, normalizeHex } from '../portal/_lib/hex.js';
import { checkRateLimit, clientIp, rateLimitedResponse } from '../portal/_lib/rateLimit.js';
import { REWARDS_RULES } from '../portal/_lib/rewardsRules.js';
import { formatBoing } from '../portal/_lib/rewards.js';

const PUBLIC_REASONS = new Set(['below_min_tier', 'not_registered', 'no_own_tx', 'few_active_days', 'duplicate_discord', 'funding_unknown', 'relay_account', 'account_too_new', 'no_discord', 'discord_too_new', 'discord_joined_late', 'discord_join_unknown']);

/** Reasons safe to show the account owner. Cluster keys name other accounts, so they become a generic hold. */
export function publicReasons(raw) {
  let list = [];
  try { list = JSON.parse(raw || '[]'); } catch { /* ignore */ }
  const out = [];
  for (const r of list) {
    if (PUBLIC_REASONS.has(r)) out.push(r);
    else if (String(r).startsWith('cluster:')) out.push('funding_review');  // funder:, root:, sweep: and cohort: keys name other accounts
  }
  return [...new Set(out)];
}

export function rowToPublic(r) {
  const paid = r.status === 'paid';
  return {
    round: r.round_id,
    round_status: r.round_status,
    appeal_until: r.appeal_until,
    status: r.status,
    reasons: publicReasons(r.reasons),
    tiers: JSON.parse(r.tiers || '{}'),
    amount_boing: formatBoing(r.amount_base),
    immediate_boing: formatBoing(r.immediate_base),
    vested_boing: formatBoing(r.vested_base),
    immediate_tx_hash: r.immediate_status === 'paid' || paid ? r.immediate_tx_hash : null,
    vesting_tx_hash: r.vesting_status === 'paid' || paid ? r.vesting_tx_hash : null,
    vesting_schedule_id: r.vesting_schedule_id || null,
    vesting_url: r.vesting_schedule_id ? `https://boing.finance/vesting?id=${encodeURIComponent(r.vesting_schedule_id)}` : null,
  };
}

export async function rewardsForAccount(db, account) {
  const { results } = await db.prepare(
    `SELECT i.*, r.status AS round_status, r.appeal_until FROM payout_items i JOIN payout_rounds r ON r.id = i.round_id
     WHERE i.account_id_hex = ? AND r.status != 'draft' ORDER BY r.created_at DESC`,
  ).bind(account).all();
  return (results || []).map(rowToPublic);
}

export async function onRequestGet(context) {
  const { env, request } = context;
  const url = new URL(request.url);
  const account = normalizeHex(url.searchParams.get('account_id_hex') || '').toLowerCase();
  if (!isAccountHex(account)) {
    return Response.json({ ok: false, message: 'Missing or invalid account_id_hex' }, { status: 400 });
  }
  const rules = { rules_version: REWARDS_RULES.rules_version, status: REWARDS_RULES.status, live: REWARDS_RULES.live };
  if (!env.DB) return Response.json({ ok: true, ...rules, rounds: [] });
  const rl = await checkRateLimit(env.DB, `rewards_check:${clientIp(request)}`, 20, 60);
  if (!rl.ok) return rateLimitedResponse(rl.retryAfterSecs);
  try {
    return Response.json({ ok: true, ...rules, account_id_hex: account, rounds: await rewardsForAccount(env.DB, account) },
      { headers: { 'cache-control': 'no-store' } });
  } catch {
    // Tables missing until website/migrations/2026-12-07-quest-rewards.sql is applied.
    return Response.json({ ok: true, ...rules, account_id_hex: account, rounds: [] });
  }
}
