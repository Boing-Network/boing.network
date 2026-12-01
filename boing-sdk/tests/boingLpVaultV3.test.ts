import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  BOING_LP_VAULT_V3_CREATE2_SALT,
  boingLpVaultV3DeployBytecode,
  buildBoingLpVaultV3DeployTransaction,
  isBoingLpVaultV3For,
  predictBoingLpVaultV3Address,
} from '../src/boingLpVaultV3.js';
import { bytesToHex } from '../src/hex.js';

const V = JSON.parse(readFileSync(new URL('./fixtures/pool-cli-vectors.json', import.meta.url), 'utf8'));
const L = V.lpVaultV3;
const pairing = { poolHex: V.poolHex, tokenAHex: V.tokenAHex, tokenBHex: V.tokenBHex };

describe('LP vault v3 deploy payload matches the VM builder', () => {
  it('deploy bytecode and CREATE2 address', () => {
    expect(bytesToHex(boingLpVaultV3DeployBytecode(pairing))).toBe(L.deployBytecodeHex);
    expect(predictBoingLpVaultV3Address(V.senderHex, pairing)).toBe(L.create2AddressHex.toLowerCase());
  });

  it('deploy tx: CREATE2 with the v3 salt, purpose dapp, vault in the access list', () => {
    const { tx, vaultHex } = buildBoingLpVaultV3DeployTransaction({ ...pairing, nonce: 3n, senderHex: V.senderHex });
    expect(vaultHex).toBe(L.create2AddressHex.toLowerCase());
    if (tx.payload.kind !== 'contractDeployWithPurpose') throw new Error('deploy');
    expect(tx.payload.purposeCategory).toBe('dapp');
    expect(tx.payload.create2Salt).toEqual(BOING_LP_VAULT_V3_CREATE2_SALT);
    expect(bytesToHex(tx.payload.bytecode)).toBe(L.deployBytecodeHex);
    expect(tx.accessList.write.map((a) => bytesToHex(a))).toContain(vaultHex);
  });

  it('a vault address proves its pairing', () => {
    const vault = L.create2AddressHex;
    expect(isBoingLpVaultV3For(vault, V.senderHex, pairing)).toBe(true);
    expect(isBoingLpVaultV3For(vault, V.senderHex, { ...pairing, poolHex: V.recipientHex })).toBe(false);
    expect(isBoingLpVaultV3For(vault, V.recipientHex, pairing)).toBe(false);
  });

  it('rejects zero or duplicate addresses like the init code', () => {
    const z = '0x' + '00'.repeat(32);
    expect(() => boingLpVaultV3DeployBytecode({ ...pairing, poolHex: z })).toThrow(/non-zero/);
    expect(() => boingLpVaultV3DeployBytecode({ ...pairing, tokenBHex: pairing.tokenAHex })).toThrow(/differ/);
  });
});
