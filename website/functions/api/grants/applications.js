/**
 * GET /api/grants/applications                       — approved and completed grants (public list)
 * GET /api/grants/applications?account_id_hex=0x…    — one applicant's applications and milestone status
 *
 * Never returns contact details, the plan text or review flags.
 */
import { publicApplication, formatBoing } from '../portal/_lib/grants.js';
import { checkRateLimit, clientIp, rateLimitedResponse } from '../portal/_lib/rateLimit.js';

export async function onRequestGet(context) {
  const { env, request } = context;
  if (!env.DB) return Response.json({ ok: false, message: 'Database not configured' }, { status: 503 });
  const rl = await checkRateLimit(env.DB, `grant_list:${clientIp(request)}`, 60, 60);
  if (!rl.ok) return rateLimitedResponse(rl.retryAfterSecs);

  const url = new URL(request.url);
  const raw = url.searchParams.get('account_id_hex');
  try {
    let rows;
    if (raw != null) {
      let account = String(raw).trim().toLowerCase();
      if (!account.startsWith('0x')) account = '0x' + account;
      if (!/^0x[0-9a-f]{64}$/.test(account)) {
        return Response.json({ ok: false, message: 'Invalid account_id_hex' }, { status: 400 });
      }
      rows = (await env.DB
        .prepare('SELECT * FROM grant_applications WHERE applicant_account_hex = ? ORDER BY submitted_at DESC LIMIT 50')
        .bind(account)
        .all()).results || [];
    } else {
      rows = (await env.DB
        .prepare("SELECT * FROM grant_applications WHERE status IN ('approved','completed') ORDER BY decided_at DESC LIMIT 200")
        .all()).results || [];
    }
    const ids = rows.map((r) => r.id);
    const milestones = new Map();
    if (ids.length) {
      const ms = (await env.DB
        .prepare(`SELECT application_id, milestone_id, amount_base, status, due_at, approved_at, vesting_schedule_id
                    FROM grant_milestones WHERE application_id IN (${ids.map(() => '?').join(',')})`)
        .bind(...ids)
        .all()).results || [];
      for (const m of ms) {
        if (!milestones.has(m.application_id)) milestones.set(m.application_id, []);
        milestones.get(m.application_id).push({
          milestone_id: m.milestone_id,
          amount_boing: formatBoing(m.amount_base),
          status: m.status,
          due_at: m.due_at || null,
          approved_at: m.approved_at || null,
          vesting_schedule_id: m.vesting_schedule_id || null,
        });
      }
    }
    return Response.json({
      ok: true,
      applications: rows.map((r) => ({ ...publicApplication(r), milestones: milestones.get(r.id) || [] })),
    });
  } catch (e) {
    if (/no such table/i.test(String(e?.message || ''))) return Response.json({ ok: true, applications: [] });
    return Response.json({ ok: false, message: 'Server error' }, { status: 500 });
  }
}
