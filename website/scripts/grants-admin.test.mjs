import test from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { onRequestPost as register } from '../functions/api/portal/register.js';
import { onRequestPost as login, onRequestDelete as logout } from '../functions/api/grants/admin/session.js';
import { onRequestGet as adminList } from '../functions/api/grants/admin/applications.js';
import { onRequestPost as adminAction } from '../functions/api/grants/admin/action.js';
import { onRequestPost as apply } from '../functions/api/grants/apply.js';
import { grantAlertTarget, grantAlertMessage, sendGrantAlert } from '../functions/api/portal/_lib/grantsAlert.js';
import { boingToBase } from '../functions/api/portal/_lib/grants.js';
import { hashPassword } from '../functions/api/portal/auth/password.js';
import { d1 } from '../../scripts/builder-grants.mjs';
import * as ed from '@noble/ed25519';
import { blake3 } from '@noble/hashes/blake3.js';

const acc = (c) => '0x' + c.repeat(64);
const toHex = (b) => Buffer.from(b).toString('hex');
const ADMIN_SK = new Uint8Array(32).fill(0x0a);
const ADMIN = '0x' + toHex(await ed.getPublicKeyAsync(ADMIN_SK));
const DEV = acc('d');
const CONTRACT = acc('c');
const PW = 'admin password 123';
const DEV_PW = 'dev password 456';
const HOOK = 'https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz_-0123';
const day = 86_400_000;

function setup() {
  const db = new DatabaseSync(':memory:');
  db.exec(readFileSync(new URL('../schema.sql', import.meta.url), 'utf8'));
  const now = new Date().toISOString();
  const reg = db.prepare('INSERT INTO portal_registrations (account_id_hex, role, password_salt, password_hash, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)');
  for (const [a, pw] of [[ADMIN, PW], [DEV, DEV_PW]]) {
    const { saltHex, hashHex } = hashPassword(pw);
    reg.run(a, 'developer', saltHex, hashHex, now, now);
  }
  db.prepare('INSERT INTO portal_dapps (contract_hex, owner_account_hex, name, registered_at) VALUES (?, ?, ?, ?)').run(CONTRACT, DEV, 'Loot', now);
  db.prepare('INSERT INTO passport_signals (account_id_hex, active_days, first_activity_at, updated_at) VALUES (?, ?, ?, ?)')
    .run(DEV, 6, new Date(Date.now() - 40 * day).toISOString(), now);
  return db;
}

const post = (path, body, token) => new Request(`https://boing.network${path}`, {
  method: 'POST',
  headers: { 'content-type': 'application/json', 'cf-connecting-ip': '9.9.9.9', ...(token ? { authorization: `Bearer ${token}` } : {}) },
  body: JSON.stringify(body),
});
// Authorize message signed like Boing Express (Ed25519 over BLAKE3 of the message), with a fresh nonce.
let nonceSeq = 0;
async function adminProof(raw, { action = 'grant_admin', account = ADMIN, sk = ADMIN_SK } = {}) {
  const origin = 'https://boing.network';
  const nonce = `n${++nonceSeq}_${Date.now()}`;
  raw.prepare('INSERT INTO portal_auth_nonces (nonce, origin, created_at, expires_at) VALUES (?, ?, ?, ?)')
    .run(nonce, origin, new Date().toISOString(), new Date(Date.now() + 60_000).toISOString());
  const message = `Authorize Boing Portal\nAction: ${action}\nAccount: ${account}\nOrigin: ${origin}\nTimestamp: ${new Date().toISOString()}\nNonce: ${nonce}`;
  const signature = '0x' + toHex(await ed.signAsync(blake3(new TextEncoder().encode(message)), sk));
  return { message, signature };
}

const get = (path, token) => new Request(`https://boing.network${path}`, { headers: token ? { authorization: `Bearer ${token}` } : {} });

const appBody = {
  applicant_account_hex: DEV, contract_hex: CONTRACT, project_name: 'Dungeon Loot',
  summary: 'A browser dungeon crawler with tradeable loot items on Boing.', plan: 'We will build '.repeat(20),
  contact: 'discord: dev', repo_url: 'https://github.com/dev/dungeon-loot', tier: 'small', amount_boing: '20000',
  accept_rules: true, password: DEV_PW,
};

test('alert target and message', () => {
  assert.equal(grantAlertTarget({}), null);
  assert.equal(grantAlertTarget({ GRANTS_ALERT_WEBHOOK_URL: 'https://evil.example/api/webhooks/1/x' }), null);
  assert.equal(grantAlertTarget({ GRANTS_ALERT_WEBHOOK_URL: HOOK }).kind, 'webhook');
  assert.equal(grantAlertTarget({ DISCORD_BOT_TOKEN: 't', GRANTS_ALERT_CHANNEL_ID: '123456789012345678' }).kind, 'bot');
  const m = grantAlertMessage({
    id: 7,
    app: { ...appBody, amount_base: boingToBase('20000').toString(), demo_url: null },
    flags: [{ code: 'shared_funder' }],
  });
  assert.deepEqual(m.allowed_mentions, { parse: [] });
  assert.match(m.embeds[0].url, /\/build\/grants\/admin#7$/);
  const text = JSON.stringify(m);
  assert.match(text, /shared first funder/);
  assert.doesNotMatch(text, /discord: dev|We will build/);
});

test('sendGrantAlert uses the bot token for a channel and never throws', async () => {
  let seen;
  const r = await sendGrantAlert({ DISCORD_BOT_TOKEN: 'tok', GRANTS_ALERT_CHANNEL_ID: '123456789012345678' }, { content: 'x' },
    async (url, init) => { seen = { url, init }; return new Response('{}', { status: 200 }); });
  assert.equal(r.sent, true);
  assert.equal(seen.url, 'https://discord.com/api/v10/channels/123456789012345678/messages');
  assert.equal(seen.init.headers.authorization, 'Bot tok');
  assert.deepEqual(await sendGrantAlert({ GRANTS_ALERT_WEBHOOK_URL: HOOK }, {}, async () => { throw new Error('down'); }), { sent: false, reason: 'network' });
  assert.deepEqual(await sendGrantAlert({}, {}), { sent: false, reason: 'not_configured' });
});

test('apply sends the alert; admin signs in, reviews, approves, records payment', async () => {
  const raw = setup();
  const hooks = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    if (String(url).startsWith('https://discord.com/')) { hooks.push(JSON.parse(init.body)); return new Response(null, { status: 204 }); }
    return Response.json({ jsonrpc: '2.0', id: 1, result: { bytecode: '0x00', code_hash: '0x' + '1'.repeat(64), size: 1 } });
  };
  try {
    const env = { DB: d1(raw), GRANTS_ADMIN_ACCOUNTS: `${ADMIN}, 0xnotvalid`, GRANTS_ALERT_WEBHOOK_URL: HOOK };
    const waits = [];
    let res = await apply({ env, request: post('/api/grants/apply', appBody), waitUntil: (p) => waits.push(p) });
    assert.equal(res.status, 200, JSON.stringify(await res.clone().json()));
    await Promise.all(waits);
    assert.equal(hooks.length, 1);
    assert.equal(hooks[0].content, 'New builder grant application #1');

    // Sign-in: not configured, non-admin, the admin's (correct) portal password, wrong action, then a signature.
    res = await login({ env: { DB: env.DB }, request: post('/api/grants/admin/session', { account_id_hex: ADMIN, ...(await adminProof(raw)) }) });
    assert.equal(res.status, 503);
    res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: DEV, password: DEV_PW }) });
    assert.equal(res.status, 401);
    res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: ADMIN, password: PW }) });
    assert.equal(res.status, 401, 'a portal password never opens the admin page');
    res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: ADMIN, ...(await adminProof(raw, { action: 'grant_apply' })) }) });
    assert.equal(res.status, 401);
    assert.equal(raw.prepare('SELECT COUNT(*) AS c FROM grant_admin_sessions').get().c, 0);
    res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: ADMIN.slice(2), ...(await adminProof(raw)) }) });
    const s = await res.json();
    assert.equal(res.status, 200);
    assert.match(s.token, /^[0-9a-f]{64}$/);
    assert.equal(res.headers.get('cache-control'), 'no-store');
    const stored = raw.prepare('SELECT token_hash FROM grant_admin_sessions').get();
    assert.notEqual(stored.token_hash, s.token);

    // Admin endpoints need the token.
    assert.equal((await adminList({ env, request: get('/api/grants/admin/applications') })).status, 401);
    assert.equal((await adminList({ env, request: get('/api/grants/admin/applications', 'f'.repeat(64)) })).status, 401);
    let list = await (await adminList({ env, request: get('/api/grants/admin/applications', s.token) })).json();
    assert.equal(list.applications.length, 1);
    assert.deepEqual(list.applications[0].flags, ['funding_not_indexed']);
    assert.equal(list.summary.applications.in_review, 1);

    let detail = await (await adminList({ env, request: get('/api/grants/admin/applications?id=1', s.token) })).json();
    assert.equal(detail.application.contact, 'discord: dev');
    assert.equal(detail.application.flags[0].code, 'funding_not_indexed');

    const act = (b) => adminAction({ env, request: post('/api/grants/admin/action', b, s.token) });
    res = await act({ action: 'decide', id: 1, status: 'approved', amount_boing: '30000' });
    assert.equal(res.status, 400);
    assert.match((await res.json()).message, /tier maximum/);
    res = await act({ action: 'decide', id: 1, status: 'approved', amount_boing: '20,000', note: 'played it' });
    const d = await res.json();
    assert.equal(res.status, 200, JSON.stringify(d));
    assert.equal(d.by, ADMIN);
    assert.deepEqual(d.milestones.map((m) => m.amount_boing), ['2000', '6000', '12000']);

    detail = await (await adminList({ env, request: get('/api/grants/admin/applications?id=1', s.token) })).json();
    const ms = detail.application.milestones;
    assert.deepEqual(ms.map((m) => m.status), ['approved', 'pending', 'pending']);
    assert.equal(ms[0].pay_plan.beneficiary, DEV);
    assert.equal(ms[0].pay_plan.amount, boingToBase('2000').toString());
    assert.equal(ms[1].pay_plan, undefined);

    res = await act({ action: 'paid', id: 1, milestone_id: 'testnet', tx_hash: 'bad', schedule_id: '3' });
    assert.equal(res.status, 400);
    res = await act({ action: 'paid', id: 1, milestone_id: 'testnet', tx_hash: '0x' + 'e'.repeat(64), schedule_id: '3' });
    assert.equal(res.status, 200);
    res = await act({ action: 'milestone', id: 1, milestone_id: 'mainnet', op: 'approve', evidence: 'deployed' });
    assert.equal((await res.json()).status, 'approved');
    res = await act({ action: 'decide', id: 1, status: 'declined' });
    assert.equal(res.status, 409);

    await logout({ env, request: new Request('https://boing.network/api/grants/admin/session', { method: 'DELETE', headers: { authorization: `Bearer ${s.token}` } }) });
    assert.equal((await adminList({ env, request: get('/api/grants/admin/applications', s.token) })).status, 401);

    // Removing an account from GRANTS_ADMIN_ACCOUNTS ends its access.
    res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: ADMIN, ...(await adminProof(raw)) }) });
    const s2 = await res.json();
    const env2 = { ...env, GRANTS_ADMIN_ACCOUNTS: acc('b') };
    assert.equal((await adminList({ env: env2, request: get('/api/grants/admin/applications', s2.token) })).status, 403);
  } finally {
    globalThis.fetch = realFetch;
  }
});

// Regression for the grants admin takeover: anyone can create a portal registration (with a password) for an
// account that has none, without proving they own it. Before the fix that password opened the admin page.
test('a squatted portal password does not open the grants admin page', async () => {
  const raw = new DatabaseSync(':memory:');
  raw.exec(readFileSync(new URL('../schema.sql', import.meta.url), 'utf8'));
  const env = { DB: d1(raw), GRANTS_ADMIN_ACCOUNTS: ADMIN };
  const r = await register({ env, request: post('/api/portal/register', { account_id_hex: ADMIN, role: 'user', password: 'attacker-pass-1' }) });
  assert.equal(r.status, 200, 'registration of someone else\'s account needs no proof (pre-existing design)');
  const res = await login({ env, request: post('/api/grants/admin/session', { account_id_hex: ADMIN, password: 'attacker-pass-1' }) });
  assert.equal(res.status, 401, JSON.stringify(await res.clone().json()));
  assert.equal(raw.prepare('SELECT COUNT(*) AS c FROM grant_admin_sessions').get().c, 0);
});
