import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { hashHex, verifyChain } from './archive.mjs';

const blk = (height, hash, parent) => ({ hash, header: { height, parent_hash: parent } });

test('hashHex accepts 0x hex, bare hex and byte arrays', () => {
  assert.equal(hashHex('0xAB01'), 'ab01');
  assert.equal(hashHex('ab01'), 'ab01');
  assert.equal(hashHex([171, 1]), 'ab01');
});

test('an unbroken chain passes', () => {
  assert.deepEqual(verifyChain([blk(0, '0x01', '0x00'), blk(1, '0x02', '0x01'), blk(2, '0x03', '0x02')]), []);
});

test('a broken parent link and a gap are reported', () => {
  const p = verifyChain([blk(0, '0x01', '0x00'), blk(1, '0x02', '0x99'), blk(3, '0x03', '0x02')]);
  assert.equal(p.length, 2);
  assert.match(p[0], /block 1 parent_hash/);
  assert.match(p[1], /expected height 2/);
});

test('the recorded testnet fixture verifies as one chain', () => {
  const url = new URL('../../crates/boing-node/tests/fixtures/testnet_blocks.jsonl', import.meta.url);
  const blocks = readFileSync(url, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  assert.ok(blocks.length > 900);
  assert.deepEqual(verifyChain(blocks), []);
});
