#!/usr/bin/env node
/**
 * Builder Grants review from the command line (docs/BUILDER-GRANTS.md). The admin page at /build/grants/admin does
 * the same things in a browser; both use website/functions/api/portal/_lib/grantsAdmin.js. Runs on the server that
 * holds the site database (a local SQLite file). Needs Node 22.5+ (node:sqlite).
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
 *   milestone  --id N --milestone mainnet|usage --approve [--evidence "link or numbers"] [--force]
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
  GrantAdminError, listApplications, applicationDetail, decide, updateMilestone, payPlan, recordPaid, overdue, summary,
} from '../website/functions/api/portal/_lib/grantsAdmin.js';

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

/** D1-style wrapper over node:sqlite, so the shared review code runs unchanged. */
export function d1(db) {
  const prepare = (sql) => {
    const make = (args) => ({
      bind: (...a) => make(a),
      first: async () => db.prepare(sql).get(...args) ?? null,
      all: async () => ({ results: db.prepare(sql).all(...args) }),
      run: async () => {
        const r = db.prepare(sql).run(...args);
        return { meta: { changes: Number(r.changes), last_row_id: Number(r.lastInsertRowid) } };
      },
      _sql: sql,
      _args: args,
    });
    return make([]);
  };
  return {
    prepare,
    async batch(stmts) {
      db.exec('BEGIN');
      try {
        for (const s of stmts) db.prepare(s._sql).run(...s._args);
        db.exec('COMMIT');
      } catch (e) {
        db.exec('ROLLBACK');
        throw e;
      }
    },
  };
}

const csv = (v) => {
  const s = v == null ? '' : String(v);
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

export async function run(argv, out = (s) => process.stdout.write(s + '\n')) {
  const o = parseArgs(argv);
  if (!o.cmd || o.cmd === 'help' || o.help) {
    out('usage: node scripts/builder-grants.mjs <list|show|decide|milestone|pay-plan|paid|overdue|summary> --db <site.sqlite> [options]');
    return;
  }
  if (!o.db) throw new CliError('--db <site.sqlite> is required');
  const raw = new DatabaseSync(resolve(o.db));
  const db = d1(raw);
  const note = (x) => (x === true || x == null ? undefined : String(x));
  try {
    switch (o.cmd) {
      case 'list': {
        out('id,status,tier,amount_boing,project_name,applicant,contract,repo_url,flags,submitted_at');
        const rows = await listApplications(db, { status: o.status === true ? undefined : o.status });
        for (const r of rows.reverse()) {
          out([r.id, r.status, r.tier, r.amount_boing, r.project_name, r.applicant_account_hex, r.contract_hex,
            r.repo_url, r.flags.join(' '), r.submitted_at].map(csv).join(','));
        }
        return;
      }
      case 'show':
        out(JSON.stringify(await applicationDetail(db, o.id), null, 2));
        return;
      case 'decide': {
        const r = await decide(db, o.id, { status: String(o.status || ''), amountBoing: o.amount, note: note(o.note), force: !!o.force });
        out(`application ${o.id}: ${r.status}${r.amount_boing ? ` ${r.amount_boing} BOING` : ''}`);
        for (const m of r.milestones || []) out(`  ${m.milestone_id}: ${m.amount_boing} BOING`);
        return;
      }
      case 'milestone': {
        const action = o.approve ? 'approve' : o.cancel ? 'cancel' : '';
        if (!action) throw new CliError('pass --approve or --cancel');
        const r = await updateMilestone(db, o.id, o.milestone, { action, evidence: note(o.evidence) ?? note(o.note), force: !!o.force });
        out(`application ${o.id} milestone ${r.milestone_id}: ${r.status}${r.amount_boing ? `, ${r.amount_boing} BOING to pay` : ''}${r.application_status ? ` (application ${r.application_status})` : ''}`);
        return;
      }
      case 'pay-plan':
        out(JSON.stringify(await payPlan(db, o.id, o.milestone), null, 2));
        return;
      case 'paid': {
        const r = await recordPaid(db, o.id, o.milestone, { tx: o.tx, schedule: o.schedule });
        out(`application ${o.id} milestone ${r.milestone_id}: paid (schedule ${o.schedule})${r.application_status ? `, application ${r.application_status}` : ''}`);
        return;
      }
      case 'overdue': {
        const rows = await overdue(db, { execute: !!o.execute });
        for (const m of rows) out(`${o.execute ? 'cancelled' : 'would cancel'}: application ${m.application_id} ${m.milestone_id} (${m.amount_boing} BOING, due ${m.due_at})`);
        if (!rows.length) out('nothing overdue');
        return;
      }
      case 'summary':
        out(JSON.stringify(await summary(db), null, 2));
        return;
      default:
        throw new CliError(`unknown command ${o.cmd}`);
    }
  } finally {
    raw.close();
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] || '').href) {
  run(process.argv.slice(2)).catch((e) => {
    console.error(`builder-grants: ${e instanceof CliError || e instanceof GrantAdminError ? e.message : e.stack || e}`);
    process.exit(2);
  });
}
