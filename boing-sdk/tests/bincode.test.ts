import { describe, expect, it } from 'vitest';
import * as ed25519 from '@noble/ed25519';
import {
  encodeAccessList,
  encodeSignedTransaction,
  encodeTransactionPayload,
  multisigActionHash,
  signableTransactionHash,
  VESTING_MONTH_SECS,
} from '../src/bincode.js';
import { bytesToHex, hexToBytes } from '../src/hex.js';
import { multisigAccountId, signTransactionInput } from '../src/transactionBuilder.js';

/** From `cargo run -p boing-primitives --example dump_bincode` (deterministic ed25519 seed). */
const GOLDEN = {
  transferPayload:
    '00000000010101010101010101010101010101010101010101010101010101010101010164000000000000000000000000000000',
  contractCall:
    '0100000001010101010101010101010101010101010101010101010101010101010101010300000000000000010203',
  contractDeploy: '020000000200000000000000dead00',
  bond: '0500000001000000000000000000000000000000',
  unbond: '0600000002000000000000000000000000000000',
  claimUnbond: '07000000',
  qaPoolVote:
    '08000000030303030303030303030303030303030303030303030303030303030303030300000000',
  deployWithPurpose:
    '030000000100000000000000ab040000000000000064656669012000000000000000cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc00',
  deployWithMeta:
    '040000000100000000000000ef04000000000000006d656d6500010500000000000000546f6b656e010300000000000000544b4e00',
  vestingCreate:
    '2c000000040404040404040404040404040404040404040404040404040404040404040400000011415e9ca33b4c00000000000000d2496b00000000722028000000000024000000',
  vestingClaim: '2d0000000700000000000000',
  // From crates/boing-primitives/src/multisig.rs `sdk_golden_vectors`.
  multisigCreate: '2e00000002000000000000000101010101010101010101010101010101010101010101010101010101010101020202020202020202020202020202020202020202020202020202020202020202',
  multisigProposeTransfer: '2f00000003030303030303030303030303030303030303030303030303030303030303030000000004040404040404040404040404040404040404040404040404040404040404040500000000000000000000000000000000d2496b00000000',
  multisigProposeSetOwners: '2f000000030303030303030303030303030303030303030303030303030303030303030301000000010000000000000005050505050505050505050505050505050505050505050505050505050505050100d2496b00000000',
  multisigApprove:
    '30000000030303030303030303030303030303030303030303030303030303030303030307000000000000000606060606060606060606060606060606060606060606060606060606060606',
  multisigTransferActionHash: 'bf3c7af09bd98ba88e97a0e81a72f8c5765d82f903713ab4b77b9478a9d4de12',
  multisigAccount: '0x39907b3a3d18f446d43ce69140ecd1d6cdd7e0125fed524846dbc197233d345d',
  accessListEmpty: '00000000000000000000000000000000',
  signableHash: 'd12d13301b15a8bc8284e74e77a3f33d44c4103cdf88e6bb27742a4c475e05c4',
  signedTx:
    '070000000000000010afc921830e3e1027d35ef863ffd726278ca6f789ce71dcccd1af7984ee1de8000000000202020202020202020202020202020202020202020202020202020202020202090000000000000000000000000000000000000000000000000000000000000040000000000000008774b633e4c0bda025ce289aac37d52c50e225ce41184846f7283deb8c8c54d693284137c26c9b22b61130c84449ea7b7edc5b4fe599fa60351d81b44afc6f03',
};

const DETERMINISTIC_SEED = hexToBytes(
  '0x9d61b19deffd5a60ba844af492ec2cc44449c5697b326091a2b8c7304ee93770',
);

describe('bincode golden vectors (boing-primitives)', () => {
  it('encodes Transfer payload', () => {
    const p = encodeTransactionPayload({
      kind: 'transfer',
      to: new Uint8Array(32).fill(1),
      amount: 100n,
    });
    expect(Buffer.from(p).toString('hex')).toBe(GOLDEN.transferPayload);
  });

  it('encodes ContractCall payload', () => {
    const p = encodeTransactionPayload({
      kind: 'contractCall',
      contract: new Uint8Array(32).fill(1),
      calldata: new Uint8Array([1, 2, 3]),
    });
    expect(Buffer.from(p).toString('hex')).toBe(GOLDEN.contractCall);
  });

  it('encodes VestingCreate / VestingClaim payloads', () => {
    const create = encodeTransactionPayload({
      kind: 'vestingCreate',
      beneficiary: new Uint8Array(32).fill(4),
      amount: 360_000n * 10n ** 18n,
      firstUnlockTime: 1_800_000_000n,
      periodSecs: VESTING_MONTH_SECS,
      periodCount: 36,
    });
    expect(Buffer.from(create).toString('hex')).toBe(GOLDEN.vestingCreate);
    const claim = encodeTransactionPayload({ kind: 'vestingClaim', scheduleId: 7n });
    expect(Buffer.from(claim).toString('hex')).toBe(GOLDEN.vestingClaim);
    expect(() =>
      encodeTransactionPayload({
        kind: 'vestingCreate',
        beneficiary: new Uint8Array(32).fill(4),
        amount: 1n,
        firstUnlockTime: 0n,
        periodSecs: 0n,
        periodCount: 0,
      }),
    ).toThrow(/periodCount/);
  });

  it('encodes multisig payloads and derives the multisig account', () => {
    const hex = (b: Uint8Array) => Buffer.from(b).toString('hex');
    const acct = (n: number) => new Uint8Array(32).fill(n);
    expect(
      hex(encodeTransactionPayload({ kind: 'multisigCreate', owners: [acct(1), acct(2)], threshold: 2 })),
    ).toBe(GOLDEN.multisigCreate);
    expect(
      hex(
        encodeTransactionPayload({
          kind: 'multisigPropose',
          multisig: acct(3),
          action: { kind: 'transfer', to: acct(4), amount: 5n },
          expiresAt: 1_800_000_000n,
        }),
      ),
    ).toBe(GOLDEN.multisigProposeTransfer);
    expect(
      hex(
        encodeTransactionPayload({
          kind: 'multisigPropose',
          multisig: acct(3),
          action: { kind: 'setOwners', owners: [acct(5)], threshold: 1 },
          expiresAt: 1_800_000_000n,
        }),
      ),
    ).toBe(GOLDEN.multisigProposeSetOwners);
    expect(
      hex(
        encodeTransactionPayload({
          kind: 'multisigApprove',
          multisig: acct(3),
          proposalId: 7n,
          actionHash: new Uint8Array(32).fill(6),
        }),
      ),
    ).toBe(GOLDEN.multisigApprove);
    expect(hex(multisigActionHash({ kind: 'transfer', to: acct(4), amount: 5n }))).toBe(
      GOLDEN.multisigTransferActionHash,
    );
    expect(
      hex(encodeTransactionPayload({ kind: 'bridgeSetAttestor', attestor: acct(7) })),
    ).toBe('32000000' + '07'.repeat(32));
    expect(multisigAccountId('0x' + '01'.repeat(32), 7n)).toBe(GOLDEN.multisigAccount);
    expect(() =>
      encodeTransactionPayload({ kind: 'multisigCreate', owners: [acct(1), acct(1)], threshold: 1 }),
    ).toThrow(/distinct/);
    expect(() =>
      encodeTransactionPayload({ kind: 'multisigCreate', owners: [acct(1)], threshold: 2 }),
    ).toThrow(/threshold/);
  });

  it('encodes ContractDeploy payload', () => {
    const p = encodeTransactionPayload({
      kind: 'contractDeploy',
      bytecode: new Uint8Array([0xde, 0xad]),
      create2Salt: null,
    });
    expect(Buffer.from(p).toString('hex')).toBe(GOLDEN.contractDeploy);
  });

  it('encodes Bond / Unbond / ClaimUnbond / QaPoolVote', () => {
    expect(
      Buffer.from(encodeTransactionPayload({ kind: 'bond', amount: 1n })).toString('hex'),
    ).toBe(GOLDEN.bond);
    expect(
      Buffer.from(encodeTransactionPayload({ kind: 'unbond', amount: 2n })).toString('hex'),
    ).toBe(GOLDEN.unbond);
    expect(
      Buffer.from(encodeTransactionPayload({ kind: 'claimUnbond' })).toString('hex'),
    ).toBe(GOLDEN.claimUnbond);
    expect(
      Buffer.from(
        encodeTransactionPayload({
          kind: 'qaPoolVote',
          subject: new Uint8Array(32).fill(3),
          vote: 'allow',
        }),
      ).toString('hex'),
    ).toBe(GOLDEN.qaPoolVote);
  });

  it('rejects Transfer / Bond / Unbond amounts outside u128', () => {
    const to = new Uint8Array(32).fill(1);
    const overflow = 1n << 128n;
    const tooBig = 1n << 130n;
    for (const amount of [-1n, overflow, tooBig] as const) {
      expect(() =>
        encodeTransactionPayload({ kind: 'transfer', to, amount }),
      ).toThrow(/value must fit u128/);
      expect(() => encodeTransactionPayload({ kind: 'bond', amount })).toThrow(
        /value must fit u128/,
      );
      expect(() => encodeTransactionPayload({ kind: 'unbond', amount })).toThrow(
        /value must fit u128/,
      );
    }
    // Max u128 still encodes (truncation bug must not accept out-of-range).
    const max = (1n << 128n) - 1n;
    expect(encodeTransactionPayload({ kind: 'transfer', to, amount: max }).length).toBe(4 + 32 + 16);
    expect(encodeTransactionPayload({ kind: 'bond', amount: max }).length).toBe(4 + 16);
    expect(encodeTransactionPayload({ kind: 'unbond', amount: 0n }).length).toBe(4 + 16);
  });

  it('encodes deploy-with-purpose and deploy-with-metadata', () => {
    expect(
      Buffer.from(
        encodeTransactionPayload({
          kind: 'contractDeployWithPurpose',
          bytecode: new Uint8Array([0xab]),
          purposeCategory: 'defi',
          descriptionHash: new Uint8Array(32).fill(0xcc),
          create2Salt: null,
        }),
      ).toString('hex'),
    ).toBe(GOLDEN.deployWithPurpose);

    expect(
      Buffer.from(
        encodeTransactionPayload({
          kind: 'contractDeployWithPurposeAndMetadata',
          bytecode: new Uint8Array([0xef]),
          purposeCategory: 'meme',
          descriptionHash: null,
          assetName: 'Token',
          assetSymbol: 'TKN',
          create2Salt: null,
        }),
      ).toString('hex'),
    ).toBe(GOLDEN.deployWithMeta);
  });

  it('encodes empty AccessList', () => {
    const a = encodeAccessList([], []);
    expect(Buffer.from(a).toString('hex')).toBe(GOLDEN.accessListEmpty);
  });

  it('matches signable hash + SignedTransaction for deterministic key', async () => {
    const sender = await ed25519.getPublicKeyAsync(DETERMINISTIC_SEED);
    expect(sender.length).toBe(32);

    const tx = {
      nonce: 7n,
      sender,
      payload: {
        kind: 'transfer' as const,
        to: new Uint8Array(32).fill(2),
        amount: 9n,
      },
      accessList: { read: [] as Uint8Array[], write: [] as Uint8Array[] },
    };

    expect(Buffer.from(signableTransactionHash(tx)).toString('hex')).toBe(GOLDEN.signableHash);

    const sig = await ed25519.signAsync(signableTransactionHash(tx), DETERMINISTIC_SEED);
    const raw = encodeSignedTransaction(tx, sig);
    expect(Buffer.from(raw).toString('hex')).toBe(GOLDEN.signedTx);
  });

  it('signTransactionInput matches golden hex', async () => {
    const sender = await ed25519.getPublicKeyAsync(DETERMINISTIC_SEED);
    const to = new Uint8Array(32).fill(2);
    const tx = {
      nonce: 7n,
      sender,
      payload: { kind: 'transfer' as const, to, amount: 9n },
      accessList: { read: [] as Uint8Array[], write: [] as Uint8Array[] },
    };
    const hex = await signTransactionInput(tx, DETERMINISTIC_SEED);
    expect(hex.toLowerCase()).toBe('0x' + GOLDEN.signedTx);
  });

  it('signTransactionInput rejects sender mismatch', async () => {
    const wrongSender = new Uint8Array(32).fill(0xab);
    const tx = {
      nonce: 0n,
      sender: wrongSender,
      payload: {
        kind: 'transfer' as const,
        to: new Uint8Array(32).fill(2),
        amount: 1n,
      },
      accessList: { read: [] as Uint8Array[], write: [] as Uint8Array[] },
    };
    await expect(signTransactionInput(tx, DETERMINISTIC_SEED)).rejects.toThrow(/sender must equal/);
  });
});
