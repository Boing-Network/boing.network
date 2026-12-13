import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import {
  BOING_TOKEN_PURPOSE,
  boingTokenBalanceStorageKeyHex,
  boingTokenBytecodeHex,
  buildBoingTokenDeployTransaction,
  decodeBoingTokenBalanceWord,
  deployBoingToken,
  getBoingTokenBalance,
  mintBoingToken,
  transferBoingToken,
  validateBoingTokenMetadata,
  approveBoingToken,
  boingTokenAllowanceStorageKeyHex,
  getBoingTokenAllowance,
  boingTokenAllowanceStorageKeyV3Hex,
  BOING_TOKEN_DEFAULT_VERSION,
  BOING_TOKEN_DEPLOY_INIT_PREFIX_LEN,
  boingTokenDeployBytecodeHex,
} from '../src/boingToken.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V2_BYTECODE_HEX } from '../src/defaultReferenceFungibleTemplateV2BytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX } from '../src/defaultNativeDexV2BytecodeHex.js';
import { hexToBytes } from '../src/hex.js';
import { encodeReferenceMintFirstCalldata, encodeReferenceTransferCalldata, isReferenceSelfTransferCalldata } from '../src/referenceToken.js';
import type { BoingClient } from '../src/client.js';

/** Vectors produced by `boing token ... --dry-run` (crates/boing-cli) with the public test seed 0x07*32. */
const V = JSON.parse(readFileSync(new URL('./fixtures/token-cli-vectors.json', import.meta.url), 'utf8'));
const SEED = hexToBytes(V.secretSeedHex);

describe('boing token SDK helpers: byte-identical to the Rust CLI', () => {
  it('bytecode matches `boing token bytecode`', () => {
    expect(boingTokenBytecodeHex(1)).toBe(V.bytecodeHex.toLowerCase());
  });

  it('deploy with name/symbol/initial supply/mint-to matches CLI --dry-run', async () => {
    const d = V.deployWithMetadata;
    const r = await deployBoingToken(null, SEED, {
      nonce: BigInt(d.nonce),
      name: d.name,
      symbol: d.symbol,
      initialSupply: BigInt(d.initialSupply),
      mintToHex: d.mintTo,
      dryRun: true,
      version: 1,
      allowRetired: true,
    });
    expect(r.deployerHex).toBe(V.deployer);
    expect(r.tokenHex).toBe(d.token);
    expect(r.deployTx.signedHex).toBe(d.signed[0]);
    expect(r.deployTx.txId).toBe(d.txIds[0]);
    expect(r.mintTx?.signedHex).toBe(d.signed[1]);
    expect(r.mintTx?.txId).toBe(d.txIds[1]);
    expect(r.deployTx.submitted).toBe(false);
  });

  it('symbol-only deploy without supply matches CLI', async () => {
    const d = V.deploySymbolOnly;
    const r = await deployBoingToken(null, SEED, {
      nonce: BigInt(d.nonce),
      symbol: d.symbol,
      dryRun: true,
      version: 1,
      allowRetired: true,
    });
    expect(r.tokenHex).toBe(d.token);
    expect(r.deployTx.signedHex).toBe(d.signed[0]);
    expect(r.mintTx).toBeNull();
  });

  it('transfer matches CLI', async () => {
    const t = V.transfer;
    const r = await transferBoingToken(null, SEED, { nonce: BigInt(t.nonce), tokenHex: t.token, toHex: t.to, amount: BigInt(t.amount), dryRun: true });
    expect(r.signedHex).toBe(t.signed);
    expect(r.txId).toBe(t.txId);
  });

  it('mint (default recipient = signer) matches CLI', async () => {
    const m = V.mintToSelf;
    const r = await mintBoingToken(null, SEED, { nonce: BigInt(m.nonce), tokenHex: m.token, amount: BigInt(m.amount), dryRun: true });
    expect(r.signedHex).toBe(m.signed);
    expect(r.txId).toBe(m.txId);
  });
});

describe('boing token SDK helpers: behaviour', () => {
  it('deploy tx uses purpose token and sender-only access list', () => {
    const tx = buildBoingTokenDeployTransaction({ nonce: 1n, senderHex: V.deployer, symbol: 'X' });
    expect(tx.payload.kind).toBe('contractDeployWithPurposeAndMetadata');
    if (tx.payload.kind === 'contractDeployWithPurposeAndMetadata') expect(tx.payload.purposeCategory).toBe(BOING_TOKEN_PURPOSE);
    expect(tx.accessList.read).toHaveLength(1);
  });

  it('validates metadata, amounts and balance words like the CLI', async () => {
    expect(() => validateBoingTokenMetadata(null, 'X'.repeat(33))).toThrow(/symbol/);
    expect(() => validateBoingTokenMetadata('n'.repeat(257), null)).toThrow(/name/);
    await expect(transferBoingToken(null, SEED, { nonce: 0n, tokenHex: V.transfer.token, toHex: V.bob, amount: 0n, dryRun: true })).rejects.toThrow(/> 0/);
    expect(decodeBoingTokenBalanceWord(`0x${'00'.repeat(16)}${(42n).toString(16).padStart(32, '0')}`)).toBe(42n);
    expect(() => decodeBoingTokenBalanceWord(`0x${'ff'.repeat(32)}`)).toThrow(/u128/);
    await expect(deployBoingToken(null, SEED, { dryRun: true })).rejects.toThrow(/nonce/);
  });

  it('balance storage key is holder ^ BOING_REFFUNGIBLE_BAL1 and balance reads it', async () => {
    const holder = `0x${'00'.repeat(32)}`;
    const key = boingTokenBalanceStorageKeyHex(holder);
    expect(key).toBe(`0x${Buffer.from('BOING_REFFUNGIBLE_BAL1').toString('hex')}${'00'.repeat(10)}`);
    const getContractStorage = vi.fn(async () => ({ value: `0x${'00'.repeat(31)}07` }));
    const client = { getContractStorage } as unknown as BoingClient;
    await expect(getBoingTokenBalance(client, V.transfer.token, holder)).resolves.toBe(7n);
    expect(getContractStorage).toHaveBeenCalledWith(V.transfer.token, key);
  });

  it('submits through the client and fetches the nonce when not given', async () => {
    const submitTransaction = vi.fn(async () => ({}));
    const getAccount = vi.fn(async () => ({ nonce: 3, balance: '0', stake: '0' }));
    const client = { submitTransaction, getAccount } as unknown as BoingClient;
    const d = V.deployWithMetadata;
    const r = await deployBoingToken(client, SEED, {
      name: d.name,
      symbol: d.symbol,
      initialSupply: BigInt(d.initialSupply),
      mintToHex: d.mintTo,
      version: 1,
      allowRetired: true,
    });
    expect(submitTransaction).toHaveBeenNthCalledWith(1, d.signed[0]);
    expect(submitTransaction).toHaveBeenNthCalledWith(2, d.signed[1]);
    expect(r.mintTx?.submitted).toBe(true);
  });

  it('refuses retired v1 for new deploys unless allowRetired', async () => {
    await expect(
      deployBoingToken(null, SEED, { nonce: 0n, symbol: 'X', dryRun: true, version: 1 }),
    ).rejects.toThrow(/retired/);
  });
});
/** Token v2 vectors are generated by the CLI's Rust tests into pool-cli-vectors.json (`v8` block). */
const P = JSON.parse(readFileSync(new URL('./fixtures/pool-cli-vectors.json', import.meta.url), 'utf8'));

describe('boing token v2 (approve / allowance): byte-identical to the Rust CLI', () => {
  it('defaults to v4 like `boing token deploy` and matches the CLI v4 deploy', async () => {
    expect(BOING_TOKEN_DEFAULT_VERSION).toBe(4);
    expect(boingTokenBytecodeHex()).toBe(DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX);
    const r = await deployBoingToken(null, SEED, { nonce: 0n, name: 'Boing V4', symbol: 'BV4', dryRun: true });
    expect(r.deployTx.signedHex).toBe(P.v8.tokenV4Deploy.signedHex);
    expect(r.deployTx.txId).toBe(P.v8.tokenV4Deploy.txId);
  });

  it('explicit version 2 still matches the CLI v2 deploy', async () => {
    expect(boingTokenBytecodeHex(2)).toBe(DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V2_BYTECODE_HEX);
    const r = await deployBoingToken(null, SEED, { nonce: 0n, name: 'Boing V2', symbol: 'BV2', dryRun: true, version: 2 });
    expect(r.deployTx.signedHex).toBe(P.v8.tokenV2Deploy.signedHex);
    expect(r.deployTx.txId).toBe(P.v8.tokenV2Deploy.txId);
  });

  it('approve matches CLI and allowance reads the v2 key', async () => {
    const a = await approveBoingToken(null, SEED, { tokenHex: P.tokenAHex, spenderHex: P.poolHex, amount: 10_000n, nonce: 4n, dryRun: true });
    expect(a.signedHex).toBe(P.v8.approveA.signedHex);
    const key = boingTokenAllowanceStorageKeyHex(P.senderHex, P.poolHex);
    expect(key).toBe(P.v8.allowanceKeyHex);
    const getContractStorage = vi.fn(async () => ({ value: `0x${'00'.repeat(31)}2a` }));
    const client = { getContractStorage } as unknown as BoingClient;
    await expect(getBoingTokenAllowance(client, P.tokenAHex, P.senderHex, P.poolHex)).resolves.toBe(42n);
    expect(getContractStorage).toHaveBeenCalledWith(P.tokenAHex, key);
  });

  it('v3 allowance reads the Blake3 key (matches CLI vector)', async () => {
    const o = `0x${'11'.repeat(32)}`;
    const s = `0x${'22'.repeat(32)}`;
    const v3 = boingTokenAllowanceStorageKeyV3Hex(o, s);
    expect(v3.replace(/^0x/, '')).toBe('7ec66f40318cfc99cf099251fe58c28f5545143870ba5ecdb2d02fa86951530c');
    const getContractStorage = vi.fn(async () => ({ value: `0x${'00'.repeat(31)}07` }));
    const client = { getContractStorage } as unknown as BoingClient;
    await expect(getBoingTokenAllowance(client, P.tokenAHex, o, s, 3)).resolves.toBe(7n);
    expect(getContractStorage).toHaveBeenCalledWith(P.tokenAHex, v3);
  });
});

describe('self-transfer guard (v1 balance-doubling bug)', () => {
  it('transfer helpers refuse to = signer; calldata detector flags it', async () => {
    await expect(transferBoingToken(null, SEED, { nonce: 0n, tokenHex: V.transfer.token, toHex: V.deployer, amount: 5n, dryRun: true })).rejects.toThrow(/self-transfer/);
    const cd = encodeReferenceTransferCalldata(V.deployer, 5n);
    expect(isReferenceSelfTransferCalldata(V.deployer, cd)).toBe(true);
    expect(isReferenceSelfTransferCalldata(V.bob, cd)).toBe(false);
    expect(isReferenceSelfTransferCalldata(V.deployer, `0x${Buffer.from(cd).toString('hex')}`)).toBe(true);
    expect(isReferenceSelfTransferCalldata(V.deployer, encodeReferenceMintFirstCalldata(V.deployer, 5n))).toBe(false);
  });
});
/** Admin-at-deploy init vectors from the Rust template (`reference_fungible_deploy_bytecode`). */
const H = JSON.parse(readFileSync(new URL('./fixtures/hashed-storage-key-vectors.json', import.meta.url), 'utf8'));

describe('token deploy fixes the admin inside the deploy (audit 2026-12-13, M1)', () => {
  const D = H.fungibleDeploy;
  const amount = BigInt(D.amount);

  it('deploy payload matches Rust for v2, v4 and v5', () => {
    expect(boingTokenDeployBytecodeHex({ version: 2, initialSupply: amount, mintToHex: H.ownerHex })).toBe(D.v2DeployBytecodeHex);
    expect(boingTokenDeployBytecodeHex({ version: 4, initialSupply: amount, mintToHex: H.ownerHex })).toBe(D.v4DeployBytecodeHex);
    expect(boingTokenDeployBytecodeHex({ version: 5, initialSupply: amount, mintToHex: H.ownerHex })).toBe(D.v5DeployBytecodeHex);
    expect(boingTokenDeployBytecodeHex({ version: 5 })).toBe(D.v5AdminOnlyDeployBytecodeHex);
    // Without a supply the recipient is ignored (admin only), like the CLI.
    expect(boingTokenDeployBytecodeHex({ version: 5, mintToHex: H.ownerHex })).toBe(D.v5AdminOnlyDeployBytecodeHex);
  });

  it('layout: 0xFD, PUSH32 to, PUSH32 amount, value-independent tail; the runtime is embedded', () => {
    const a = boingTokenDeployBytecodeHex({ version: 5, initialSupply: 1n, mintToHex: H.ownerHex });
    const b = boingTokenDeployBytecodeHex({ version: 5, initialSupply: (1n << 128n) - 1n, mintToHex: H.spenderHex });
    expect(a.slice(0, 6)).toBe('0xfd7f');
    const tail = (h: string) => h.slice(4 + 2 * BOING_TOKEN_DEPLOY_INIT_PREFIX_LEN);
    expect(tail(a)).toBe(tail(b));
    // Every 32-byte runtime chunk is pushed in order.
    expect(a.includes(boingTokenBytecodeHex(5).slice(2, 66))).toBe(true);
  });

  it('refuses a supply without a recipient, to the zero account, or above u128', () => {
    expect(() => boingTokenDeployBytecodeHex({ version: 5, initialSupply: 1n })).toThrow(/mintToHex/);
    expect(() => boingTokenDeployBytecodeHex({ version: 4, initialSupply: 1n, mintToHex: `0x${'00'.repeat(32)}` })).toThrow(/zero/);
    expect(() => boingTokenDeployBytecodeHex({ version: 4, initialSupply: 1n << 128n, mintToHex: H.ownerHex })).toThrow(/u128/);
  });

  it('deployBoingToken sends one transaction that mints the supply; no separate mint_first', async () => {
    const submitTransaction = vi.fn(async () => ({}));
    const getAccount = vi.fn(async () => ({ nonce: 0, balance: '0', stake: '0' }));
    const client = { submitTransaction, getAccount } as unknown as BoingClient;
    const r = await deployBoingToken(client, SEED, { symbol: 'ONE', initialSupply: 500n, version: 5 });
    expect(r.mintTx).toBeNull();
    expect(submitTransaction).toHaveBeenCalledTimes(1);
    const tx = buildBoingTokenDeployTransaction({ nonce: 0n, senderHex: r.deployerHex, symbol: 'ONE', version: 5, initialSupply: 500n });
    if (tx.payload.kind !== 'contractDeployWithPurposeAndMetadata') throw new Error('kind');
    expect(Buffer.from(tx.payload.bytecode).toString('hex')).toBe(
      boingTokenDeployBytecodeHex({ version: 5, initialSupply: 500n, mintToHex: r.deployerHex }).slice(2),
    );
    expect(r.deployTx.signedHex).toBe(
      (await deployBoingToken(null, SEED, { nonce: 0n, symbol: 'ONE', initialSupply: 500n, version: 5, dryRun: true })).deployTx.signedHex,
    );
  });

  it('default v4 deploy without supply still carries the admin init', () => {
    const tx = buildBoingTokenDeployTransaction({ nonce: 0n, senderHex: V.deployer, symbol: 'X' });
    if (tx.payload.kind !== 'contractDeployWithPurposeAndMetadata') throw new Error('kind');
    expect(tx.payload.bytecode[0]).toBe(0xfd);
  });
});
