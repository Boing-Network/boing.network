/**
 * LP vault v3: the LP vault v2 runtime with the pairing (`pool`, `token_a`, `token_b`) **written by the
 * deploy itself** (init code) and no `configure` entry point, so nobody can pair a fresh vault before its
 * deployer does. Calldata, storage keys, logs and the deposit / withdraw / transfer flows are the same as
 * v2, so every `*BoingLpVaultV2*` call / quote / state helper works on a v3 vault unchanged.
 * Mirrors `crates/boing-execution/src/native_lp_vault_v3.rs` (see `tests/boingLpVaultV3.test.ts`).
 */
import type { TransactionInput } from './bincode.js';
import type { BoingClient } from './client.js';
import { predictCreate2ContractAddress } from './create2.js';
import { NATIVE_LP_VAULT_V3_INIT_TAIL_HEX } from './defaultNativeCpPoolBytecodeHex.js';
import { bytesToHex, hexToAccountId, hexToBytes, validateHex32 } from './hex.js';
import { BOING_POOL_PURPOSE } from './boingPool.js';
import { getBoingLpVaultV2State, type BoingLpVaultV2Config } from './boingLpVaultV2.js';

export { NATIVE_LP_VAULT_V3_INIT_TAIL_HEX };

const ascii32 = (s: string): Uint8Array => {
  const b = new Uint8Array(32);
  b.set(new TextEncoder().encode(s));
  return b;
};

/** Same bytes as `NATIVE_LP_VAULT_V3_CREATE2_SALT`. */
export const BOING_LP_VAULT_V3_CREATE2_SALT = ascii32('BOING_LP_VAULT_V3');
/** Init log topic0 (`topic1` = deployer, data = `pool ‖ token_a ‖ token_b`). */
export const BOING_LP_VAULT_V3_TOPIC_CREATED_HEX = bytesToHex(ascii32('BOING_LP_VAULT_V3_CREATED'));

/** v3 vaults use the v2 config shape (vault + its pairing). */
export type BoingLpVaultV3Config = BoingLpVaultV2Config;
export type BoingLpVaultV3Pairing = { poolHex: string; tokenAHex: string; tokenBHex: string };

function pairingBytes(p: BoingLpVaultV3Pairing): [Uint8Array, Uint8Array, Uint8Array] {
  const out = [p.poolHex, p.tokenAHex, p.tokenBHex].map((h) => hexToBytes(validateHex32(h))) as [Uint8Array, Uint8Array, Uint8Array];
  if (out.some((b) => b.every((x) => x === 0))) throw new Error('pool and tokens must be non-zero');
  if (bytesToHex(out[1]) === bytesToHex(out[2])) throw new Error('token_a and token_b must differ');
  return out;
}

/** Deploy payload `0xfd ‖ 0x7f pool ‖ 0x7f token_a ‖ 0x7f token_b ‖ tail` (deploy with purpose `dapp`). */
export function boingLpVaultV3DeployBytecode(p: BoingLpVaultV3Pairing): Uint8Array {
  const tail = hexToBytes(NATIVE_LP_VAULT_V3_INIT_TAIL_HEX);
  const out = new Uint8Array(1 + 3 * 33 + tail.length);
  out[0] = 0xfd;
  pairingBytes(p).forEach((w, i) => {
    out[1 + 33 * i] = 0x7f;
    out.set(w, 2 + 33 * i);
  });
  out.set(tail, 1 + 3 * 33);
  return out;
}

/** Vault address for `deployerHex` with the v3 CREATE2 salt. Unique per (deployer, pool, token_a, token_b). */
export function predictBoingLpVaultV3Address(deployerHex: string, p: BoingLpVaultV3Pairing): string {
  return predictCreate2ContractAddress(validateHex32(deployerHex), BOING_LP_VAULT_V3_CREATE2_SALT, boingLpVaultV3DeployBytecode(p)).toLowerCase();
}

/**
 * CREATE2 deploy of a vault already paired with `pool` / `token_a` / `token_b`. One transaction, nothing to
 * configure afterwards. Returns the tx and the vault address it creates.
 */
export function buildBoingLpVaultV3DeployTransaction(
  input: BoingLpVaultV3Pairing & { nonce: bigint; senderHex: string },
): { tx: TransactionInput; vaultHex: string } {
  const senderHex = validateHex32(input.senderHex);
  const sender = hexToAccountId(senderHex);
  const vaultHex = predictBoingLpVaultV3Address(senderHex, input);
  const vault = hexToAccountId(vaultHex);
  return {
    vaultHex,
    tx: {
      nonce: input.nonce,
      sender,
      payload: {
        kind: 'contractDeployWithPurpose',
        bytecode: boingLpVaultV3DeployBytecode(input),
        purposeCategory: BOING_POOL_PURPOSE,
        descriptionHash: null,
        create2Salt: BOING_LP_VAULT_V3_CREATE2_SALT,
      },
      accessList: { read: [sender, vault], write: [sender, vault] },
    },
  };
}

/**
 * `true` if `vaultHex` is exactly the v3 vault that `deployerHex` gets for this pairing. A match proves the
 * code and the pairing (both are in the CREATE2 preimage), so a frontend can trust a vault address offline.
 */
export function isBoingLpVaultV3For(vaultHex: string, deployerHex: string, p: BoingLpVaultV3Pairing): boolean {
  return validateHex32(vaultHex).toLowerCase() === predictBoingLpVaultV3Address(deployerHex, p);
}

/** On-chain pairing + total shares (same storage layout as v2; `configured` is set by the deploy). */
export const getBoingLpVaultV3State = (client: BoingClient, vaultHex: string) => getBoingLpVaultV2State(client, vaultHex);
