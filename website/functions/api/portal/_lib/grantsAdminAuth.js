/**
 * Sessions for the private Builder Grants admin page. Only accounts listed in GRANTS_ADMIN_ACCOUNTS can sign in,
 * with their portal password or a signed Authorize message (action grant_admin). A session is a random token,
 * stored only as its SHA-256 hash, valid for 12 hours.
 */
import { adminAccounts } from './grantsAdmin.js';

export const SESSION_HOURS = 12;

const toHex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, '0')).join('');
export async function sha256Hex(s) {
  return toHex(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s)));
}

export async function createSession(db, account, now = new Date()) {
  const token = toHex(crypto.getRandomValues(new Uint8Array(32)));
  const expires = new Date(now.getTime() + SESSION_HOURS * 3600_000).toISOString();
  await db.prepare('DELETE FROM grant_admin_sessions WHERE expires_at < ?').bind(now.toISOString()).run();
  await db.prepare('INSERT INTO grant_admin_sessions (token_hash, account_id_hex, created_at, expires_at) VALUES (?, ?, ?, ?)')
    .bind(await sha256Hex(token), account, now.toISOString(), expires).run();
  return { token, expires_at: expires };
}

function bearer(request) {
  const h = request.headers.get('authorization') || '';
  const m = h.match(/^Bearer\s+([0-9a-f]{64})$/i);
  return m ? m[1].toLowerCase() : null;
}

export async function endSession(db, request) {
  const t = bearer(request);
  if (t) await db.prepare('DELETE FROM grant_admin_sessions WHERE token_hash = ?').bind(await sha256Hex(t)).run();
}

export const noStore = { 'cache-control': 'no-store' };
const deny = (message, status = 401) => Response.json({ ok: false, message }, { status, headers: noStore });

/** Returns { account } for a valid admin session, or { response } to send back. */
export async function requireAdmin(env, request, now = new Date()) {
  if (!env.DB) return { response: deny('Database not configured', 503) };
  const admins = adminAccounts(env);
  if (!admins.length) return { response: deny('The grants admin page is not set up on this server (GRANTS_ADMIN_ACCOUNTS).', 503) };
  const t = bearer(request);
  if (!t) return { response: deny('Sign in first.') };
  const row = await env.DB.prepare('SELECT account_id_hex, expires_at FROM grant_admin_sessions WHERE token_hash = ?')
    .bind(await sha256Hex(t)).first();
  if (!row || new Date(row.expires_at).getTime() <= now.getTime()) return { response: deny('Session expired. Sign in again.') };
  if (!admins.includes(String(row.account_id_hex).toLowerCase())) return { response: deny('This account is no longer a grants admin.', 403) };
  return { account: row.account_id_hex };
}
