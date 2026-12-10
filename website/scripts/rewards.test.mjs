import test from 'node:test';
import assert from 'node:assert/strict';
import {
  computeFunding, findClusters, evaluateEligibility, allocate, splitVesting, accountWeight, boingToBase, formatBoing,
} from '../functions/api/portal/_lib/rewards.js';
import { REWARDS_RULES } from '../functions/api/portal/_lib/rewardsRules.js';
import { PASSPORT_RULES } from '../functions/api/portal/_lib/quests.js';

const FAUCET = PASSPORT_RULES.verification.faucet_account_hex;
const acc = (c) => '0x' + c.repeat(64);
const A = acc('a');
const B = acc('b');
const SINK = acc('5');
let h = 0;
const tx = (o) => ({ success: true, block_height: ++h, tx_index: 0, ...o });

test('rules draft is not live and the vesting split adds up', () => {
  assert.equal(REWARDS_RULES.live, false);
  assert.equal(REWARDS_RULES.vesting.immediate_bps + REWARDS_RULES.vesting.vested_bps, 10000);
  for (const t of PASSPORT_RULES.tracks) assert.ok(REWARDS_RULES.allocation.weights[t.id], t.id);
});

test('computeFunding: first funder, faucet flag, sweep destination', () => {
  const txs = [
    tx({ sender: B, payload: { kind: 'transfer', to: A, amount: '100' }, timestamp: 1_790_000_000 }),
    tx({ sender: FAUCET, payload: { kind: 'transfer', to: A, amount: '20' } }),
    tx({ sender: A, payload: { kind: 'batch', steps: [{ to: SINK, amount: '90' }, { to: B, amount: '10' }] } }),
    tx({ sender: A, success: false, payload: { kind: 'transfer', to: B, amount: '999' } }),
  ].reverse();
  const f = computeFunding(A, txs);
  assert.equal(f.first_funder, B);
  assert.equal(f.first_funder_is_faucet, false);
  assert.equal(f.faucet_drips_in, 1);
  assert.equal(f.non_faucet_in, 1);
  assert.equal(f.sweep_to, SINK);
  assert.equal(f.sweep_bps, 9000);
  assert.equal(f.sent_out_base, '100');
});

test('findClusters flags 5+ accounts sharing a funder or a sweep target, never the faucet', () => {
  const rows = [];
  for (let i = 0; i < 5; i++) rows.push({ account_id_hex: acc(String(i)), first_funder: B, first_funder_is_faucet: false });
  for (let i = 5; i < 9; i++) rows.push({ account_id_hex: acc(String(i)), first_funder: FAUCET, first_funder_is_faucet: true, sweep_to: SINK, sweep_bps: 4000 });
  const c = findClusters(rows, 5);
  assert.equal(c.size, 5);
  assert.equal(c.get(acc('0')).key, `funder:${B}`);
  assert.equal(c.has(acc('5')), false);
});

test('evaluateEligibility: tiers, registration, activity, clusters, gold review', () => {
  const C = acc('c');
  const D = acc('d');
  const entries = [
    { account_id_hex: A, track: 'user', tier: 'gold', score: 10 },
    { account_id_hex: A, track: 'node_operator', tier: 'bronze', score: 2 },
    { account_id_hex: B, track: 'user', tier: 'bronze', score: 2 },
    { account_id_hex: C, track: 'user', tier: 'silver', score: 5 },
    { account_id_hex: D, track: 'developer', tier: 'bronze', score: 2 },
  ];
  const signals = new Map([
    [A, { tx_sent: 30, active_days: 12 }], [B, { tx_sent: 1, active_days: 1 }],
    [C, { tx_sent: 5, active_days: 4 }], [D, { tx_sent: 3, active_days: 3 }],
  ]);
  const funding = new Map([A, B, C].map((a) => [a, { account_id_hex: a, first_funder: FAUCET, first_funder_is_faucet: true }]));
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set([A, B, C, D]), discordOf: new Map() });
  const by = Object.fromEntries(res.map((r) => [r.account_id_hex, r]));
  assert.equal(by[A].status, 'eligible');
  assert.equal(by[A].weight, 16 + 1);
  assert.ok(by[A].reasons.includes('review_gold'));
  assert.equal(by[B].status, 'ineligible');
  assert.deepEqual(by[B].reasons, ['few_active_days']);
  assert.equal(by[C].status, 'eligible');
  assert.equal(by[D].status, 'held');
  assert.deepEqual(by[D].reasons, ['funding_unknown']);
});

test('allocate: exact budget, proportional, capped with excess shared out', () => {
  const w = [
    { account_id_hex: 'a', weight: 16 },
    { account_id_hex: 'b', weight: 2 },
    { account_id_hex: 'c', weight: 2 },
  ];
  const even = allocate(w, 2000n, 10_000n);
  assert.deepEqual([even.get('a'), even.get('b'), even.get('c')], [1600n, 200n, 200n]);
  const capped = allocate(w, 2000n, 1000n);
  assert.deepEqual([capped.get('a'), capped.get('b'), capped.get('c')], [1000n, 500n, 500n]);
  const allCapped = allocate(w, 5000n, 1000n);
  assert.equal([...allCapped.values()].reduce((s, x) => s + x, 0n), 3000n);
  const odd = allocate([{ account_id_hex: 'x', weight: 1 }, { account_id_hex: 'y', weight: 1 }, { account_id_hex: 'z', weight: 1 }], 10n, 100n);
  assert.equal([...odd.values()].reduce((s, x) => s + x, 0n), 10n);
});

test('splitVesting, weights and BOING formatting', () => {
  const { immediate, vested } = splitVesting(boingToBase('1000'));
  assert.equal(formatBoing(immediate), '250');
  assert.equal(formatBoing(vested), '750');
  assert.equal(accountWeight({ user: 'silver', developer: 'gold' }), 22);
  assert.equal(boingToBase('1.5'), 1_500_000_000_000_000_000n);
  assert.equal(formatBoing(1_500_000_000_000_000_000n), '1.5');
});

test('GET /api/rewards/rules is readable from any origin', async () => {
  const { onRequestGet } = await import('../functions/api/rewards/rules.js');
  const res = await onRequestGet();
  assert.equal(res.headers.get('access-control-allow-origin'), '*');
  assert.equal((await res.json()).rules_version, REWARDS_RULES.rules_version);
});

test('rules 1.1: relay hops are ineligible, seed chains cluster, new accounts wait', () => {
  // Relay: received 100 from a non-faucet account, forwarded 99.6.
  const relayTxs = [
    tx({ sender: B, payload: { kind: 'transfer', to: A, amount: '1000' } }),
    tx({ sender: A, payload: { kind: 'transfer', to: SINK, amount: '996' } }),
  ];
  const rf = computeFunding(A, relayTxs);
  assert.equal(rf.received_in_base, '1000');
  assert.equal(rf.pass_through_bps, 9960);

  // A chain seed -> h1 -> h2 -> ... -> h6: every hop has a different direct funder but the same root.
  const seed = acc('e');
  const hops = [1, 2, 3, 4, 5, 6].map((i) => acc(String(i)));
  const rows = hops.map((h, i) => ({ account_id_hex: h, first_funder: i === 0 ? seed : hops[i - 1], first_funder_is_faucet: false }));
  const c = findClusters(rows, 5);
  assert.equal(c.get(hops[5]).key, `root:${seed}`);
  assert.equal(c.get(hops[5]).size, 5);

  const C = acc('c');
  const D = acc('d');
  const entries = [A, C, D].map((a) => ({ account_id_hex: a, track: 'user', tier: 'bronze', score: 2 }));
  const signals = new Map([A, C, D].map((a) => [a, { tx_sent: 5, active_days: 5 }]));
  const funding = new Map([
    [A, { account_id_hex: A, first_funder: B, first_funder_is_faucet: false, pass_through_bps: 9960, first_funded_at: '2026-11-01T00:00:00Z' }],
    [C, { account_id_hex: C, first_funder: FAUCET, first_funder_is_faucet: true, pass_through_bps: 9960, first_funded_at: '2026-11-01T00:00:00Z' }],
    [D, { account_id_hex: D, first_funder: FAUCET, first_funder_is_faucet: true, pass_through_bps: 0, first_funded_at: '2026-12-09T00:00:00Z' }],
  ]);
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set([A, C, D]), discordOf: new Map(), asOf: '2026-12-10T00:00:00Z' });
  const by = Object.fromEntries(res.map((r) => [r.account_id_hex, r]));
  assert.deepEqual(by[A].reasons, ['relay_account']);
  assert.equal(by[A].status, 'ineligible');
  assert.equal(by[C].status, 'eligible', 'faucet-funded accounts may spend what they got');
  assert.deepEqual(by[D].reasons, ['account_too_new']);
});
