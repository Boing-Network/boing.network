/**
 * POST /api/grants/admin/action — review actions. Admin session required.
 * Body, one of:
 *   { action: "decide", id, status: "approved"|"declined"|"withdrawn", amount_boing?, note?, force? }
 *   { action: "milestone", id, milestone_id, op: "approve"|"cancel", evidence?, force? }
 *   { action: "paid", id, milestone_id, tx_hash, schedule_id }
 *   { action: "overdue", execute? }
 */
import { decide, updateMilestone, recordPaid, overdue, GrantAdminError } from '../../portal/_lib/grantsAdmin.js';
import { requireAdmin, noStore } from '../../portal/_lib/grantsAdminAuth.js';

const json = (body, status = 200) => Response.json(body, { status, headers: noStore });

export async function onRequestPost(context) {
  const { env, request } = context;
  const auth = await requireAdmin(env, request);
  if (auth.response) return auth.response;
  let b;
  try { b = await request.json(); } catch { return json({ ok: false, message: 'Invalid JSON' }, 400); }
  try {
    const db = env.DB;
    const force = b.force === true;
    let result;
    switch (b.action) {
      case 'decide':
        result = await decide(db, b.id, { status: b.status, amountBoing: b.amount_boing, note: b.note, force });
        break;
      case 'milestone':
        result = await updateMilestone(db, b.id, b.milestone_id, { action: b.op, evidence: b.evidence, force });
        break;
      case 'paid':
        result = await recordPaid(db, b.id, b.milestone_id, { tx: b.tx_hash, schedule: b.schedule_id });
        break;
      case 'overdue':
        result = { overdue: await overdue(db, { execute: b.execute === true }) };
        break;
      default:
        return json({ ok: false, message: 'Unknown action' }, 400);
    }
    return json({ ok: true, by: auth.account, ...result });
  } catch (e) {
    if (e instanceof GrantAdminError) return json({ ok: false, message: e.message }, e.status);
    return json({ ok: false, message: 'Server error' }, 500);
  }
}
