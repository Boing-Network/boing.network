/** GET /api/rewards/rules — the Quest Rewards rules (versioned JSON; draft until status is "live"). */
import { REWARDS_RULES } from '../portal/_lib/rewardsRules.js';

export async function onRequestGet() {
  return Response.json(REWARDS_RULES, { headers: { 'cache-control': 'public, max-age=300' } });
}
