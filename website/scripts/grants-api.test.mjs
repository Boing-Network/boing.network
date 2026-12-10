import test from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync } from 'node:fs';
import { onRequestPost as apply } from '../functions/api/grants/apply.js';
import { onRequestGet as list } from '../functions/api/grants/applications.js';
import { GRANTS_RULES } from '../functions/api/portal/_lib/grants.js';
import { hashPassword } from '../functions/api/portal/auth/password.js';

/** Minimal D1-style wrapper over node:sqlite. */
function d1(db) {
  return {
    prepare(sql) {
      const make = (args) => ({
        bind: (...a) => make(a),
        first: async () => db.prepare(sql).get(...args) ?? null,
        all: async () => ({ results: db.prepare(sql).all(...args) }),
        run: async () => {
          const r = db.prepare(sql).run(...args);
          return { meta: { changes: Number(r.changes), last_row_id: Number(r.lastInsertRowid) } };
        },
      });
      return make([]);
    },
  };
}

const acc = (c) => '0x' + c.repeat(64);
const DEV = acc('a');
const CONTRACT = acc('c');
const PASSWORD = 'correct horse battery';
const day = 86_400_000;

function setup() {
  const db = new DatabaseSync(':memory:');
  db.exec(readFileSync(new URL('../schema.sql', import.meta.url), 'utf8'));
  const now = new Date().toISOString();
  const { saltHex, hashHex } = hashPassword(PASSWORD);
  db.prepare('INSERT INTO portal_registrations (account_id_hex, role, password_salt, password_hash, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)')
    .run(DEV, 'developer', saltHex, hashHex, now, now);
  db.prepare('INSERT INTO portal_dapps (contract_hex, owner_account_hex, name, registered_at) VALUES (?, ?, ?, ?)').run(CONTRACT, DEV, 'Loot', now);
  db.prepare('INSERT INTO passport_signals (account_id_hex, active_days, first_activity_at, updated_at) VALUES (?, ?, ?, ?)')
    .run(DEV, 6, new Date(Date.now() - 40 * day).toISOString(), now);
  return db;
}

const body = (o = {}) => ({
  applicant_account_hex: DEV,
  contract_hex: CONTRACT,
  project_name: 'Dungeon Loot',
  summary: 'A browser dungeon crawler with tradeable loot items on Boing.',
  plan: 'We will build '.repeat(20),
  contact: 'discord: dev',
  repo_url: 'https://github.com/dev/dungeon-loot',
  tier: 'small',
  amount_boing: '20000',
  accept_rules: true,
  password: PASSWORD,
  ...o,
});

const req = (b) => new Request('https://boing.network/api/grants/apply', {
  method: 'POST', headers: { 'content-type': 'application/json', 'cf-connecting-ip': '1.2.3.4' }, body: JSON.stringify(b),
});

let hasCode = true;
const realFetch = globalThis.fetch;
test.before(() => {
  globalThis.fetch = async (_url, init) => {
    const { method } = JSON.parse(init.body);
    assert.equal(method, 'boing_getContractCode');
    return Response.json({ jsonrpc: '2.0', id: 1, result: hasCode ? { bytecode: '0x00', code_hash: '0x' + '1'.repeat(64), size: 1 } : null });
  };
});
test.after(() => { globalThis.fetch = realFetch; GRANTS_RULES.applications_open = true; });

test('closed rules refuse applications', async () => {
  GRANTS_RULES.applications_open = false;
  const env = { DB: d1(setup()) };
  const res = await apply({ env, request: req(body()) });
  assert.equal(res.status, 403);
  assert.equal((await res.json()).error_code, 'applications_closed');
});

test('apply: validation, ownership, checks, store, list', async () => {
  GRANTS_RULES.applications_open = true;
  const raw = setup();
  const env = { DB: d1(raw) };

  let res = await apply({ env, request: req(body({ amount_boing: '999999' })) });
  assert.equal(res.status, 400);

  res = await apply({ env, request: req(body({ password: 'wrong password' })) });
  assert.equal(res.status, 401);

  hasCode = false;
  res = await apply({ env, request: req(body()) });
  assert.equal(res.status, 422);
  assert.deepEqual((await res.json()).failures.map((f) => f.code), ['no_bytecode']);
  hasCode = true;

  res = await apply({ env, request: req(body()) });
  const ok = await res.json();
  assert.equal(res.status, 200, JSON.stringify(ok));
  assert.equal(ok.status, 'in_review');
  const row = raw.prepare('SELECT * FROM grant_applications WHERE id = ?').get(ok.id);
  assert.equal(row.applicant_account_hex, DEV);
  assert.equal(row.code_hash, '0x' + '1'.repeat(64));
  assert.deepEqual(JSON.parse(row.checks).flags.map((f) => f.code), ['funding_not_indexed']);

  res = await apply({ env, request: req(body()) });
  assert.equal(res.status, 422);
  assert.deepEqual((await res.json()).failures.map((f) => f.code), ['open_application', 'contract_has_application']);

  const mine = await (await list({ env, request: new Request(`https://boing.network/api/grants/applications?account_id_hex=${DEV}`) })).json();
  assert.equal(mine.applications.length, 1);
  assert.equal(mine.applications[0].amount_boing, '20000');
  assert.equal('contact' in mine.applications[0], false);
  const pub = await (await list({ env, request: new Request('https://boing.network/api/grants/applications') })).json();
  assert.equal(pub.applications.length, 0);
});
