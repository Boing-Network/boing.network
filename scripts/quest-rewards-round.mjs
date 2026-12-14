#!/usr/bin/env node
/**
 * Quest Rewards payout rounds (docs/QUEST-REWARDS.md). Runs on the server that holds the site database
 * (the boing.network D1 database, now a local SQLite file). Needs Node 22.5+ (node:sqlite) and a built
 * boing-sdk (`npm run build --prefix boing-sdk`).
 *
 *   node scripts/quest-rewards-round.mjs <command> --db <site.sqlite> --round r1 [options]
 *
 * Commands (run in this order):
 *   prepare   Freeze a Passport snapshot into a draft round: eligibility, holds and amounts.
 *             [--week 2026-W50] (default: the rules round's snapshot_week, else the latest snapshot) [--budget 6000000] (BOING; default: rules round budget)
 *   review    Print held accounts, Gold accounts and the 100 largest payouts as CSV for manual review.
 *   set       --account 0x… --status eligible|held|excluded [--note "why"]   (draft or published rounds only)
 *   publish   Lock the list: items Merkle root, appeal window, JSON export (--out file.json).
 *   pay       Send the round from the distributor key (BOING_DISTRIBUTOR_SECRET_HEX). Dry run unless --execute.
 *             --rpc <url>. Refuses before the appeal window ends, on the wrong chain id, or with too little balance;
 *             on mainnet also unless the rules are live and list the distributor.
 *   reconcile Check every submitted tx's receipt, record schedule ids, resubmit stored bytes that were dropped.
 *   status    Round summary.
 *
 * Amounts are base units (18 decimals) stored as decimal strings. Nothing here touches the community_quests
 * key: custodians fund the distributor with exactly the round total (shown by `publish`).
 */
import { DatabaseSync } from 'node:sqlite';
import { writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  evaluateEligibility, allocateRound, capGroups, splitVesting, boingToBase, formatBoing,
} from '../website/functions/api/portal/_lib/rewards.js';
import { REWARDS_RULES } from '../website/functions/api/portal/_lib/rewardsRules.js';
import { merkleRoot, snapshotLeaf } from '../website/functions/api/portal/_lib/passportScore.js';

const BATCH_MAX = 16;
const lc = (s) => String(s || '').toLowerCase();
const nowIso = () => new Date().toISOString();
const sha256 = (s) => createHash('sha256').update(s).digest('hex');

function parseArgs(argv) {
  const [cmd, ...rest] = argv;
  const o = { cmd };
  for (let i = 0; i < rest.length; i++) {
    const k = rest[i];
    if (!k.startsWith('--')) continue;
    const key = k.slice(2);
    const v = rest[i + 1];
    if (v === undefined || v.startsWith('--')) o[key] = true;
    else { o[key] = v; i++; }
  }
  return o;
}

function die(msg, code = 2) {
  console.error(`quest-rewards: ${msg}`);
  process.exit(code);
}

export function itemLeaf(it) {
  return sha256(`${lc(it.account_id_hex)}|${it.amount_base}|${it.immediate_base}|${it.vested_base}`);
}

/** Schedule id from a VestingCreate receipt (`return_data` = u64 LE). */
export function scheduleIdFromReturnData(hex) {
  const h = String(hex || '').replace(/^0x/, '');
  if (h.length < 16) return null;
  return Buffer.from(h.slice(0, 16), 'hex').readBigUInt64LE(0).toString();
}

function loadRound(db, id) {
  const r = db.prepare('SELECT * FROM payout_rounds WHERE id = ?').get(id);
  if (!r) die(`round ${id} not found (run prepare first)`);
  return r;
}

function cmdPrepare(db, a) {
  const roundId = a.round;
  const existing = db.prepare('SELECT status FROM payout_rounds WHERE id = ?').get(roundId);
  if (existing && existing.status !== 'draft') die(`round ${roundId} is ${existing.status}; only a draft can be re-prepared`);
  const ruleRound = (REWARDS_RULES.rounds || []).find((r) => r.id === roundId);
  const budgetBoing = a.budget || ruleRound?.budget_boing;
  if (!budgetBoing) die('no budget: pass --budget or add the round to rewards-rules-v1.json');
  // Default to the snapshot week the published rules name for this round, else the latest snapshot.
  const week = a.week || ruleRound?.snapshot_week;
  const snap = week
    ? db.prepare('SELECT * FROM passport_snapshots WHERE week = ?').get(week)
    : db.prepare('SELECT * FROM passport_snapshots ORDER BY week DESC LIMIT 1').get();
  if (!snap) die('snapshot not found');
  const body = JSON.parse(snap.json);
  const entries = body.entries || [];

  const signals = new Map(db.prepare('SELECT * FROM passport_signals').all().map((r) => [lc(r.account_id_hex), r]));
  const funding = new Map(db.prepare('SELECT * FROM passport_funding').all().map((r) => [lc(r.account_id_hex), { ...r, first_funder_is_faucet: !!r.first_funder_is_faucet }]));
  const registered = new Set(db.prepare('SELECT account_id_hex FROM portal_registrations').all().map((r) => lc(r.account_id_hex)));
  const links = db.prepare('SELECT account_id_hex, discord_id, guild_joined_at FROM discord_links ORDER BY linked_at').all();
  const discordOf = new Map(links.map((r) => [lc(r.account_id_hex), r.discord_id]));
  const guildJoinedOf = new Map(links.filter((r) => r.guild_joined_at).map((r) => [lc(r.account_id_hex), r.guild_joined_at]));

  // Account age is measured at the published activity cutoff, else when the snapshot was taken.
  const asOf = REWARDS_RULES.activity_cutoff || snap.created_at;
  const evals = evaluateEligibility({ entries, signals, funding, registered, discordOf, guildJoinedOf, asOf });
  // Held accounts get a provisional amount so a release after review needs no recompute; their share returns to
  // community_quests if they stay held.
  const payable = evals.filter((e) => e.status !== 'ineligible');
  const budgetBase = boingToBase(budgetBoing);
  // Bronze-only accounts share at most max_bronze_only_share_bps of the budget.
  const bronzeBps = REWARDS_RULES.allocation.max_bronze_only_share_bps;
  const bronzeLimit = bronzeBps == null ? null : (budgetBase * BigInt(bronzeBps)) / 10000n;
  const allocated = allocateRound(payable, budgetBase, boingToBase(REWARDS_RULES.allocation.per_account_cap_boing), bronzeLimit);
  // A linked group gets at most max_group_share_bps of the budget even if review releases it.
  const groupBps = BigInt(REWARDS_RULES.allocation.max_group_share_bps ?? 10000);
  const amounts = capGroups(allocated, payable, (budgetBase * groupBps) / 10000n);
  const now = nowIso();
  let total = 0n;
  db.exec('BEGIN');
  try {
    db.prepare('DELETE FROM payout_items WHERE round_id = ?').run(roundId);
    const ins = db.prepare(`INSERT INTO payout_items (round_id, account_id_hex, tiers, weight, amount_base, immediate_base, vested_base, status, reasons, updated_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
    for (const e of evals) {
      const amt = amounts.get(e.account_id_hex) || 0n;
      const { immediate, vested } = splitVesting(amt);
      if (e.status === 'eligible') total += amt;
      ins.run(roundId, e.account_id_hex, JSON.stringify(e.tiers), e.weight, amt.toString(), immediate.toString(), vested.toString(), e.status, JSON.stringify(e.reasons), now);
    }
    db.prepare(`INSERT INTO payout_rounds (id, rules_version, snapshot_week, snapshot_root, budget_base, total_base, eligible, held, status, created_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'draft', ?)
      ON CONFLICT(id) DO UPDATE SET rules_version=excluded.rules_version, snapshot_week=excluded.snapshot_week, snapshot_root=excluded.snapshot_root,
        budget_base=excluded.budget_base, total_base=excluded.total_base, eligible=excluded.eligible, held=excluded.held, created_at=excluded.created_at`)
      .run(roundId, REWARDS_RULES.rules_version, snap.week, snap.merkle_root, boingToBase(budgetBoing).toString(), total.toString(),
        evals.filter((e) => e.status === 'eligible').length, evals.filter((e) => e.status === 'held').length, now);
    db.exec('COMMIT');
  } catch (e) {
    db.exec('ROLLBACK');
    throw e;
  }
  const count = (s) => evals.filter((e) => e.status === s).length;
  console.log(JSON.stringify({
    round: roundId, snapshot_week: snap.week, snapshot_root: snap.merkle_root, accounts: evals.length,
    eligible: count('eligible'), held: count('held'), ineligible: count('ineligible'),
    budget_boing: budgetBoing, eligible_total_boing: formatBoing(total),
  }, null, 2));
}

async function verifySnapshotRoot(db, roundId) {
  const r = loadRound(db, roundId);
  const snap = db.prepare('SELECT json, merkle_root FROM passport_snapshots WHERE week = ?').get(r.snapshot_week);
  const leaves = [];
  for (const e of JSON.parse(snap.json).entries || []) leaves.push(await snapshotLeaf(e));
  const root = await merkleRoot(leaves);
  if (root !== snap.merkle_root) die(`snapshot ${r.snapshot_week} root mismatch: stored ${snap.merkle_root}, recomputed ${root}`, 1);
}

function cmdReview(db, a) {
  loadRound(db, a.round);
  const rows = db.prepare("SELECT * FROM payout_items WHERE round_id = ? AND status IN ('eligible','held') ORDER BY CAST(amount_base AS REAL) DESC").all(a.round);
  const pick = new Set();
  rows.forEach((r, i) => {
    if (r.status === 'held' || r.tiers.includes('gold') || i < 100) pick.add(r.account_id_hex);
  });
  console.log('account_id_hex,status,tiers,amount_boing,reasons');
  for (const r of rows.filter((x) => pick.has(x.account_id_hex))) {
    console.log([r.account_id_hex, r.status, Object.entries(JSON.parse(r.tiers)).map(([t, v]) => `${t}:${v}`).join(' '),
      formatBoing(r.amount_base), JSON.parse(r.reasons).join(' ')].join(','));
  }
}

function recomputeTotals(db, roundId) {
  const rows = db.prepare('SELECT status, amount_base FROM payout_items WHERE round_id = ?').all(roundId);
  const total = rows.filter((r) => r.status === 'eligible').reduce((s, r) => s + BigInt(r.amount_base), 0n);
  db.prepare('UPDATE payout_rounds SET total_base = ?, eligible = ?, held = ? WHERE id = ?')
    .run(total.toString(), rows.filter((r) => r.status === 'eligible').length, rows.filter((r) => r.status === 'held').length, roundId);
  return total;
}

function cmdSet(db, a) {
  const r = loadRound(db, a.round);
  if (!['draft', 'published'].includes(r.status)) die(`round is ${r.status}`);
  if (!['eligible', 'held', 'excluded'].includes(a.status)) die('--status must be eligible, held or excluded');
  const acct = lc(a.account);
  const it = db.prepare('SELECT * FROM payout_items WHERE round_id = ? AND account_id_hex = ?').get(a.round, acct);
  if (!it) die('account not in this round');
  if (it.status === 'ineligible' && a.status === 'eligible') die('ineligible accounts have no amount; fix the data and re-prepare');
  db.prepare('UPDATE payout_items SET status = ?, review_note = ?, updated_at = ? WHERE round_id = ? AND account_id_hex = ?')
    .run(a.status, a.note || null, nowIso(), a.round, acct);
  if (r.status === 'published') db.prepare('UPDATE payout_rounds SET items_root = NULL WHERE id = ?').run(a.round);
  console.log(`${acct} -> ${a.status}; eligible total ${formatBoing(recomputeTotals(db, a.round))} BOING`);
}

async function cmdPublish(db, a) {
  const r = loadRound(db, a.round);
  if (!['draft', 'published'].includes(r.status)) die(`round is ${r.status}`);
  await verifySnapshotRoot(db, a.round);
  const total = recomputeTotals(db, a.round);
  const items = db.prepare("SELECT * FROM payout_items WHERE round_id = ? AND status IN ('eligible','held') ORDER BY account_id_hex").all(a.round);
  const root = await merkleRoot(items.map(itemLeaf));
  const roundRule = (REWARDS_RULES.rounds || []).find((x) => x.id === a.round);
  const appealUntil = r.appeal_until || new Date(Date.now() + (roundRule?.appeal_days ?? 14) * 86400000).toISOString();
  db.prepare("UPDATE payout_rounds SET status = 'published', items_root = ?, appeal_until = ?, published_at = COALESCE(published_at, ?) WHERE id = ?")
    .run(root, appealUntil, nowIso(), a.round);
  const out = {
    round: a.round, rules_version: r.rules_version, snapshot_week: r.snapshot_week, snapshot_root: r.snapshot_root,
    items_root: root, leaf: 'sha256(account_id_hex|amount_base|immediate_base|vested_base)', appeal_until: appealUntil,
    total_eligible_base: total.toString(), total_eligible_boing: formatBoing(total),
    items: items.map((i) => ({ account_id_hex: i.account_id_hex, status: i.status, tiers: JSON.parse(i.tiers), amount_base: i.amount_base, immediate_base: i.immediate_base, vested_base: i.vested_base })),
  };
  if (a.out) writeFileSync(a.out, JSON.stringify(out, null, 2));
  console.log(JSON.stringify({ ...out, items: `${items.length} items${a.out ? ` -> ${a.out}` : ''}` }, null, 2));
  console.log(`Fund the distributor with ${formatBoing(total)} BOING plus fees (about 0.01 BOING per tx).`);
}

async function loadSdk() {
  try {
    return await import('../boing-sdk/dist/index.js');
  } catch {
    die('boing-sdk is not built: run `npm run build --prefix boing-sdk`');
  }
}

function hexToBytes(h) {
  const s = String(h || '').trim().replace(/^0x/, '');
  if (!/^[0-9a-fA-F]{64}$/.test(s)) die('BOING_DISTRIBUTOR_SECRET_HEX must be 32 bytes hex');
  return Uint8Array.from(Buffer.from(s, 'hex'));
}

async function cmdPay(db, a) {
  const r = loadRound(db, a.round);
  if (r.status === 'paid') {
    console.log('Round already paid.');
    return;
  }
  if (!['published', 'paying'].includes(r.status)) die(`round is ${r.status}; publish it first`);
  if (!r.items_root) die('items changed since publish: run publish again');
  if (!a['skip-appeal-window'] && r.appeal_until && Date.now() < Date.parse(r.appeal_until)) die(`appeal window open until ${r.appeal_until}`);
  if (!a.rpc) die('--rpc <url> is required');
  const sdk = await loadSdk();
  const client = sdk.createClient(a.rpc);
  const info = await client.getNetworkInfo();
  const want = Number(a['chain-id'] || REWARDS_RULES.payout_chain_id);
  if (Number(info.chain_id) !== want) die(`RPC chain id ${info.chain_id}, expected ${want} (use --chain-id only for a test chain)`);
  const execute = !!a.execute;
  const secret = process.env.BOING_DISTRIBUTOR_SECRET_HEX ? hexToBytes(process.env.BOING_DISTRIBUTOR_SECRET_HEX) : null;
  if (execute && !secret) die('BOING_DISTRIBUTOR_SECRET_HEX is not set');
  const distributor = secret ? await sdk.senderHexFromSecretKey(secret) : a.distributor;
  // On mainnet, real BOING moves only under live rules and from a distributor recorded in them
  // (scripts/quest-rewards-rules.mjs add-distributor). A test chain (--chain-id) skips both checks.
  if (execute && want === REWARDS_RULES.payout_chain_id) {
    if (!REWARDS_RULES.live) die(`rules ${REWARDS_RULES.rules_version} are not live: publish them before paying on mainnet`);
    if (!(REWARDS_RULES.distribution?.distributor_accounts_hex || []).includes(lc(distributor))) {
      die(`distributor ${distributor} is not in distribution.distributor_accounts_hex: add it with scripts/quest-rewards-rules.mjs add-distributor`);
    }
  }

  const stuck = db.prepare("SELECT COUNT(*) AS n FROM payout_items WHERE round_id = ? AND (immediate_status = 'submitted' OR vesting_status = 'submitted')").get(a.round).n;
  if (stuck) die(`${stuck} items have submitted txs without a receipt: run reconcile first`);

  const items = db.prepare("SELECT * FROM payout_items WHERE round_id = ? AND status = 'eligible' ORDER BY account_id_hex").all(a.round);
  const needImmediate = items.filter((i) => BigInt(i.immediate_base) > 0n && i.immediate_status !== 'paid');
  const needVesting = items.filter((i) => BigInt(i.vested_base) > 0n && i.vesting_status !== 'paid');
  const owed = needImmediate.reduce((s, i) => s + BigInt(i.immediate_base), 0n) + needVesting.reduce((s, i) => s + BigInt(i.vested_base), 0n);
  const batches = [];
  for (let i = 0; i < needImmediate.length; i += BATCH_MAX) batches.push(needImmediate.slice(i, i + BATCH_MAX));
  const txCount = batches.length + needVesting.length;
  let balance = null;
  if (distributor) balance = BigInt((await client.getAccount(distributor)).balance);
  const plan = {
    round: a.round, chain_id: info.chain_id, distributor: distributor || '(set BOING_DISTRIBUTOR_SECRET_HEX or --distributor)',
    owed_boing: formatBoing(owed), balance_boing: balance == null ? null : formatBoing(balance),
    batch_txs: batches.length, vesting_txs: needVesting.length, accounts: items.length, execute,
  };
  console.log(JSON.stringify(plan, null, 2));
  if (balance != null && balance < owed) die(`distributor holds ${formatBoing(balance)} BOING, needs ${formatBoing(owed)} plus fees`, 1);
  if (!execute) {
    console.log('Dry run: nothing sent. Add --execute to send.');
    return;
  }
  if (txCount === 0) {
    console.log('Nothing left to send.');
    return;
  }

  db.prepare("UPDATE payout_rounds SET status = 'paying', distributor_hex = ? WHERE id = ?").run(lc(distributor), a.round);
  const vest = REWARDS_RULES.vesting;
  const firstUnlock = BigInt(Math.floor(Date.now() / 1000) + vest.first_unlock_after_secs);
  const markSigned = (ids, col, txHash, signedHex) => {
    const st = db.prepare(`UPDATE payout_items SET ${col}_tx_hash = ?, ${col}_status = 'submitted', ${col}_signed_hex = ?, updated_at = ? WHERE round_id = ? AND account_id_hex = ?`);
    for (const id of ids) st.run(txHash, signedHex, nowIso(), a.round, id);
  };
  const queue = sdk.createPayoutQueue({
    client,
    secretKey32: secret,
    onSigned: ({ id, tx_hash, signedHex }) => {
      const [kind, ...accts] = String(id).split(':');
      markSigned(accts, kind === 'vest' ? 'vesting' : 'immediate', tx_hash, signedHex);
    },
  });
  const jobs = [];
  for (const b of batches) {
    const id = `batch:${b.map((i) => i.account_id_hex).join(':')}`;
    jobs.push(queue.batch(b.map((i) => ({ kind: 'transfer', toHex: i.account_id_hex, amount: BigInt(i.immediate_base) })), { id })
      .catch((e) => ({ error: e.message, id })));
  }
  for (const i of needVesting) {
    jobs.push(queue.vestingCreate({
      beneficiaryHex: i.account_id_hex, amount: BigInt(i.vested_base), firstUnlockTime: firstUnlock,
      periodSecs: BigInt(vest.period_secs), periodCount: vest.period_count,
    }, { id: `vest:${i.account_id_hex}` }).catch((e) => ({ error: e.message, id: `vest:${i.account_id_hex}` })));
  }
  const res = await Promise.all(jobs);
  const failed = res.filter((x) => x.error);
  for (const f of failed) console.error(`failed ${f.id.slice(0, 80)}: ${f.error}`);
  console.log(`submitted ${res.length - failed.length}/${res.length} txs; run reconcile after a few blocks`);
  if (failed.length) process.exitCode = 1;
}

async function cmdReconcile(db, a) {
  const r = loadRound(db, a.round);
  if (!a.rpc) die('--rpc <url> is required');
  const sdk = await loadSdk();
  const client = sdk.createClient(a.rpc);
  const rows = db.prepare("SELECT * FROM payout_items WHERE round_id = ? AND (immediate_status = 'submitted' OR vesting_status = 'submitted')").all(a.round);
  const byTx = new Map();
  for (const it of rows) {
    if (it.immediate_status === 'submitted') byTx.set(it.immediate_tx_hash, { col: 'immediate', signed: it.immediate_signed_hex });
    if (it.vesting_status === 'submitted') byTx.set(it.vesting_tx_hash, { col: 'vesting', signed: it.vesting_signed_hex });
  }
  let paid = 0; let failed = 0; let resent = 0;
  for (const [txHash, { col, signed }] of byTx) {
    const rc = await client.getTransactionReceipt(txHash);
    if (!rc) {
      if (a.resubmit && signed) {
        await sdk.submitSignedTransactionIdempotent(client, signed).catch((e) => console.error(`resubmit ${txHash}: ${e.message}`));
        resent++;
      }
      continue;
    }
    const status = rc.success ? 'paid' : 'failed';
    const sched = col === 'vesting' && rc.success ? scheduleIdFromReturnData(rc.return_data) : null;
    const upd = col === 'vesting'
      ? db.prepare(`UPDATE payout_items SET vesting_status = ?, vesting_schedule_id = ?, updated_at = ? WHERE round_id = ? AND vesting_tx_hash = ?`)
        .run(status, sched, nowIso(), a.round, txHash)
      : db.prepare(`UPDATE payout_items SET immediate_status = ?, updated_at = ? WHERE round_id = ? AND immediate_tx_hash = ?`)
        .run(status, nowIso(), a.round, txHash);
    if (rc.success) paid += Number(upd.changes); else failed += Number(upd.changes);
  }
  // An item is paid when every part it owes is paid.
  db.prepare(`UPDATE payout_items SET status = 'paid', immediate_signed_hex = NULL, vesting_signed_hex = NULL, updated_at = ? WHERE round_id = ? AND status = 'eligible'
    AND (immediate_status = 'paid' OR immediate_base = '0') AND (vesting_status = 'paid' OR vested_base = '0')`).run(nowIso(), a.round);
  // Failed txs can be retried by `pay`: clear their hashes.
  db.prepare("UPDATE payout_items SET immediate_status = NULL, immediate_tx_hash = NULL WHERE round_id = ? AND immediate_status = 'failed'").run(a.round);
  db.prepare("UPDATE payout_items SET vesting_status = NULL, vesting_tx_hash = NULL WHERE round_id = ? AND vesting_status = 'failed'").run(a.round);
  const left = db.prepare("SELECT COUNT(*) AS n FROM payout_items WHERE round_id = ? AND status = 'eligible'").get(a.round).n;
  if (left === 0 && r.status === 'paying') db.prepare("UPDATE payout_rounds SET status = 'paid', paid_at = ? WHERE id = ?").run(nowIso(), a.round);
  console.log(JSON.stringify({ round: a.round, item_parts_paid: paid, item_parts_failed: failed, resubmitted: resent, still_unpaid: left }, null, 2));
  if (left && !a.resubmit) console.log('Unpaid items remain: run pay again (failed parts) or reconcile --resubmit (dropped txs).');
}

function cmdStatus(db, a) {
  const r = loadRound(db, a.round);
  const counts = db.prepare('SELECT status, COUNT(*) AS n FROM payout_items WHERE round_id = ? GROUP BY status').all(a.round);
  console.log(JSON.stringify({ ...r, budget_boing: formatBoing(r.budget_base), total_boing: formatBoing(r.total_base), items: Object.fromEntries(counts.map((c) => [c.status, c.n])) }, null, 2));
}

async function main() {
  const a = parseArgs(process.argv.slice(2));
  if (!a.cmd || a.cmd === 'help' || a.help) {
    console.log('usage: quest-rewards-round.mjs <prepare|review|set|publish|pay|reconcile|status> --db <site.sqlite> --round <id> [...]');
    return;
  }
  if (!a.db) die('--db <path to the site SQLite database> is required');
  if (!a.round) die('--round <id> is required');
  const db = new DatabaseSync(a.db);
  const cmds = { prepare: cmdPrepare, review: cmdReview, set: cmdSet, publish: cmdPublish, pay: cmdPay, reconcile: cmdReconcile, status: cmdStatus };
  if (!cmds[a.cmd]) die(`unknown command ${a.cmd}`);
  await cmds[a.cmd](db, a);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((e) => die(e.stack || e.message, 1));
}
