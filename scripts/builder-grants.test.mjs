import test from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run } from './builder-grants.mjs';
import { boingToBase } from '../website/functions/api/portal/_lib/grants.js';

const acc = (c) => '0x' + c.repeat(64);

function setup() {
  const file = join(mkdtempSync(join(tmpdir(), 'grants-')), 'site.sqlite');
  const db = new DatabaseSync(file);
  db.exec(readFileSync(new URL('../website/schema.sql', import.meta.url), 'utf8'));
  const now = new Date().toISOString();
  const ins = db.prepare(`INSERT INTO grant_applications (rules_version, applicant_account_hex, contract_hex, payout_account_hex,
    project_name, summary, plan, contact, repo_url, tier, amount_base, status, checks, submitted_at, updated_at)
    VALUES ('t', ?, ?, ?, ?, 's', 'p', 'c', 'https://github.com/a/b', ?, ?, 'in_review', ?, ?, ?)`);
  ins.run(acc('a'), acc('1'), acc('a'), 'Loot', 'small', boingToBase('20000').toString(), JSON.stringify({ flags: [{ code: 'payout_differs' }] }), now, now);
  ins.run(acc('b'), acc('2'), acc('b'), 'Big', 'large', boingToBase('250000').toString(), '{}', now, now);
  ins.run(acc('b'), acc('3'), acc('b'), 'Big 2', 'large', boingToBase('250000').toString(), '{}', now, now);
  db.close();
  return file;
}

async function cli(file, ...args) {
  const lines = [];
  await run([...args, '--db', file], (s) => lines.push(s));
  return lines.join('\n');
}

test('review → approve → milestones → pay → complete', async () => {
  const f = setup();
  assert.match(await cli(f, 'list', '--status', 'in_review'), /Loot.*payout_differs/);

  await assert.rejects(() => cli(f, 'decide', '--id', '1', '--status', 'approved', '--amount', '30000'), /tier maximum/);
  const out = await cli(f, 'decide', '--id', '1', '--status', 'approved', '--amount', '20000');
  assert.match(out, /testnet: 2000 BOING[\s\S]*mainnet: 6000 BOING[\s\S]*usage: 12000 BOING/);
  await assert.rejects(() => cli(f, 'decide', '--id', '1', '--status', 'declined'), /not in review/);

  const plan = JSON.parse(await cli(f, 'pay-plan', '--id', '1', '--milestone', 'testnet'));
  assert.equal(plan.beneficiary, acc('a'));
  assert.equal(plan.amount, boingToBase('2000').toString());
  assert.equal(plan.period_count, 6);
  await assert.rejects(() => cli(f, 'pay-plan', '--id', '1', '--milestone', 'mainnet'), /pending/);

  await cli(f, 'paid', '--id', '1', '--milestone', 'testnet', '--tx', '0x' + 'e'.repeat(64), '--schedule', '7');
  await cli(f, 'milestone', '--id', '1', '--milestone', 'mainnet', '--approve', '--evidence', 'deployed');
  await cli(f, 'paid', '--id', '1', '--milestone', 'mainnet', '--tx', '0x' + 'f'.repeat(64), '--schedule', '8');
  const done = await cli(f, 'milestone', '--id', '1', '--milestone', 'usage', '--cancel', '--note', 'no users');
  assert.match(done, /application completed/);

  const s = JSON.parse(await cli(f, 'summary'));
  assert.equal(s.paid_boing, '8000');
  assert.equal(s.committed_boing, '8000');
  assert.equal(s.applications.completed, 1);
});

test('per-applicant cap and decline', async () => {
  const f = setup();
  await cli(f, 'decide', '--id', '2', '--status', 'approved', '--amount', '250000');
  await cli(f, 'decide', '--id', '3', '--status', 'approved', '--amount', '250000');
  const f2 = setup();
  await cli(f2, 'decide', '--id', '2', '--status', 'approved', '--amount', '250000');
  // 250k + 250k = 500k is exactly the cap; one more BOING would not be allowed.
  const db = new DatabaseSync(f2);
  db.prepare("UPDATE grant_applications SET approved_base = ? WHERE id = 2").run((boingToBase('250000') + 1n).toString());
  db.close();
  await assert.rejects(() => cli(f2, 'decide', '--id', '3', '--status', 'approved', '--amount', '250000'), /cap/);
  assert.match(await cli(f2, 'decide', '--id', '3', '--status', 'declined', '--note', 'dup'), /declined/);
});
