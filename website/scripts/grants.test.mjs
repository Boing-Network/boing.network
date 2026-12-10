import test from 'node:test';
import assert from 'node:assert/strict';
import {
  GRANTS_RULES, validateApplication, evaluateGrantChecks, milestonePlan, vestingParams, approvedInLastYear,
  publicApplication, boingToBase,
} from '../functions/api/portal/_lib/grants.js';

const acc = (c) => '0x' + c.repeat(64);
const A = acc('a');
const B = acc('b');
const C = acc('c');
const NOW = new Date('2026-12-10T12:00:00Z');
const daysAgo = (d) => new Date(NOW.getTime() - d * 86_400_000).toISOString();

const body = (o = {}) => ({
  applicant_account_hex: A,
  contract_hex: C,
  project_name: 'Dungeon Loot',
  summary: 'A browser dungeon crawler with tradeable loot items on Boing.',
  plan: 'x'.repeat(250),
  contact: 'discord: dev#1',
  repo_url: 'https://github.com/dev/dungeon-loot',
  tier: 'small',
  amount_boing: '20000',
  accept_rules: true,
  ...o,
});

const okCtx = (o = {}) => ({
  registration: { role: 'user', tracks: ['developer'] },
  dapp: { owner_account_hex: A },
  contractCode: { code_hash: '0x' + '1'.repeat(64) },
  signals: { active_days: 5, first_activity_at: daysAgo(30) },
  funding: { first_funder: acc('f'), first_funder_is_faucet: 1 },
  others: [],
  now: NOW,
  ...o,
});

test('rules: published and open, milestone shares add up, tier caps within project cap', () => {
  assert.equal(GRANTS_RULES.status, 'live');
  assert.equal(GRANTS_RULES.applications_open, true);
  assert.equal(GRANTS_RULES.milestones.reduce((s, m) => s + m.share_bps, 0), 10000);
  const cap = boingToBase(GRANTS_RULES.limits.per_project_cap_boing);
  for (const t of GRANTS_RULES.tiers) assert.ok(boingToBase(t.max_boing) <= cap, t.id);
  assert.ok(boingToBase(GRANTS_RULES.budget.year_one_boing) <= boingToBase(GRANTS_RULES.pool_boing));
});

test('validateApplication: normalizes and defaults payout to the applicant', () => {
  const v = validateApplication(body({ applicant_account_hex: A.toUpperCase().replace('0X', '0x'), amount_boing: '20,000' }));
  assert.equal(v.ok, true, JSON.stringify(v.errors));
  assert.equal(v.app.applicant_account_hex, A);
  assert.equal(v.app.payout_account_hex, A);
  assert.equal(v.app.amount_base, (20000n * 10n ** 18n).toString());
  assert.equal(v.app.demo_url, null);
});

test('validateApplication: rejects bad repo hosts, amounts over the tier, missing consent', () => {
  const fields = (o) => validateApplication(body(o)).errors.map((e) => e.field);
  assert.deepEqual(fields({ repo_url: 'https://example.com/a/b' }), ['repo_url']);
  assert.deepEqual(fields({ repo_url: 'https://github.com/onlyowner' }), ['repo_url']);
  assert.deepEqual(fields({ repo_url: 'http://github.com/a/b' }), ['repo_url']);
  assert.deepEqual(fields({ amount_boing: '25001' }), ['amount_boing']);
  assert.deepEqual(fields({ amount_boing: '4999' }), ['amount_boing']);
  assert.deepEqual(fields({ amount_boing: '1.5' }), ['amount_boing']);
  assert.deepEqual(fields({ tier: 'large', amount_boing: '250000' }), []);
  assert.deepEqual(fields({ tier: 'huge' }), ['tier']);
  assert.deepEqual(fields({ accept_rules: 'yes' }), ['accept_rules']);
  assert.deepEqual(fields({ plan: 'too short' }), ['plan']);
  assert.deepEqual(fields({ payout_account_hex: '0x' + '0'.repeat(64) }), ['payout_account_hex']);
  assert.equal(validateApplication(body({ project_name: '<b>Hi</b>' })).app.project_name, 'bHi/b');
});

test('evaluateGrantChecks: a good application passes with no flags', () => {
  const app = validateApplication(body()).app;
  const r = evaluateGrantChecks(app, okCtx());
  assert.equal(r.eligible, true);
  assert.deepEqual(r.flags, []);
});

test('evaluateGrantChecks: hard failures', () => {
  const app = validateApplication(body()).app;
  const codes = (o) => evaluateGrantChecks(app, okCtx(o)).failures.map((f) => f.code);
  assert.deepEqual(codes({ registration: null }), ['not_registered']);
  assert.deepEqual(codes({ registration: { role: 'user', tracks: [] } }), ['not_developer']);
  assert.deepEqual(codes({ registration: { role: 'developer' } }), []);
  assert.deepEqual(codes({ dapp: null }), ['dapp_not_registered']);
  assert.deepEqual(codes({ dapp: { owner_account_hex: B } }), ['dapp_other_owner']);
  assert.deepEqual(codes({ contractCode: null }), ['no_bytecode']);
  assert.deepEqual(codes({ signals: null }), ['no_activity']);
  assert.deepEqual(codes({ signals: { active_days: 9, first_activity_at: daysAgo(3) } }), ['account_too_new']);
  assert.deepEqual(codes({ signals: { active_days: 2, first_activity_at: daysAgo(60) } }), ['too_few_active_days']);
  assert.deepEqual(codes({ others: [{ applicant_account_hex: A, contract_hex: acc('9'), status: 'in_review' }] }), ['open_application']);
  assert.deepEqual(codes({ others: [{ applicant_account_hex: B, contract_hex: C, status: 'approved' }] }), ['contract_has_application']);
  assert.deepEqual(codes({ others: [{ applicant_account_hex: A, contract_hex: C, status: 'declined', decided_at: daysAgo(10) }] }), ['recently_declined']);
  assert.deepEqual(codes({ others: [{ applicant_account_hex: A, contract_hex: C, status: 'declined', decided_at: daysAgo(40) }] }), []);
  assert.deepEqual(codes({ others: [{ applicant_account_hex: A, contract_hex: C, status: 'withdrawn' }] }), []);
});

test('evaluateGrantChecks: review flags for shared funders, payouts, bytecode and large grants', () => {
  const funder = acc('e');
  const sink = acc('d');
  const app = validateApplication(body({ payout_account_hex: B, tier: 'large', amount_boing: '100000' })).app;
  const other = {
    applicant_account_hex: B, contract_hex: acc('7'), payout_account_hex: acc('8'), status: 'in_review',
    first_funder: funder, first_funder_is_faucet: 0, sweep_to: sink, sweep_bps: 9000, code_hash: '0x' + '1'.repeat(64),
  };
  const r = evaluateGrantChecks(app, okCtx({
    funding: { first_funder: funder, first_funder_is_faucet: 0, sweep_to: sink, sweep_bps: 8000 },
    others: [other],
  }));
  assert.equal(r.eligible, true);
  assert.deepEqual(r.flags.map((f) => f.code).sort(), [
    'large_tier', 'payout_differs', 'payout_shared', 'same_bytecode', 'shared_funder', 'shared_sweep',
  ]);
  // Faucet-funded accounts never count as a shared funder.
  const r2 = evaluateGrantChecks(validateApplication(body()).app, okCtx({
    funding: { first_funder: funder, first_funder_is_faucet: 1 },
    others: [{ ...other, first_funder_is_faucet: 1, sweep_to: null, code_hash: null }],
  }));
  assert.deepEqual(r2.flags, []);
  assert.deepEqual(evaluateGrantChecks(validateApplication(body()).app, okCtx({ funding: null })).flags.map((f) => f.code), ['funding_not_indexed']);
});

test('milestonePlan: 10/30/60 and the parts add up', () => {
  const amount = boingToBase('12345') + 7n;
  const plan = milestonePlan(amount.toString());
  assert.deepEqual(plan.map((p) => p.milestone_id), ['testnet', 'mainnet', 'usage']);
  assert.equal(plan.reduce((s, p) => s + BigInt(p.amount_base), 0n), amount);
  assert.equal(BigInt(plan[0].amount_base), (amount * 1000n) / 10000n);
});

test('vestingParams: first step on approval, monthly steps', () => {
  const p = vestingParams(A, boingToBase('2500').toString(), '2027-02-01T00:00:00Z');
  assert.equal(p.first_unlock_time, Date.parse('2027-02-01T00:00:00Z') / 1000);
  assert.equal(p.period_count, GRANTS_RULES.vesting.period_count);
  assert.equal(p.period_secs, 2629746);
  assert.throws(() => vestingParams(A, '3', '2027-02-01T00:00:00Z'));
});

test('approvedInLastYear and publicApplication', () => {
  const apps = [
    { applicant_account_hex: A, status: 'approved', decided_at: daysAgo(10), approved_base: boingToBase('100000').toString() },
    { applicant_account_hex: A, status: 'completed', decided_at: daysAgo(400), approved_base: boingToBase('50000').toString() },
    { applicant_account_hex: A, status: 'declined', decided_at: daysAgo(5), amount_base: boingToBase('9').toString() },
    { applicant_account_hex: B, status: 'approved', decided_at: daysAgo(5), approved_base: '1' },
  ];
  assert.equal(approvedInLastYear(apps, A, NOW), boingToBase('100000'));
  const pub = publicApplication({ id: 1, project_name: 'x', contact: 'secret', plan: 'secret', checks: '{"flags":[1]}', amount_base: boingToBase('5000').toString(), status: 'in_review' });
  assert.equal(pub.amount_boing, '5000');
  assert.equal('contact' in pub || 'plan' in pub || 'checks' in pub, false);
});
