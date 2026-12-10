/**
 * GET /api/grants/admin/applications[?status=in_review]  — every application with flags, plus a summary.
 * GET /api/grants/admin/applications?id=N                — one application in full, with pay plans for
 *                                                          approved milestones. Admin session required.
 */
import { listApplications, applicationDetail, payPlan, summary, GrantAdminError } from '../../portal/_lib/grantsAdmin.js';
import { requireAdmin, noStore } from '../../portal/_lib/grantsAdminAuth.js';

const json = (body, status = 200) => Response.json(body, { status, headers: noStore });

export async function onRequestGet(context) {
  const { env, request } = context;
  const auth = await requireAdmin(env, request);
  if (auth.response) return auth.response;
  const url = new URL(request.url);
  try {
    const id = url.searchParams.get('id');
    if (id) {
      if (!/^\d+$/.test(id)) return json({ ok: false, message: 'Invalid id' }, 400);
      const app = await applicationDetail(env.DB, id);
      for (const m of app.milestones) {
        if (m.status === 'approved') m.pay_plan = await payPlan(env.DB, app.id, m.milestone_id);
      }
      return json({ ok: true, application: app });
    }
    const status = url.searchParams.get('status') || undefined;
    return json({ ok: true, applications: await listApplications(env.DB, { status }), summary: await summary(env.DB) });
  } catch (e) {
    if (e instanceof GrantAdminError) return json({ ok: false, message: e.message }, e.status);
    return json({ ok: false, message: 'Server error' }, 500);
  }
}
