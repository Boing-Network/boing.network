/**
 * POST   /api/grants/admin/session  — sign in to the grants admin page.
 *        Body: { account_id_hex, password } or { account_id_hex, message, signature } (Authorize action grant_admin).
 *        Only accounts in GRANTS_ADMIN_ACCOUNTS. Returns { token, expires_at }.
 * DELETE /api/grants/admin/session  — sign out (Authorization: Bearer <token>).
 */
import { adminAccounts } from '../../portal/_lib/grantsAdmin.js';
import { createSession, endSession, noStore } from '../../portal/_lib/grantsAdminAuth.js';
import { verifyAccountOwnership } from '../../portal/_lib/ownership.js';
import { checkRateLimit, clientIp, rateLimitedResponse } from '../../portal/_lib/rateLimit.js';

const json = (body, status = 200) => Response.json(body, { status, headers: noStore });

export async function onRequestPost(context) {
  const { env, request } = context;
  if (!env.DB) return json({ ok: false, message: 'Database not configured' }, 503);
  const admins = adminAccounts(env);
  if (!admins.length) return json({ ok: false, message: 'The grants admin page is not set up on this server (GRANTS_ADMIN_ACCOUNTS).' }, 503);
  const rl = await checkRateLimit(env.DB, `grant_admin_login:${clientIp(request)}`, 10, 900);
  if (!rl.ok) return rateLimitedResponse(rl.retryAfterSecs);
  let body;
  try { body = await request.json(); } catch { return json({ ok: false, message: 'Invalid JSON' }, 400); }
  let account = String(body?.account_id_hex || '').trim().toLowerCase();
  if (account && !account.startsWith('0x')) account = '0x' + account;
  // Same answer for "not an admin" and "wrong password", so the page does not reveal who the admins are.
  const denied = json({ ok: false, message: 'Not signed in. Check the account and password.' }, 401);
  if (!admins.includes(account)) return denied;
  try {
    const auth = await verifyAccountOwnership(env, account, body, 'grant_admin');
    if (!auth.ok) return auth.error_code === 'message_expired' || auth.error_code === 'nonce_invalid'
      ? json({ ok: false, message: auth.message }, 401) : denied;
    const s = await createSession(env.DB, account);
    return json({ ok: true, account_id_hex: account, ...s });
  } catch (e) {
    if (/no such table/i.test(String(e?.message || ''))) return json({ ok: false, message: 'Run the grants admin migration on this server first.' }, 503);
    return json({ ok: false, message: 'Server error' }, 500);
  }
}

export async function onRequestDelete(context) {
  const { env, request } = context;
  if (env.DB) { try { await endSession(env.DB, request); } catch { /* ignore */ } }
  return json({ ok: true });
}
