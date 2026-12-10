/**
 * GET /api/grants/rules — the Builder Grants rules (versioned JSON; draft until status is "live").
 * Public and read-only.
 */
import { GRANTS_RULES } from '../portal/_lib/grants.js';

export async function onRequestGet() {
  return Response.json(GRANTS_RULES, { headers: { 'cache-control': 'public, max-age=300', 'access-control-allow-origin': '*' } });
}
