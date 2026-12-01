import { test } from 'node:test';
import assert from 'node:assert/strict';
import { judgeReceipt, runsLeft } from './canary.mjs';

const wait = { waitedSeconds: 120, maxWaitSeconds: 120 };

test('missing receipt is a stall alert', () => {
  const v = judgeReceipt(null, wait);
  assert.equal(v.ok, false);
  assert.match(v.message, /not included/);
});

test('failed receipt is an alert', () => {
  const v = judgeReceipt({ success: false, block_height: 7, error: 'nonce' }, wait);
  assert.equal(v.ok, false);
  assert.match(v.message, /height 7 but failed: nonce/);
});

test('successful receipt passes', () => {
  const v = judgeReceipt({ success: true, block_height: 42 }, { waitedSeconds: 6, maxWaitSeconds: 120 });
  assert.equal(v.ok, true);
  assert.match(v.message, /height 42/);
});

test('runsLeft divides balance by fee and never divides by zero', () => {
  assert.equal(runsLeft(1000n, 10n), 100n);
  assert.equal(runsLeft(5n, 0n), 5n);
});
