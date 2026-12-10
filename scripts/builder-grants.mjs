#!/usr/bin/env node
/**
 * Builder Grants review and payout bookkeeping (docs/BUILDER-GRANTS.md). Runs on the server that holds the site
 * database (the boing.network D1 database, now a local SQLite file). Needs Node 22.5+ (node:sqlite).
 *
 *   node scripts/builder-grants.mjs <command> --db <site.sqlite> [options]
 *
 * Commands:
 *   list       [--status in_review] Applications as CSV, with review flags.
 *   show       --id N               One application in full (plan, contact, flags, milestones).
 *   decide     --id N --status approved --amount 20000 [--note "why"] [--force]
 *              --id N --status declined|withdrawn [--note "why"]
 *              Approving creates the milestones: "testnet" is approved at once, the others get their deadlines.
 *              Refuses an approval over the per-applicant cap or the year-one budget unless --force.
 *   milestone  --id N --milestone mainnet|usage --approve [--evidence "link or numbers"]
 *              --id N --milestone mainnet|usage --cancel [--note "why"]
 *   pay-plan   --id N --milestone <id>   Print the VestingCreate parameters for an approved milestone.
 *   paid       --id N --milestone <id> --tx 0x… --schedule <id>   Record the mainnet VestingCreate.
 *   overdue    [--execute]           Cancel pending milestones past their deadline (dry run without --execute).
 *   summary                          Committed, paid and remaining BOING.
 *
 * Nothing here holds a key. A community_grants custodian sends each VestingCreate (for example with the create
 * form on boing.finance/vesting) using the parameters from pay-plan, then records it with paid.
 */
import { DatabaseSync } from 'node:sqlite';
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import {
  GRANTS_RULES, APPLICATION_STATUSES, milestonePlan, vestingParams, approvedInLastYear, boingToBase, formatBoing,
} from '../website/functions/api/portal/_lib/grants.js';

const DAY_MS = 86_400_000;
const nowIso = () => new Date().toISOString();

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

class CliError extends Error {}
const die = (msg) => { throw new CliError(msg); };

const csv = (v) => {
  const s = v == null ? '' : String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

function getApp(db, id) {
  const row = db.prepare('SELECT * FROM grant_applications WHERE id = ?').get(Number(id));
  if (!row) die(`no application ${id}`);
  return row;
}

function getMilestone(db, id, milestoneId) {
  const m = db.prepare('SELECT * FROM grant_milestones WHERE application_id = ? AND milestone_id = ?').get(Number(id), String(milestoneId));
  if (!m) die(`application ${id} has no milestone "${milestoneId}"`);
  return m;
}

function flagsOf(row) {
  try { return (JSON.parse(row.checks || '{}').flags || []).map((f) => f.code); } catch { return []; }
}

/** Close the application once no milestone is pending or approved-but-unpaid. */
function settle(db, id) {
  const ms = db.prepare('SELECT status FROM grant_milestones WHERE application_id = ?').all(Number(id));
  if (!ms.length || ms.some((m) => m.status === 'pending' || m.status === 'approved')) return null;
  const status = ms.some((m) => m.status === 'paid') ? 'completed' : 'cancelled';
  db.prepare('UPDATE grant_applications SET status = ?, updated_at = ? WHERE id = ?').run(status, nowIso(), Number(id));
  return status;
}

function committedBase(db) {
  const rows = db.prepare("SELECT approved_base FROM grant_applications WHERE status IN ('approved','completed') AND approved_base IS NOT NULL").all();
  const cancelled = db.prepare(
    `SELECT m.amount_base FROM grant_milestones m JOIN grant_applications a ON a.id = m.application_id
      WHERE m.status = 'cancelled' AND a.status IN ('approved','completed')`,
  ).all();
  return rows.reduce((s, r) => s + BigInt(r.approved_base), 0n) - cancelled.reduce((s, r) => s + BigInt(r.amount_base), 0n);
}

export function run(argv, out = (s) => process.stdout.write(s + '\n')) {
  const o = parseArgs(argv);
  if (!o.cmd || o.cmd === 'help' || o.help) {
    out('usage: node scripts/builder-grants.mjs <list|show|decide|milestone|pay-plan|paid|overdue|summary> --db <site.sqlite> [options]');
    return;
  }
  if (!o.db) die('--db <site.sqlite> is required');
  const db = new DatabaseSync(resolve(o.db));
  try {
    switch (o.cmd) {
      case 'list': {
        const rows = o.status
          ? db.prepare('SELECT * FROM grant_applications WHERE status = ? ORDER BY id').all(String(o.status))
          : db.prepare('SELECT * FROM grant_applications ORDER BY id').all();
        out('id,status,tier,amount_boing,project_name,applicant,contract,repo_url,flags,submitted_at');
        for (const r of rows) {
          out([r.id, r.status, r.tier, formatBoing(r.amount_base), r.project_name, r.applicant_account_hex, r.contract_hex,
            r.repo_url, flagsOf(r).join(' '), r.submitted_at].map(csv).join(','));
        }
        return;
      }
      case 'show': {
        const r = getApp(db, o.id);
        const ms = db.prepare('SELECT * FROM grant_milestones WHERE application_id = ? ORDER BY rowid').all(r.id);
        out(JSON.stringify({
          ...r,
          amount_boing: formatBoing(r.amount_base),
          approved_boing: r.approved_base ? formatBoing(r.approved_base) : null,
          checks: JSON.parse(r.checks || '{}'),
          milestones: ms.map((m) => ({ ...m, amount_boing: formatBoing(m.amount_base) })),
        }, null, 2));
        return;
      }
      case 'decide': {
        const r = getApp(db, o.id);
        const status = String(o.status || '');
        if (!['approved', 'declined', 'withdrawn'].includes(status)) die('--status must be approved, declined or withdrawn');
        if (r.status !== 'in_review') die(`application ${r.id} is ${r.status}, not in_review`);
        const now = new Date();
        const iso = now.toISOString();
        if (status !== 'approved') {
          db.prepare('UPDATE grant_applications SET status = ?, review_note = ?, decided_at = ?, updated_at = ? WHERE id = ?')
            .run(status, o.note ? String(o.note) : null, iso, iso, r.id);
          out(`application ${r.id}: ${status}`);
          return;
        }
        if (!o.amount || !/^\d+$/.test(String(o.amount))) die('--amount <whole BOING> is required to approve');
        const amount = boingToBase(String(o.amount));
        const tier = GRANTS_RULES.tiers.find((t) => t.id === r.tier);
        if (amount > boingToBase(tier.max_boing)) die(`${amount} is over the ${tier.label} tier maximum of ${tier.max_boing} BOING`);
        if (amount < BigInt(GRANTS_RULES.vesting.period_count) * BigInt(GRANTS_RULES.milestones.length)) die('amount too small');
        const all = db.prepare('SELECT applicant_account_hex, status, decided_at, approved_base, amount_base FROM grant_applications').all();
        const prior = approvedInLastYear(all, r.applicant_account_hex, now);
        const applicantCap = boingToBase(GRANTS_RULES.limits.per_applicant_cap_boing);
        if (prior + amount > applicantCap && !o.force) {
          die(`applicant would have ${formatBoing(prior + amount)} BOING approved in 12 months, over the ${GRANTS_RULES.limits.per_applicant_cap_boing} cap (--force to override)`);
        }
        const budget = boingToBase(GRANTS_RULES.budget.year_one_boing);
        const committed = committedBase(db);
        if (committed + amount > budget && !o.force) {
          die(`approving would commit ${formatBoing(committed + amount)} BOING, over the year-one budget of ${GRANTS_RULES.budget.year_one_boing} (--force to override)`);
        }
        db.exec('BEGIN');
        try {
          db.prepare('UPDATE grant_applications SET status = ?, approved_base = ?, review_note = ?, decided_at = ?, updated_at = ? WHERE id = ?')
            .run('approved', amount.toString(), o.note ? String(o.note) : null, iso, iso, r.id);
          const ins = db.prepare(
            'INSERT INTO grant_milestones (application_id, milestone_id, amount_base, status, due_at, approved_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)',
          );
          for (const m of milestonePlan(amount)) {
            const first = m.milestone_id === GRANTS_RULES.milestones[0].id;
            const due = m.deadline_days ? new Date(now.getTime() + m.deadline_days * DAY_MS).toISOString() : null;
            ins.run(r.id, m.milestone_id, m.amount_base, first ? 'approved' : 'pending', due, first ? iso : null, iso);
          }
          db.exec('COMMIT');
        } catch (e) {
          db.exec('ROLLBACK');
          throw e;
        }
        out(`application ${r.id}: approved ${formatBoing(amount)} BOING`);
        for (const m of milestonePlan(amount)) out(`  ${m.milestone_id}: ${formatBoing(m.amount_base)} BOING`);
        return;
      }
      case 'milestone': {
        const r = getApp(db, o.id);
        if (r.status !== 'approved') die(`application ${r.id} is ${r.status}, not approved`);
        const m = getMilestone(db, r.id, o.milestone);
        if (m.status !== 'pending') die(`milestone ${m.milestone_id} is ${m.status}, not pending`);
        const iso = nowIso();
        if (o.approve) {
          if (m.due_at && Date.now() > new Date(m.due_at).getTime() && !o.force) die(`milestone ${m.milestone_id} was due ${m.due_at} (--force to approve anyway)`);
          db.prepare('UPDATE grant_milestones SET status = ?, approved_at = ?, evidence = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?')
            .run('approved', iso, o.evidence ? String(o.evidence) : null, iso, r.id, m.milestone_id);
          out(`application ${r.id} milestone ${m.milestone_id}: approved, ${formatBoing(m.amount_base)} BOING to pay`);
        } else if (o.cancel) {
          db.prepare('UPDATE grant_milestones SET status = ?, evidence = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?')
            .run('cancelled', o.note ? String(o.note) : null, iso, r.id, m.milestone_id);
          const s = settle(db, r.id);
          out(`application ${r.id} milestone ${m.milestone_id}: cancelled${s ? ` (application ${s})` : ''}`);
        } else die('pass --approve or --cancel');
        return;
      }
      case 'pay-plan': {
        const r = getApp(db, o.id);
        const m = getMilestone(db, r.id, o.milestone);
        if (m.status !== 'approved') die(`milestone ${m.milestone_id} is ${m.status}; only approved milestones are paid`);
        const p = vestingParams(r.payout_account_hex, m.amount_base, m.approved_at);
        out(JSON.stringify({
          chain_id: GRANTS_RULES.payout_chain_id,
          from_allocation: GRANTS_RULES.source_allocation,
          payload: 'VestingCreate',
          ...p,
          amount_boing: formatBoing(m.amount_base),
          first_unlock_utc: new Date(p.first_unlock_time * 1000).toISOString(),
        }, null, 2));
        return;
      }
      case 'paid': {
        const r = getApp(db, o.id);
        const m = getMilestone(db, r.id, o.milestone);
        if (m.status !== 'approved') die(`milestone ${m.milestone_id} is ${m.status}, not approved`);
        const tx = String(o.tx || '').toLowerCase();
        if (!/^0x[0-9a-f]{64}$/.test(tx)) die('--tx <0x + 64 hex> is required');
        if (!/^\d+$/.test(String(o.schedule || ''))) die('--schedule <vesting schedule id> is required');
        const iso = nowIso();
        db.prepare(
          'UPDATE grant_milestones SET status = ?, vesting_tx_hash = ?, vesting_schedule_id = ?, paid_at = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?',
        ).run('paid', tx, String(o.schedule), iso, iso, r.id, m.milestone_id);
        const s = settle(db, r.id);
        out(`application ${r.id} milestone ${m.milestone_id}: paid (schedule ${o.schedule})${s ? `, application ${s}` : ''}`);
        return;
      }
      case 'overdue': {
        const rows = db.prepare(
          `SELECT m.application_id, m.milestone_id, m.amount_base, m.due_at FROM grant_milestones m
             JOIN grant_applications a ON a.id = m.application_id
            WHERE a.status = 'approved' AND m.status = 'pending' AND m.due_at IS NOT NULL AND m.due_at < ?`,
        ).all(nowIso());
        for (const m of rows) {
          out(`${o.execute ? 'cancelled' : 'would cancel'}: application ${m.application_id} ${m.milestone_id} (${formatBoing(m.amount_base)} BOING, due ${m.due_at})`);
          if (o.execute) {
            db.prepare("UPDATE grant_milestones SET status = 'cancelled', evidence = 'missed deadline', updated_at = ? WHERE application_id = ? AND milestone_id = ?")
              .run(nowIso(), m.application_id, m.milestone_id);
            settle(db, m.application_id);
          }
        }
        if (!rows.length) out('nothing overdue');
        return;
      }
      case 'summary': {
        const by = db.prepare('SELECT status, COUNT(*) AS n FROM grant_applications GROUP BY status').all();
        const paid = db.prepare("SELECT amount_base FROM grant_milestones WHERE status = 'paid'").all().reduce((s, r) => s + BigInt(r.amount_base), 0n);
        const committed = committedBase(db);
        const pool = boingToBase(GRANTS_RULES.pool_boing);
        out(JSON.stringify({
          rules_version: GRANTS_RULES.rules_version,
          applications: Object.fromEntries(APPLICATION_STATUSES.map((s) => [s, Number(by.find((b) => b.status === s)?.n || 0)])),
          committed_boing: formatBoing(committed),
          paid_boing: formatBoing(paid),
          year_one_budget_boing: GRANTS_RULES.budget.year_one_boing,
          pool_remaining_after_commitments_boing: formatBoing(pool - committed),
        }, null, 2));
        return;
      }
      default:
        die(`unknown command ${o.cmd}`);
    }
  } finally {
    db.close();
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] || '').href) {
  try {
    run(process.argv.slice(2));
  } catch (e) {
    console.error(`builder-grants: ${e instanceof CliError ? e.message : e.stack || e}`);
    process.exit(2);
  }
}
