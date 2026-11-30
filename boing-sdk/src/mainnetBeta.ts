/**
 * Mainnet beta (chain **6914**) DEX rails — security review 2026-11, "Mainnet beta safety rails".
 *
 * On the beta, only native constant-product pool **v11** is deployable (v1–v10 are blocklisted by
 * the QA registry committed at genesis), canonical pools have their fee pinned at **30 bps** with the
 * fee admin handed to a keyless sink before liquidity, and apps cap exposure per swap / per pool.
 *
 * Apps must call {@link assertMainnetBetaPool} before quoting, approving or swapping against any pool
 * on chain 6914: the pair directory is first-come (review H4), so a squatted pair can point at a pool
 * whose creator still controls the fee (M2).
 */
import type { BoingClient } from './client.js';
import { NATIVE_CONSTANT_PRODUCT_FEE_ADMIN_KEY_HEX, NATIVE_CONSTANT_PRODUCT_SWAP_FEE_BPS_KEY_HEX } from './nativeAmmPool.js';
import { validateHex32 } from './hex.js';

/** Boing mainnet chain id (decimal). */
export const BOING_MAINNET_CHAIN_ID_DECIMAL = 6914;

/** BLAKE3 of native CP pool **v11** runtime bytecode (`boing_getContractCode().code_hash`). */
export const MAINNET_BETA_POOL_V11_CODE_HASH =
  '0x0ef4b01c5bcb872b939cd5fb6b65f5c801bf9b2b33bd7c4beab05aadb4b8bb42' as const;

/**
 * Keyless fee-admin sink (ASCII `NOFEEADMIN` + zero padding + `0x01`). Canonical beta pools call
 * `set_fee_admin(MAINNET_BETA_NO_FEE_ADMIN)` before the first `add_liquidity`, so nobody can change
 * the swap fee afterwards. No private key exists for this id.
 */
export const MAINNET_BETA_NO_FEE_ADMIN =
  '0x4e4f46454541444d494e00000000000000000000000000000000000000000001' as const;

/** Fixed beta swap fee (bps). */
export const MAINNET_BETA_SWAP_FEE_BPS = 30;

/** Why a pool failed the beta check (stable codes for UI copy). */
export type MainnetBetaPoolRejection =
  | 'no_code'
  | 'not_pool_v11'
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
  if (lower(input.codeHash) !== MAINNET_BETA_POOL_V11_CODE_HASH) return 'not_pool_v11';
  if (lower(input.feeAdminWord) !== MAINNET_BETA_NO_FEE_ADMIN) return 'fee_admin_not_burned';
  const fee = BigInt(lower(input.swapFeeBpsWord));
  // 0 = unset before the first add_liquidity; the pool then defaults to 30 bps on-chain.
  if (fee !== 0n && fee !== BigInt(MAINNET_BETA_SWAP_FEE_BPS)) return 'fee_not_30_bps';
  return null;
}

/**
 * Throw {@link MainnetBetaPoolError} unless `pool` is a v11 pool with a burned fee admin and a 30 bps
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
      why === 'not_pool_v11'
        ? `code hash ${code?.code_hash} is not pool v11`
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
