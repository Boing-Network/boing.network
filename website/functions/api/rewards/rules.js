/**
 * GET /api/rewards/rules — the Quest Rewards rules (versioned JSON; draft until status is "live").
 * Public and read-only, so any origin may read it (boing.finance labels quest reward vesting schedules
 * from distribution.distributor_accounts_hex).
 */
import { REWARDS_RULES } from '../portal/_lib/rewardsRules.js';

export async function onRequestGet() {
  return Response.json(REWARDS_RULES, { headers: { 'cache-control': 'public, max-age=300', 'access-control-allow-origin': '*' } });
}
