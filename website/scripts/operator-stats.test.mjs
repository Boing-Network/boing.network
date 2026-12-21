import test from 'node:test';
import assert from 'node:assert/strict';
import { onRequestGet, statsFor } from '../functions/api/portal/operator-stats.js';
const id = c => '0x' + c.repeat(64);
const row = count => ({ count, first:'2026-01-01T00:00:00Z', last:'2026-01-03T00:00:00Z' });
const sample = { counts: { [id('a')]:row(1), [id('b')]:row(2), [id('c')]:row(3), [id('d')]:row(1) },
  owners:{ [id('b')]:id('a') }, end:7, updated:new Date().toISOString() };
function request(account, index=sample) {
  const env = { DB:{ prepare:()=>({ first:async()=>({ payload:JSON.stringify(index) }) }) } };
  return onRequestGet({ env, request:new Request('https://example.org/?account_id_hex='+account) });
}
test('group owners, accept uppercase and validator aliases, rank ties equally', async()=>{
  const r = await (await request('B'.repeat(64))).json();
  assert.equal(r.blocks_proposed,3);
  assert.equal(r.rank,1);
  assert.equal(r.total_operators,3);
  assert.equal(statsFor(sample,id('c')).rank,1);
  assert.equal(statsFor(sample,id('d')).rank,3);
});
test('real zero is distinct from unavailable or stale data', async()=>{
  assert.equal((await (await request(id('e'))).json()).blocks_proposed,0);
  for (const bad of [null,{...sample,end:8},{...sample,updated:'2001-01-01'}]) {
    assert.equal((await request(id('a'),bad)).status,503);
  }
  assert.equal((await request(id('z'))).status,400);
});
