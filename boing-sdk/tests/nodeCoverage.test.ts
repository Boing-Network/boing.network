import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import { encodeTransactionPayload, PayloadVariant, type TransactionPayloadInput } from '../src/bincode.js';
import { BoingClient } from '../src/client.js';

const id = new Uint8Array(32).fill(17);
// Structurally valid empty evidence for wire tests only. Each vote ends
// with a length-prefixed 64-byte signature. These are not valid attestations.
function votes(prefix: number) {
  const vote = new Uint8Array(prefix + 8 + 64);
  vote[prefix] = 64;
  return new Uint8Array([...vote, ...vote]);
}
const cases: TransactionPayloadInput[] = [
  { kind: 'transfer', to: id, amount: 7n },
  { kind: 'contractCall', contract: id, calldata: id },
  { kind: 'contractDeploy', bytecode: id, create2Salt: id },
  { kind: 'contractDeployWithPurpose', bytecode: id, purposeCategory: 'abc', descriptionHash: id, create2Salt: id },
  { kind: 'contractDeployWithPurposeAndMetadata', bytecode: id, purposeCategory: 'abc', descriptionHash: id, assetName: 'abc', assetSymbol: 'abc', create2Salt: id },
  { kind: 'bond', amount: 7n },
  { kind: 'unbond', amount: 7n },
  { kind: 'claimUnbond' },
  { kind: 'qaPoolVote', subject: id, vote: 'allow' },
  { kind: 'batch', calls: [{ kind: 'transfer', to: id, amount: 7n }] },
  { kind: 'validatorRegister', nodeId: id, nodeSignature: new Uint8Array(64) },
  { kind: 'validatorDeregister', nodeId: id },
  { kind: 'validatorUnjail', nodeId: id },
  { kind: 'nameCommit', commitment: id },
  { kind: 'nameRegister', name: 'abc', salt: id, target: id, years: 1 },
  { kind: 'nameRenew', name: 'abc', years: 1 },
  { kind: 'nameTransfer', name: 'abc', newOwner: id },
  { kind: 'nameSetTarget', name: 'abc', target: id },
  { kind: 'nameSetPrimary', name: 'abc' },
  { kind: 'nameRelease', name: 'abc' },
  { kind: 'contractCallWithValue', contract: id, calldata: id, value: 7n },
  { kind: 'putBlob', retention: { kind: 'prunable', ttlBlocks: 3n }, contentType: 'abc', data: id },
  { kind: 'blobAnnounce', blobId: id, size: 2, retention: { kind: 'prunable', ttlBlocks: 3n }, contentType: 'abc' },
  { kind: 'renewMediaBlobPin', blobId: id, size: 2, extendBlocks: 3n },
  { kind: 'payBlobSample', blobId: id, chunkIndex: 2, chunkCount: 2 },
  { kind: 'registerBlobSampleOffer', blobId: id, chunkIndex: 2, chunkCount: 2, askFee: 7n, expiresAtHeight: 3n },
  { kind: 'settleBlobSampleMatch', blobId: id, chunkIndex: 2, chunkCount: 2, provider: id },
  { kind: 'cancelBlobSampleOffer', blobId: id, chunkIndex: 2 },
  { kind: 'challengeBlobSampleServe', blobId: id, chunkIndex: 2, chunkCount: 2, provider: id },
  { kind: 'respondBlobSampleServe', blobId: id, chunkIndex: 2, chunkCount: 2, challenger: id, chunkHash: id, chunksRoot: id, siblings: [id] },
  { kind: 'submitSlashAppeal', slashId: 3n, evidence: id },
  { kind: 'resolveSlashAppeal', appealId: 3n, approved: true },
  { kind: 'resolveSlashAppealAttested', appealId: 3n, approved: true, ballotSignature: new Uint8Array(64) },
  { kind: 'resolveSlashAppealBlsAggregate', appealId: 3n, approved: true, signerBitset: id, aggregateSignature: new Uint8Array(96), signerBlsPubkeys: [new Uint8Array(48)] },
  { kind: 'grantBlobDownload', blobId: id, grantee: id },
  { kind: 'revokeBlobDownload', blobId: id, grantee: id },
  { kind: 'reportEquivocation', evidence: votes(72) },
  { kind: 'governancePropose', targetKey: 'abc', targetValue: id },
  { kind: 'governanceVote', proposalId: 3n, approve: true },
  { kind: 'governanceAdvanceCooling', proposalId: 3n },
  { kind: 'reportLiveness', evidence: new Uint8Array(52) },
  { kind: 'bridgeLockToBase', amount: 7n, destChainId: 3n, destRecipient: new Uint8Array(20) },
  { kind: 'bridgeClaimFromBase', amount: 7n, sourceChainId: 3n, burnId: id, burnNonce: 3n, recipient: id, evidence: new Uint8Array(40) },
  { kind: 'reportEquivocationV2', evidence: votes(92) },
  { kind: 'vestingCreate', beneficiary: id, amount: 7n, firstUnlockTime: 3n, periodSecs: 3n, periodCount: 2 },
  { kind: 'vestingClaim', scheduleId: 3n },
  { kind: 'multisigCreate', owners: [id], threshold: 1 },
  { kind: 'multisigPropose', multisig: id, action: { kind: 'transfer', to: id, amount: 7n }, expiresAt: 3n },
  { kind: 'multisigApprove', multisig: id, proposalId: 3n, actionHash: id },
  { kind: 'reportLivenessV2', evidence: new Uint8Array(40) },
  { kind: 'bridgeSetAttestor', attestor: id },
];

const read = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8');

it('tracks the node payload order and shared SDK bytes, including opaque evidence', () => {
  const rust = read('../../crates/boing-primitives/src/types.rs').split('pub enum TransactionPayload {')[1].split(/\r?\n}/)[0];
  const names = [...rust.matchAll(/^    (\w+)(?: \{|,)/gm)].map(m => m[1]);
  const vectors = JSON.parse(read('../../docs/fixtures/sdk-payloads.json'));
  expect(Object.keys(PayloadVariant)).toEqual(names);
  expect(Object.keys(vectors)).toEqual(names);
  expect(cases).toHaveLength(names.length);
  cases.forEach((payload, i) => {
    const encoded = Buffer.from(encodeTransactionPayload(payload));
    expect(encoded.readUInt32LE()).toBe(i);
    expect(encoded.toString('hex'), names[i]).toBe(vectors[names[i]]);
  });
});

it('covers the entire node method list in both clients', () => {
  const methods = (s: string) => [...new Set(s.match(/boing_[A-Za-z0-9]+/g))].sort();
  const node = methods(read('../../crates/boing-node/src/rpc.rs').split('const BOING_RPC_SUPPORTED_METHODS')[1].split('];')[0]);
  expect(node.length).toBeGreaterThan(0);
  for (const code of [read('../src/client.ts'), ['BoingRpcClient', 'NodeMethods'].map(name =>
    read('../../boing-sdk-dotnet/src/Boing.Sdk/' + name + '.cs')).join('\n')]) {
    const calls = [...code.matchAll(/(?:this\.request(?:Once)?(?:<[^()]+?>)?|(?:Call|Invoke)Async)\(\s*['"](boing_\w+)['"]/g)];
    expect(methods(calls.map(m => m[1]).join(' '))).toEqual(node);
  }
});

it('sends exact governance, blob and BLS parameters without live writes', async () => {
  const calls: unknown[] = [];
  const client = new BoingClient({ baseUrl: 'https://example.invalid/', fetch: async (_, init) => {
    const { method, params, id } = JSON.parse(String(init?.body));
    calls.push([method, params]);
    return Response.json({ jsonrpc: '2.0', id, result: null });
  } });
  const address = '0x' + '11'.repeat(32);
  const aggregate = { message: address, aggregate: 'a', accountIds: [address] };
  const resolve = { appealId: 7, approved: false, signerBitset: '0x01', aggregate: 'a' };
  await client.governanceListProposals();
  await client.governanceGetProposal(2);
  await client.governancePropose('qa_registry', '{}');
  await client.governanceVote(2, address, false, 2n ** 80n);
  await client.governanceAdvanceCooling(2);
  await client.governanceAdvanceExecution(2);
  await client.governanceExecute(2);
  await client.getBlobAccess(id);
  await client.listBlsDualKeys();
  await client.registerBlsDualKey(address, 'pk', 'pop', 6913n);
  await client.verifyBlsAggregate(aggregate);
  await client.verifyBlsAggregateResolve(resolve);
  await expect(client.governanceGetProposal(2 ** 53)).rejects.toThrow();
  await expect(client.registerBlsDualKey(address, 'pk', 'pop', -1n)).rejects.toThrow();
  await expect(client.governanceVote(2, address, true, 1n << 128n)).rejects.toThrow();
  expect(calls).toEqual([
    ['boing_governanceListProposals', []],
    ['boing_governanceGetProposal', [2]],
    ['boing_governancePropose', ['qa_registry', '{}']],
    ['boing_governanceVote', [2, address, false, '1208925819614629174706176']],
    ['boing_governanceAdvanceCooling', [2]],
    ['boing_governanceAdvanceExecution', [2]],
    ['boing_governanceExecute', [2]],
    ['boing_getBlobAccess', [address]],
    ['boing_listBlsDualKeys', []],
    ['boing_registerBlsDualKey', [address, 'pk', 'pop', '6913']],
    ['boing_verifyBlsAggregate', [aggregate]],
    ['boing_verifyBlsAggregateResolve', [resolve]],
  ]);
});

it('does not automatically replay an operator mutation after an ambiguous failure', async () => {
  let attempts = 0;
  const client = new BoingClient({
    baseUrl: 'https://example.invalid/', maxRetries: 3, retryBaseDelayMs: 0,
    fetch: async () => {
      attempts++;
      return new Response('Unavailable', { status: 503 });
    },
  });
  await expect(client.governancePropose('qa_registry', '{}')).rejects.toThrow();
  expect(attempts).toBe(1);
});
