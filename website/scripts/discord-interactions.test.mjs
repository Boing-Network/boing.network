import test from 'node:test';
import assert from 'node:assert/strict';
import * as ed from '@noble/ed25519';
import { verifyDiscordRequest, COMMANDS, passportEmbed, leaderboardEmbed, networkEmbed } from '../functions/api/discord/_lib/bot.js';
import { onRequestPost } from '../functions/api/discord/interactions.js';

const toHex = (u) => Buffer.from(u).toString('hex');
const sk = ed.utils.randomSecretKey ? ed.utils.randomSecretKey() : ed.utils.randomPrivateKey();
const pkHex = toHex(ed.getPublicKey(sk));
const ACC = '0x' + 'ab'.repeat(32);
const ME = '111111111111111111';

function signed(body, { tamper = false } = {}) {
  const ts = '1700000000';
  const sig = toHex(ed.sign(new TextEncoder().encode(ts + body), sk));
  return new Request('https://boing.network/api/discord/interactions', {
    method: 'POST', body: tamper ? body + ' ' : body,
    headers: { 'x-signature-ed25519': sig, 'x-signature-timestamp': ts, 'content-type': 'application/json' },
  });
}

// Minimal D1 fake: routes by SQL text.
function fakeDb(links = {}) {
  const prep = (sql) => {
    const stmt = { args: [], bind: (...a) => { stmt.args = a; return stmt; } };
    stmt.first = async () => (sql.includes('FROM discord_links') ? (links[stmt.args[0]] ? { account_id_hex: links[stmt.args[0]] } : null) : null);
    stmt.all = async () => {
      if (sql.includes('FROM passport_tiers WHERE account_id_hex')) return { results: [{ track: 'user', tier: 'silver', score: 40, badge_count: 4, updated_at: '2026-12-01T00:00:00Z' }] };
      if (sql.includes('FROM passport_badges')) return { results: [{ badge_id: 'first_drip', track: 'user' }, { badge_id: 'first_tx', track: 'user' }] };
      if (sql.includes('GROUP BY tier')) return { results: [{ tier: 'gold', n: 1 }, { tier: 'silver', n: 3 }] };
      if (sql.includes('FROM passport_tiers WHERE track')) return { results: [{ account_id_hex: ACC, tier: 'gold', score: 90 }] };
      if (sql.includes('FROM payout_items')) return { results: [{
        round_id: 'r1', round_status: 'published', appeal_until: '2026-12-31T00:00:00Z', status: 'held', reasons: '["cluster:funder:0xdead:7","review_gold"]',
        tiers: '{"user":"silver"}', amount_base: '1000000000000000000000', immediate_base: '250000000000000000000', vested_base: '750000000000000000000',
        immediate_tx_hash: null, immediate_status: null, vesting_tx_hash: null, vesting_status: null, vesting_schedule_id: null,
      }] };
      return { results: [] };
    };
    return stmt;
  };
  return { prepare: prep, batch: async (stmts) => Promise.all(stmts.map((s) => s.all())) };
}

const env = { DISCORD_PUBLIC_KEY: pkHex, DB: fakeDb({ [ME]: ACC }) };
const call = async (payload, opts) => onRequestPost({ env, request: signed(JSON.stringify(payload), opts) });

test('signature: valid passes, tampered / missing / wrong key fail', () => {
  const ts = '1'; const body = '{"type":1}';
  const sig = toHex(ed.sign(new TextEncoder().encode(ts + body), sk));
  assert.equal(verifyDiscordRequest(pkHex, sig, ts, body), true);
  assert.equal(verifyDiscordRequest(pkHex, sig, ts, body + 'x'), false);
  assert.equal(verifyDiscordRequest(pkHex, '', ts, body), false);
  assert.equal(verifyDiscordRequest('00'.repeat(32), sig, ts, body), false);
  assert.equal(verifyDiscordRequest(pkHex, 'zz', ts, body), false);
});

test('endpoint: PING -> PONG, bad signature -> 401, unconfigured -> 503', async () => {
  assert.deepEqual(await (await call({ type: 1 })).json(), { type: 1 });
  assert.equal((await call({ type: 1 }, { tamper: true })).status, 401);
  const r = await onRequestPost({ env: {}, request: signed('{"type":1}') });
  assert.equal(r.status, 503);
});

test('/passport for a linked caller shows tier, address and progress', async () => {
  const res = await (await call({ type: 2, data: { name: 'passport' }, member: { user: { id: ME } } })).json();
  assert.equal(res.type, 4);
  const e = res.data.embeds[0];
  assert.match(e.title, /Silver/);
  assert.match(e.description, /0xababab/);
  assert.ok(e.fields.some((f) => f.name.startsWith('Badges (2)')));
  assert.equal(res.data.flags, undefined);
});

test('/passport for another member hides their address; unlinked gets an ephemeral link prompt', async () => {
  const other = await (await call({ type: 2, data: { name: 'passport', options: [{ name: 'member', value: ME }] }, member: { user: { id: '222222222222222222' } } })).json();
  assert.equal(other.data.embeds[0].description, undefined);
  assert.equal(other.data.components.length, 0);
  const unl = await (await call({ type: 2, data: { name: 'passport' }, member: { user: { id: '333333333333333333' } } })).json();
  assert.equal(unl.data.flags, 64);
  assert.match(unl.data.components[0].components[0].url, /testnet\/passport/);
});

test('/leaderboard, /link and unknown commands', async () => {
  const lb = await (await call({ type: 2, data: { name: 'leaderboard', options: [{ name: 'track', value: 'developer' }] } })).json();
  assert.match(lb.data.embeds[0].title, /Builders/);
  assert.match(lb.data.embeds[0].footer.text, /Silver: 3/);
  const link = await (await call({ type: 2, data: { name: 'link' } })).json();
  assert.equal(link.data.flags, 64);
  const unk = await (await call({ type: 2, data: { name: 'nope' } })).json();
  assert.equal(unk.data.flags, 64);
});

test('/rewards is private, hides cluster details, and prompts unlinked callers', async () => {
  const res = await (await call({ type: 2, data: { name: 'rewards' }, member: { user: { id: ME } } })).json();
  assert.equal(res.data.flags, 64);
  const e = res.data.embeds[0];
  assert.match(e.title, /draft/);
  assert.match(e.fields[0].value, /1000 BOING/);
  assert.match(e.fields[0].value, /funding review/);
  assert.doesNotMatch(JSON.stringify(e), /0xdead/);
  const unl = await (await call({ type: 2, data: { name: 'rewards' }, member: { user: { id: '333333333333333333' } } })).json();
  assert.equal(unl.data.flags, 64);
  assert.match(unl.data.components[0].components[0].url, /testnet\/passport/);
});

test('builders and command definitions are valid for Discord limits', () => {
  for (const c of COMMANDS) {
    assert.match(c.name, /^[a-z-]{1,32}$/);
    assert.ok(c.description.length <= 100);
  }
  const n = networkEmbed({ site: 'https://boing.network', info: { head_height: 12345, consensus: { validator_count: 4 }, chain_name: 'Boing Testnet' }, rpcUrl: 'x' });
  assert.equal(n.data.embeds[0].fields[0].value, '12,345');
  assert.ok(n.data.components[0].components.length <= 5);
  assert.match(networkEmbed({ site: 'https://boing.network', info: null, rpcUrl: 'x' }).data.embeds[0].title, /unavailable/);
  assert.match(leaderboardEmbed({ site: 'https://boing.network', track: 'user', entries: [] }).data.embeds[0].description, /first/);
  assert.match(passportEmbed({ site: 'https://boing.network', tiers: [], showAccount: true }).data.embeds[0].fields[0].name, /No tiers/);
});
