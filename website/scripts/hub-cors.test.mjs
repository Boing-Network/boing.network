import test from 'node:test';
import assert from 'node:assert/strict';
import { onRequest } from '../functions/api/_middleware.js';

const req = (method, origin) =>
  new Request('https://boing.network/api/portal/me?account_id_hex=0x00', {
    method,
    headers: origin ? { Origin: origin } : {},
  });
const ctx = (request) => ({ request, next: async () => Response.json({ ok: true }) });

test('answers a Hub preflight without calling the handler', async () => {
  let called = false;
  const res = await onRequest({ request: req('OPTIONS', 'tauri://localhost'), next: async () => { called = true; return new Response(); } });
  assert.equal(res.status, 204);
  assert.equal(res.headers.get('Access-Control-Allow-Origin'), 'tauri://localhost');
  assert.match(res.headers.get('Access-Control-Allow-Methods'), /POST/);
  assert.equal(called, false);
});

test('adds CORS headers for each Hub origin', async () => {
  for (const origin of ['tauri://localhost', 'http://tauri.localhost', 'https://tauri.localhost']) {
    const res = await onRequest(ctx(req('GET', origin)));
    assert.equal(res.headers.get('Access-Control-Allow-Origin'), origin);
    assert.equal(res.headers.get('Access-Control-Allow-Credentials'), null);
    assert.deepEqual(await res.json(), { ok: true });
  }
});

test('leaves other origins and same-origin requests alone', async () => {
  for (const origin of ['https://evil.example', 'https://boing.network', null]) {
    const res = await onRequest(ctx(req('GET', origin)));
    assert.equal(res.headers.get('Access-Control-Allow-Origin'), null);
  }
  let called = false;
  const pre = await onRequest({ request: req('OPTIONS', 'https://evil.example'), next: async () => { called = true; return new Response(null, { status: 405 }); } });
  assert.equal(called, true);
  assert.equal(pre.headers.get('Access-Control-Allow-Origin'), null);
});
