/**
 * End-to-end test of scripts/quest-rewards-round.mjs against a temp SQLite DB and a fake JSON-RPC node.
 * Run: node --test scripts/quest-rewards-round.test.mjs (needs `npm run build --prefix boing-sdk`).
 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { createServer } from 'node:http';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { merkleRoot, snapshotLeaf } from '../website/functions/api/portal/_lib/passportScore.js';
import { scheduleIdFromReturnData } from './quest-rewards-round.mjs';
import { transactionIdFromSignedTransactionHex } from '../boing-sdk/dist/index.js';

const run = promisify(execFile);
const here = dirname(fileURLToPath(import.meta.url));
const SCRIPT = join(here, 'quest-rewards-round.mjs');
const SECRET = '07'.repeat(32);
const acc = (n) => '0x' + n.toString(16).padStart(2, '0').repeat(32);

function seed(dbPath) {
  const db = new DatabaseSync(dbPath);
  db.exec(readFileSync(join(here, '..', 'website', 'schema.sql'), 'utf8'));
  const now = new Date().toISOString();
  const entries = [];
  // 20 good users (bronze), one gold, one cluster of 5 funded by the same account, one inactive.
  for (let i = 1; i <= 28; i++) {
    const a = acc(i);
    db.prepare('INSERT INTO portal_registrations (account_id_hex, role, created_at, updated_at) VALUES (?, ?, ?, ?)').run(a, 'user', now, now);
    const tier = i === 1 ? 'gold' : 'bronze';
    entries.push({ account_id_hex: a, track: 'user', tier, score: 3 });
    db.prepare('INSERT INTO passport_signals (account_id_hex, tx_sent, active_days, updated_at) VALUES (?, ?, ?, ?)').run(a, 5, i === 28 ? 1 : 4, now);
    // Verified Discord link from an account made in 2020 (snowflake = ms since 2015 << 22).
    const discordId = (((BigInt(Date.parse('2020-01-01')) - 1420070400000n) << 22n) + BigInt(i)).toString();
    db.prepare('INSERT INTO discord_links (account_id_hex, discord_id, linked_at, guild_joined_at) VALUES (?, ?, ?, ?)').run(a, discordId, now, '2020-06-01T00:00:00Z');
    const cluster = i >= 21 && i <= 25;
    db.prepare('INSERT INTO passport_funding (account_id_hex, first_funder, first_funder_is_faucet, updated_at) VALUES (?, ?, ?, ?)')
      .run(a, cluster ? acc(200) : '0xfaucet', cluster ? 0 : 1, now);
  }
  return { db, entries };
}

async function addSnapshot(db, entries) {
  const leaves = [];
  for (const e of entries) leaves.push(await snapshotLeaf(e));
  const root = await merkleRoot(leaves);
  db.prepare('INSERT INTO passport_snapshots (week, merkle_root, rules_version, entries, json, created_at) VALUES (?, ?, ?, ?, ?, ?)')
    .run('2026-W50', root, '1.2.0', entries.length, JSON.stringify({ week: '2026-W50', entries }), new Date().toISOString());
}

function fakeNode() {
  let nonce = 0;
  let nextSchedule = 1;
  const submitted = [];
  const state = { chainId: 6914 };
  const receipts = new Map();
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const { id, method, params } = JSON.parse(body);
      const ok = (result) => res.end(JSON.stringify({ jsonrpc: '2.0', id, result }));
      const err = (message) => res.end(JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32601, message } }));
      res.setHeader('content-type', 'application/json');
      switch (method) {
        case 'boing_getNetworkInfo': return ok({ chain_id: state.chainId });
        case 'boing_getAccount': return ok({ balance: (10n ** 30n).toString(), nonce, stake: '0' });
        case 'boing_simulateTransaction': return ok({ success: true, gas_used: 21000, return_data: '0x', access_list_covers_suggestion: true });
        case 'boing_submitTransaction': {
          const hex = params[0].replace(/^0x/, '');
          const variant = Buffer.from(hex.slice(80, 88), 'hex').readUInt32LE(0);
          const txId = transactionIdFromSignedTransactionHex(params[0]).toLowerCase();
          submitted.push({ variant, txId });
          nonce++;
          const rd = variant === 44 ? '0x' + Buffer.from(new BigUint64Array([BigInt(nextSchedule++)]).buffer).toString('hex') : '0x';
          receipts.set(txId, { tx_id: txId, block_height: 1, tx_index: 0, success: true, gas_used: 21000, return_data: rd, logs: [] });
          return ok({ tx_hash: txId, tx_id: txId });
        }
        case 'boing_getTransactionReceipt': return ok(receipts.get(params[0]) || null);
        default: return err(`unsupported ${method}`);
      }
    });
  });
  return { server, submitted, state };
}

test('scheduleIdFromReturnData reads u64 LE', () => {
  assert.equal(scheduleIdFromReturnData('0x2a00000000000000'), '42');
  assert.equal(scheduleIdFromReturnData('0x'), null);
});

test('prepare → review → set → publish → pay (dry run, execute) → reconcile', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'qr-'));
  const dbPath = join(dir, 'site.sqlite');
  const { db, entries } = seed(dbPath);
  await addSnapshot(db, entries);
  const cli = (...args) => run(process.execPath, [SCRIPT, ...args, '--db', dbPath, '--round', 'r1'], { env: { ...process.env, BOING_DISTRIBUTOR_SECRET_HEX: SECRET } });

  const prep = JSON.parse((await cli('prepare', '--budget', '1000', '--week', '2026-W50')).stdout);
  assert.equal(prep.eligible, 22);
  assert.equal(prep.held, 5);
  assert.equal(prep.ineligible, 1);

  const review = (await cli('review')).stdout.trim().split('\n');
  assert.equal(review[0], 'account_id_hex,status,tiers,amount_boing,reasons');

  await cli('set', '--account', acc(21), '--status', 'eligible', '--note', 'reviewed: family accounts');
  await cli('set', '--account', acc(2), '--status', 'excluded', '--note', 'test');
  const out = join(dir, 'r1.json');
  await cli('publish', '--out', out);
  const pub = JSON.parse(readFileSync(out, 'utf8'));
  assert.ok(pub.items_root.startsWith('0x'));
  assert.equal(pub.items.filter((i) => i.status === 'eligible').length, 22);

  const node = fakeNode();
  await new Promise((r) => node.server.listen(0, r));
  const rpc = `http://127.0.0.1:${node.server.address().port}/`;
  try {
    await assert.rejects(cli('pay', '--rpc', rpc), /appeal window open/);
    const dry = await cli('pay', '--rpc', rpc, '--skip-appeal-window');
    assert.match(dry.stdout, /Dry run/);
    assert.equal(node.submitted.length, 0);

    // Mainnet (the fake node reports 6914) refuses real sends while the rules are a draft.
    await assert.rejects(cli('pay', '--rpc', rpc, '--skip-appeal-window', '--execute'), /not live: publish them/);
    // A test chain (here testnet, 6913, where vesting is on) skips the live-rules and distributor checks:
    // the rehearsal round in docs/QUEST-REWARDS.md.
    node.state.chainId = 6913;
    await assert.rejects(cli('pay', '--rpc', rpc, '--skip-appeal-window', '--execute'), /expected 6914/);
    await cli('pay', '--rpc', rpc, '--skip-appeal-window', '--execute', '--chain-id', '6913');
    // 22 immediate transfers → 2 batches; 22 vesting schedules.
    assert.equal(node.submitted.filter((s) => s.variant === 9).length, 2);
    assert.equal(node.submitted.filter((s) => s.variant === 44).length, 22);

    const rec = JSON.parse((await cli('reconcile', '--rpc', rpc)).stdout);
    assert.equal(rec.still_unpaid, 0);
    const round = db.prepare("SELECT status, distributor_hex FROM payout_rounds WHERE id = 'r1'").get();
    assert.equal(round.status, 'paid');
    const ids = db.prepare("SELECT vesting_schedule_id FROM payout_items WHERE round_id = 'r1' AND status = 'paid'").all().map((r) => Number(r.vesting_schedule_id));
    assert.equal(ids.length, 22);
    assert.deepEqual([...ids].sort((x, y) => x - y), Array.from({ length: 22 }, (_, i) => i + 1));
    const sum = db.prepare("SELECT amount_base FROM payout_items WHERE round_id = 'r1' AND status = 'paid'").all().reduce((s, r) => s + BigInt(r.amount_base), 0n);
    assert.ok(sum <= 1000n * 10n ** 18n);

    const again = await cli('pay', '--rpc', rpc, '--skip-appeal-window', '--execute');
    assert.match(again.stdout, /Round already paid/);
  } catch (e) {
    if (e.stderr) console.error(e.stderr);
    throw e;
  } finally {
    node.server.close();
  }
});
