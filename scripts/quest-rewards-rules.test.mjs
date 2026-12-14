/** Tests for scripts/quest-rewards-rules.mjs and validateRules. Run: node --test scripts/quest-rewards-rules.test.mjs */
import test from 'node:test';
import assert from 'node:assert/strict';
import { publishRules, addDistributor, snapshotWeekFor } from './quest-rewards-rules.mjs';
import { validateRules } from '../website/functions/api/portal/_lib/rewards.js';
import { REWARDS_RULES } from '../website/functions/api/portal/_lib/rewardsRules.js';

test('the rules file in the repo passes the checks', () => {
  assert.deepEqual(validateRules(REWARDS_RULES), []);
});

test('snapshot week is the first ISO week starting on or after the cutoff', () => {
  assert.equal(snapshotWeekFor('2027-01-04'), '2027-W01'); // a Monday: its own week
  assert.equal(snapshotWeekFor('2027-01-05'), '2027-W02');
  assert.equal(snapshotWeekFor('2026-12-20'), '2026-W52');
});

test('publish makes the rules live with cutoff, snapshot week and changelog', () => {
  const out = publishRules(REWARDS_RULES, { version: '2.0.0', cutoff: '2027-01-04', published: '2026-12-20' });
  assert.equal(out.live, true);
  assert.equal(out.status, 'live');
  assert.equal(out.activity_cutoff, '2027-01-04');
  assert.equal(out.rounds[0].snapshot_week, '2027-W01');
  assert.equal(out.rounds[0].status, 'announced');
  assert.equal(out.changelog[0].version, '2.0.0');
  assert.deepEqual(validateRules(out), []);
  assert.equal(REWARDS_RULES.live, false, 'input is not modified');
});

test('publish refuses bad input', () => {
  assert.throws(() => publishRules(REWARDS_RULES, { cutoff: '2027-01-04' }), /--version/);
  assert.throws(() => publishRules(REWARDS_RULES, { version: '2.0.0' }), /--cutoff/);
  assert.throws(() => publishRules(REWARDS_RULES, { version: '2.0.0-draft', cutoff: '2027-01-04' }), /draft/);
  assert.throws(() => publishRules(REWARDS_RULES, { version: '2.0.0', cutoff: '2027-01-04', snapshotWeek: '2026-W52' }), /before the activity cutoff/);
  const live = publishRules(REWARDS_RULES, { version: '2.0.0', cutoff: '2027-01-04' });
  assert.throws(() => publishRules(live, { version: '2.1.0', cutoff: '2027-02-01' }), /already live/);
});

test('validateRules catches broken weights, vesting and caps', () => {
  const bad = structuredClone(REWARDS_RULES);
  bad.allocation.weights.user.silver = 1;
  bad.vesting.vested_bps = 5000;
  bad.allocation.per_account_cap_boing = '9000000';
  bad.live = true;
  const p = validateRules(bad).join('\n');
  assert.match(p, /user weights must rise/);
  assert.match(p, /must be 10000/);
  assert.match(p, /cap is larger than the budget/);
  assert.match(p, /live and status disagree/);
});

test('add-distributor lowercases, dedupes and validates', () => {
  const d = '0x' + 'AB'.repeat(32);
  const out = addDistributor(addDistributor(REWARDS_RULES, d), d);
  assert.deepEqual(out.distribution.distributor_accounts_hex, ['0x' + 'ab'.repeat(32)]);
  assert.throws(() => addDistributor(REWARDS_RULES, '0x12'), /64 hex/);
});
