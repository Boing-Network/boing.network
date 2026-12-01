/**
 * Mainnet beta (chain **6914**) DEX rails — security review 2026-11, "Mainnet beta safety rails".
 *
 * On the beta, only native constant-product pool **v12** is deployable (v1–v11, the v1 pair
 * directory and the v1 create-and-seed factory are blocklisted by the QA registry committed at
 * genesis). v12 caps the swap fee on-chain at 100 bps (review M2). Canonical pools come from the v2
 * pool factory, which deploys only v12, pins the fee at **30 bps** and hands the fee admin to a
 * keyless sink; the v2 pair directory accepts registrations only from that factory (review H4).
 *
 * Apps should still call {@link assertMainnetBetaPool} before quoting, approving or swapping against
 * any pool id they did not read from the canonical directory.
 */
import type { BoingClient } from './client.js';
import { NATIVE_CONSTANT_PRODUCT_FEE_ADMIN_KEY_HEX, NATIVE_CONSTANT_PRODUCT_SWAP_FEE_BPS_KEY_HEX } from './nativeAmmPool.js';
import { validateHex32 } from './hex.js';

/** Boing mainnet chain id (decimal). */
export const BOING_MAINNET_CHAIN_ID_DECIMAL = 6914;

/** BLAKE3 of native CP pool **v12** runtime bytecode (`boing_getContractCode().code_hash`). */
export const MAINNET_BETA_POOL_V12_CODE_HASH =
  '0x6a4e84eb902d1be7766f2ee2c145a330140da9b02b2d6963cc862c1711e7ff84' as const;

/**
 * BLAKE3 of pool **v11**. Not deployable on the beta any more (its fee admin can set a 100% fee).
 * @deprecated Use {@link MAINNET_BETA_POOL_V12_CODE_HASH}.
 */
export const MAINNET_BETA_POOL_V11_CODE_HASH =
  '0x0ef4b01c5bcb872b939cd5fb6b65f5c801bf9b2b33bd7c4beab05aadb4b8bb42' as const;

/**
 * Keyless fee-admin sink (ASCII `NOFEEADMIN` + zero padding + `0x01`). The v2 pool factory calls
 * `set_fee_admin(MAINNET_BETA_NO_FEE_ADMIN)` on every pool it creates, so nobody can change the
 * swap fee afterwards. No private key exists for this id.
 */
export const MAINNET_BETA_NO_FEE_ADMIN =
  '0x4e4f46454541444d494e00000000000000000000000000000000000000000001' as const;

/** Fixed beta swap fee (bps). */
export const MAINNET_BETA_SWAP_FEE_BPS = 30;

/** Why a pool failed the beta check (stable codes for UI copy). */
export type MainnetBetaPoolRejection =
  | 'no_code'
  | 'not_pool_v12'
  | 'fee_admin_not_burned'
  | 'fee_not_30_bps';

export class MainnetBetaPoolError extends Error {
  readonly code: MainnetBetaPoolRejection;
  readonly pool: string;
  constructor(code: MainnetBetaPoolRejection, pool: string, detail: string) {
    super(`Pool ${pool} is not allowed on Boing mainnet beta (${code}): ${detail}`);
    this.name = 'MainnetBetaPoolError';
    this.code = code;
    this.pool = pool;
  }
}

function lower(h: string): string {
  return h.trim().toLowerCase();
}

/** Pure check over already-fetched values (handy for indexers and tests). */
export function checkMainnetBetaPoolState(input: {
  pool: string;
  codeHash: string | null;
  feeAdminWord: string;
  swapFeeBpsWord: string;
}): MainnetBetaPoolRejection | null {
  if (input.codeHash == null) return 'no_code';
  if (lower(input.codeHash) !== MAINNET_BETA_POOL_V12_CODE_HASH) return 'not_pool_v12';
  if (lower(input.feeAdminWord) !== MAINNET_BETA_NO_FEE_ADMIN) return 'fee_admin_not_burned';
  const fee = BigInt(lower(input.swapFeeBpsWord));
  // 0 = unset before the first add_liquidity; the pool then defaults to 30 bps on-chain.
  if (fee !== 0n && fee !== BigInt(MAINNET_BETA_SWAP_FEE_BPS)) return 'fee_not_30_bps';
  return null;
}

/**
 * Throw {@link MainnetBetaPoolError} unless `pool` is a v12 pool with a burned fee admin and a 30 bps
 * fee. Call it on chain 6914 only (see {@link isMainnetBetaChain}).
 */
export async function assertMainnetBetaPool(client: BoingClient, pool: string): Promise<void> {
  const id = validateHex32(pool);
  const code = await client.getContractCode(id);
  const [feeAdmin, fee] = await Promise.all([
    client.getContractStorage(id, NATIVE_CONSTANT_PRODUCT_FEE_ADMIN_KEY_HEX),
    client.getContractStorage(id, NATIVE_CONSTANT_PRODUCT_SWAP_FEE_BPS_KEY_HEX),
  ]);
  const why = checkMainnetBetaPoolState({
    pool: id,
    codeHash: code?.code_hash ?? null,
    feeAdminWord: feeAdmin.value,
    swapFeeBpsWord: fee.value,
  });
  if (why) {
    const detail =
      why === 'not_pool_v12'
        ? `code hash ${code?.code_hash} is not pool v12`
        : why === 'fee_admin_not_burned'
          ? `fee admin ${feeAdmin.value} can still change the fee`
          : why === 'fee_not_30_bps'
            ? `swap fee word ${fee.value}`
            : 'no contract at this id';
    throw new MainnetBetaPoolError(why, id, detail);
  }
}

/** True for chain 6914 given as a number, decimal string or `0x` hex. */
export function isMainnetBetaChain(chainId: number | bigint | string): boolean {
  try {
    return BigInt(typeof chainId === 'string' ? chainId.trim() : chainId) === BigInt(BOING_MAINNET_CHAIN_ID_DECIMAL);
  } catch {
    return false;
  }
}
