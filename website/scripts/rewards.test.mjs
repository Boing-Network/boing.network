import test from 'node:test';
import assert from 'node:assert/strict';
import {
  computeFunding, findClusters, findCohorts, evaluateEligibility, allocate, capGroups, splitVesting, accountWeight, boingToBase, formatBoing,
  discordCreatedMs, allocateRound, isBronzeOnly,
} from '../functions/api/portal/_lib/rewards.js';
import { REWARDS_RULES } from '../functions/api/portal/_lib/rewardsRules.js';
import { PASSPORT_RULES } from '../functions/api/portal/_lib/quests.js';

const FAUCET = PASSPORT_RULES.verification.faucet_account_hex;
const acc = (c) => '0x' + c.repeat(64);
const A = acc('a');
const B = acc('b');
const SINK = acc('5');
let h = 0;
/** Discord snowflake for an account created at `iso`. */
const snowflake = (iso, n = 0) => (((BigInt(Date.parse(iso)) - 1420070400000n) << 22n) + BigInt(n)).toString();
const linked = (accts) => new Map(accts.map((a, i) => [a, snowflake('2020-01-01T00:00:00Z', i)]));
/** Every account's Discord user joined the Boing server long ago. */
const joined = (accts) => new Map(accts.map((a) => [a, '2026-01-01T00:00:00Z']));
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
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set([A, B, C, D]), discordOf: linked([A, B, C, D]) });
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
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set([A, C, D]), discordOf: linked([A, C, D]), guildJoinedOf: joined([A, C, D]), asOf: '2026-12-10T00:00:00Z' });
  const by = Object.fromEntries(res.map((r) => [r.account_id_hex, r]));
  assert.deepEqual(by[A].reasons, ['relay_account']);
  assert.equal(by[A].status, 'ineligible');
  assert.equal(by[C].status, 'eligible', 'faucet-funded accounts may spend what they got');
  assert.deepEqual(by[D].reasons, ['account_too_new']);
});

test('rules 1.2: verified, aged Discord required; cohorts held; group cap', () => {
  assert.equal(discordCreatedMs(snowflake('2021-06-01T00:00:00Z')), Date.parse('2021-06-01T00:00:00Z'));
  assert.equal(discordCreatedMs('not-a-number'), null);

  const accts = Array.from({ length: 12 }, (_, i) => acc((i + 16).toString(16)));
  const [p1, p2, ...wave] = accts;
  const entries = accts.map((a) => ({ account_id_hex: a, track: 'user', tier: 'silver', score: 5 }));
  const signals = new Map(accts.map((a) => [a, { tx_sent: 9, active_days: 4 }]));
  const funding = new Map(accts.map((a, i) => [a, {
    account_id_hex: a, first_funder: FAUCET, first_funder_is_faucet: true,
    // 10 of them first funded in the same hour: a cohort.
    first_funded_at: i >= 2 ? `2026-11-20T07:${String(i).padStart(2, '0')}:00Z` : `2026-11-0${i + 1}T12:00:00Z`,
  }]));
  const discordOf = linked(wave);
  discordOf.set(p1, snowflake('2026-11-25T00:00:00Z')); // Discord made two weeks ago
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set(accts), discordOf, guildJoinedOf: joined(accts), asOf: '2026-12-10T00:00:00Z' });
  const by = Object.fromEntries(res.map((r) => [r.account_id_hex, r]));
  assert.deepEqual(by[p1].reasons, ['discord_too_new']);
  assert.deepEqual(by[p2].reasons, ['no_discord']);
  for (const a of wave) {
    assert.equal(by[a].status, 'held');
    assert.match(by[a].group, /^cohort:2026-11-20T07:user=silver$/);
  }
  assert.equal(findCohorts(wave.slice(0, 9).map((a) => ({ account_id_hex: a, tiers: { user: 'silver' }, first_funded_at: '2026-11-20T07:00:00Z' })), 10).size, 0);

  // The whole cohort is capped at 1000 even if review releases it; others keep their share.
  const solo = acc('f');
  const amounts = new Map([...wave.map((a) => [a, 500n]), [solo, 800n]]);
  const capped = capGroups(amounts, [...res, { account_id_hex: solo, group: null }], 1000n);
  assert.equal(wave.reduce((s, a) => s + capped.get(a), 0n), 1000n);
  assert.equal(capped.get(solo), 800n);
});

test('an account whose funding history was not fully indexed is held, not paid', () => {
  // credibility-indexer writes first_funder/first_funded_at = null when the history exceeds max_history_pages, so
  // padding an account with enough transactions used to skip the age, cohort and funder-cluster checks.
  const X = '0x' + '7'.repeat(64);
  const entries = [{ account_id_hex: X, track: 'user', tier: 'silver', score: 5 }];
  const signals = new Map([[X, { tx_sent: 1500, active_days: 12 }]]);
  const funding = new Map([[X, { account_id_hex: X, first_funder: null, first_funded_at: null, first_funder_is_faucet: 0, pass_through_bps: 0 }]]);
  const [r] = evaluateEligibility({ entries, signals, funding, registered: new Set([X]), discordOf: linked([X]), asOf: '2026-12-20T00:00:00Z' });
  assert.equal(r.status, 'held');
  assert.ok(r.reasons.includes('funding_unknown'), JSON.stringify(r));
});

test('rules 1.3: Discord must have joined the Boing server 30 days before the cutoff', () => {
  const [E, F, G] = [acc('e'), acc('f'), acc('1')];
  const accts = [E, F, G];
  const entries = accts.map((a) => ({ account_id_hex: a, track: 'user', tier: 'bronze', score: 3 }));
  const signals = new Map(accts.map((a) => [a, { tx_sent: 5, active_days: 4 }]));
  const funding = new Map(accts.map((a) => [a, { account_id_hex: a, first_funder: FAUCET, first_funder_is_faucet: true, first_funded_at: '2026-10-01T00:00:00Z' }]));
  const guildJoinedOf = new Map([[E, '2026-10-01T00:00:00Z'], [F, '2026-11-20T00:00:00Z']]); // G: unknown
  const res = evaluateEligibility({ entries, signals, funding, registered: new Set(accts), discordOf: linked(accts), guildJoinedOf, asOf: '2026-12-10T00:00:00Z' });
  const by = Object.fromEntries(res.map((r) => [r.account_id_hex, r]));
  assert.equal(by[E].status, 'eligible');
  assert.deepEqual(by[F].reasons, ['discord_joined_late']);
  assert.equal(by[F].status, 'ineligible');
  assert.deepEqual(by[G].reasons, ['discord_join_unknown']);
  assert.equal(by[G].status, 'held');
});

test('rules 1.3: Bronze-only accounts share at most the limit; others share the rest', () => {
  const cap = 10n ** 30n;
  const bronze = Array.from({ length: 90 }, (_, i) => ({ account_id_hex: acc((i % 9 + 1).toString()) + i, tiers: { user: 'bronze' }, weight: 2 }));
  const deep = Array.from({ length: 10 }, (_, i) => ({ account_id_hex: 'g' + i, tiers: { user: 'gold' }, weight: 16 }));
  assert.ok(isBronzeOnly({ user: 'bronze', developer: 'bronze' }));
  assert.ok(!isBronzeOnly({ user: 'bronze', developer: 'silver' }));
  const budget = 1_000_000n;
  // Plain split: bronze 180 of 340 weight (53%). Limit 25%.
  const out = allocateRound([...bronze, ...deep], budget, cap, budget / 4n);
  const sum = (xs) => xs.reduce((s, x) => s + out.get(x.account_id_hex), 0n);
  assert.equal(sum(bronze), 250_000n);
  assert.equal(sum(deep), 750_000n);
  // Under the limit nothing changes.
  const plain = allocateRound([...bronze.slice(0, 5), ...deep], budget, cap, budget / 4n);
  assert.equal(plain.get('g0'), allocateRound([...bronze.slice(0, 5), ...deep], budget, cap, null).get('g0'));
  // The per-account cap still holds; what nobody can take stays unallocated.
  const capped = allocateRound([...bronze, ...deep], budget, 50_000n, budget / 4n);
  assert.equal(capped.get('g0'), 50_000n);
});
