/**
 * POST /api/discord/interactions
 * Discord "Interactions Endpoint URL" for Boing Bot slash commands (/passport, /leaderboard, /network, /link, /rewards).
 * Every request is verified with DISCORD_PUBLIC_KEY; unsigned or badly signed requests get 401 (Discord tests this).
 * Read-only: looks up public Passport data in D1. Linked accounts are found by the caller's Discord id.
 */
import {
  T, R, COMMANDS, message, linkPrompt, passportEmbed, leaderboardEmbed, networkEmbed, rewardsEmbed, verifyDiscordRequest,
} from './_lib/bot.js';
import { rewardsForAccount } from '../rewards/check.js';
import { REWARDS_RULES } from '../portal/_lib/rewardsRules.js';
import { PASSPORT_RULES, isTrackId } from '../portal/_lib/quests.js';
import { nextTierProgress } from '../portal/_lib/passportScore.js';

const SITE = (env) => env.PUBLIC_SITE_URL || 'https://boing.network';
const PUBLIC_RPC = 'https://testnet-rpc.boing.network/';
// Fetch through the host's internal RPC when set (TESTNET_RPC_URL); always show members the public URL.
const RPC = (env) => env.BOT_RPC_URL || env.TESTNET_RPC_URL || PUBLIC_RPC;
const KNOWN = new Set(COMMANDS.map((c) => c.name));

const json = (obj, status = 200) => Response.json(obj, { status });

async function passport(env, it) {
  const site = SITE(env);
  const opts = Object.fromEntries((it.data.options || []).map((o) => [o.name, o.value]));
  const callerId = it.member?.user?.id || it.user?.id;
  const targetId = opts.member || callerId;
  const self = targetId === callerId;
  const link = await env.DB.prepare('SELECT account_id_hex FROM discord_links WHERE discord_id = ?').bind(targetId).first();
  if (!link) return linkPrompt(site, { self, memberId: targetId });
  const account = link.account_id_hex;
  const [tiers, badges] = await env.DB.batch([
    env.DB.prepare('SELECT track, tier, score, badge_count, updated_at FROM passport_tiers WHERE account_id_hex = ? ORDER BY track').bind(account),
    env.DB.prepare('SELECT badge_id, track FROM passport_badges WHERE account_id_hex = ? ORDER BY earned_at').bind(account),
  ]);
  const byId = Object.fromEntries(PASSPORT_RULES.badges.map((b) => [b.id, b]));
  const badgeObjs = (badges.results || []).map((b) => ({ id: b.badge_id, track: b.track, points: byId[b.badge_id]?.points || 0 }));
  const tierRows = tiers.results || [];
  const progress = Object.fromEntries(tierRows.map((t) => [t.track, nextTierProgress(t.track, badgeObjs, t.tier)]));
  const updatedAt = tierRows.map((t) => t.updated_at).filter(Boolean).sort().pop();
  const res = passportEmbed({
    site, accountHex: account, memberId: self ? null : targetId, tiers: tierRows, progress,
    badgeNames: badgeObjs.map((b) => byId[b.id]?.name || b.id), showAccount: self, updatedAt,
  });
  if (opts.private) res.data.flags = 64;
  return res;
}

async function leaderboard(env, it) {
  const opt = (it.data.options || []).find((o) => o.name === 'track');
  const track = opt && isTrackId(opt.value) ? opt.value : 'user';
  const [rows, counts] = await env.DB.batch([
    env.DB.prepare(`SELECT account_id_hex, tier, score FROM passport_tiers WHERE track = ?
      ORDER BY tier_rank DESC, score DESC, updated_at ASC LIMIT 10`).bind(track),
    env.DB.prepare('SELECT tier, COUNT(*) AS n FROM passport_tiers WHERE track = ? GROUP BY tier').bind(track),
  ]);
  return leaderboardEmbed({
    site: SITE(env), track, entries: rows.results || [],
    counts: Object.fromEntries((counts.results || []).map((c) => [c.tier, c.n])),
  });
}

async function rewards(env, it) {
  const callerId = it.member?.user?.id || it.user?.id;
  const link = await env.DB.prepare('SELECT account_id_hex FROM discord_links WHERE discord_id = ?').bind(callerId).first();
  if (!link) return linkPrompt(SITE(env));
  const account = String(link.account_id_hex).toLowerCase();
  let rounds = [];
  try { rounds = await rewardsForAccount(env.DB, account); } catch (_) { /* tables not migrated yet */ }
  return rewardsEmbed({ site: SITE(env), accountHex: account, rules: REWARDS_RULES, rounds });
}

async function network(env) {
  let info = null;
  try {
    const res = await fetch(RPC(env), {
      method: 'POST', headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'boing_getNetworkInfo', params: [] }),
      signal: AbortSignal.timeout(2000), // Discord needs a reply within 3 s
    });
    if (res.ok) info = (await res.json()).result || null;
  } catch (_) {}
  return networkEmbed({ site: SITE(env), info, rpcUrl: PUBLIC_RPC });
}

export async function onRequestPost({ env, request }) {
  if (!env.DISCORD_PUBLIC_KEY) return json({ error: 'not configured' }, 503);
  const body = await request.text();
  const ok = verifyDiscordRequest(
    env.DISCORD_PUBLIC_KEY, request.headers.get('x-signature-ed25519'), request.headers.get('x-signature-timestamp'), body,
  );
  if (!ok) return json({ error: 'invalid request signature' }, 401);
  let it;
  try { it = JSON.parse(body); } catch { return json({ error: 'bad json' }, 400); }

  if (it.type === T.PING) return json({ type: R.PONG });
  if (it.type !== T.COMMAND || !KNOWN.has(it.data?.name)) return json(message({ content: 'Unknown command.' }, { ephemeral: true }));
  try {
    switch (it.data.name) {
      case 'link': return json(linkPrompt(SITE(env)));
      case 'network': return json(await network(env));
      case 'passport':
        if (!env.DB) break;
        return json(await passport(env, it));
      case 'leaderboard':
        if (!env.DB) break;
        return json(await leaderboard(env, it));
      case 'rewards':
        if (!env.DB) break;
        return json(await rewards(env, it));
    }
  } catch (_) {}
  return json(message({ content: 'Something went wrong on our side. Please try again in a minute.' }, { ephemeral: true }));
}
