import test from 'node:test';
import assert from 'node:assert/strict';
import { healthProblems } from './mainnet-beta-probe.mjs';

const healthy = {
  ok: true,
  chain_id: 6914,
  peer_count: 1,
  head_height: 10,
  liveness_slash_activation_height: null,
  bridge_activation_height: null,
  governance_consensus_tx_activation_height: null,
  blake3_opcode_activation_height: 0,
  equivocation_slash_activation_height: 18446744073709551615,
};

test('healthy mainnet beta passes', () => {
  assert.deepEqual(healthProblems(healthy), []);
  assert.deepEqual(healthProblems({ ...healthy, equivocation_slash_activation_height: null }), []);
});

test('flags identity, peers, drift and height regressions', () => {
  assert.match(healthProblems({ ...healthy, chain_id: 6913 }).join(), /chain_id/);
  assert.match(healthProblems({ ...healthy, peer_count: 0 }).join(), /peer_count/);
  assert.match(healthProblems({ ...healthy, bridge_activation_height: 5 }).join(), /bridge_activation_height/);
  assert.match(healthProblems({ ...healthy, equivocation_slash_activation_height: 100 }).join(), /equivocation/);
  assert.match(healthProblems({ ...healthy, blake3_opcode_activation_height: null }).join(), /blake3/);
  assert.match(healthProblems({ ...healthy, blake3_opcode_activation_height: 5 }).join(), /blake3/);
  assert.match(healthProblems(healthy, { minHeight: 11 }).join(), /head_height/);
  assert.match(healthProblems({ ...healthy, ok: false }).join(), /ok/);
});
