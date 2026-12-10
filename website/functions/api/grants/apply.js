/**
 * POST /api/grants/apply — submit a Builder Grant application (docs/BUILDER-GRANTS.md).
 *
 * Body: { applicant_account_hex, contract_hex, payout_account_hex?, project_name, summary, plan, contact,
 *         repo_url, demo_url?, tier, amount_boing, accept_rules: true, password? | message+signature }
 * Signature action: grant_apply
 *
 * Runs the automatic checks from the rules file. An application that fails any of them is not stored and the
 * reasons are returned so the builder can fix them. One that passes is stored as in_review for a person to
 * decide; review flags are stored with it but never returned. A private Discord alert is sent when configured
 * (_lib/grantsAlert.js).
 */
import { GRANTS_RULES, validateApplication, evaluateGrantChecks } from '../portal/_lib/grants.js';
import { verifyAccountOwnership } from '../portal/_lib/ownership.js';
import { checkRateLimit, clientIp, rateLimitedResponse } from '../portal/_lib/rateLimit.js';
import { DEFAULT_RPC_URL, rpcCall } from '../portal/_lib/passportVerify.js';
import { grantAlertMessage, sendGrantAlert } from '../portal/_lib/grantsAlert.js';

export async function onRequestPost(context) {
  const { env, request } = context;
  if (!env.DB) return Response.json({ ok: false, message: 'Database not configured' }, { status: 503 });

  if (!GRANTS_RULES.applications_open) {
    return Response.json(
      { ok: false, error_code: 'applications_closed', message: 'Grant applications are not open yet. Watch the Build page and Discord.' },
      { status: 403 },
    );
  }

  const rl = await checkRateLimit(env.DB, `grant_apply:${clientIp(request)}`, 10, 3600);
  if (!rl.ok) return rateLimitedResponse(rl.retryAfterSecs);

  let body;
  try {
    body = await request.json();
  } catch {
    return Response.json({ ok: false, message: 'Invalid JSON' }, { status: 400 });
  }

  const v = validateApplication(body);
  if (!v.ok) {
    return Response.json({ ok: false, error_code: 'invalid', message: v.errors[0].message, errors: v.errors }, { status: 400 });
  }
  const app = v.app;

  try {
    const auth = await verifyAccountOwnership(env, app.applicant_account_hex, body, 'grant_apply');
    if (!auth.ok) {
      return Response.json({ ok: false, message: auth.message, error_code: auth.error_code }, { status: auth.status || 401 });
    }

    const db = env.DB;
    const registration = await db
      .prepare('SELECT role FROM portal_registrations WHERE account_id_hex = ?')
      .bind(app.applicant_account_hex)
      .first();
    if (registration) {
      try {
        const tr = await db.prepare('SELECT track FROM portal_tracks WHERE account_id_hex = ?').bind(app.applicant_account_hex).all();
        registration.tracks = (tr.results || []).map((t) => t.track);
      } catch {
        registration.tracks = [];
      }
    }
    const dapp = await db.prepare('SELECT owner_account_hex FROM portal_dapps WHERE contract_hex = ?').bind(app.contract_hex).first();
    const signals = await db
      .prepare('SELECT active_days, first_activity_at FROM passport_signals WHERE account_id_hex = ?')
      .bind(app.applicant_account_hex)
      .first();
    let funding = null;
    try {
      funding = await db
        .prepare('SELECT first_funder, first_funder_is_faucet, sweep_to, sweep_bps FROM passport_funding WHERE account_id_hex = ?')
        .bind(app.applicant_account_hex)
        .first();
    } catch {
      funding = null;
    }
    const others = (await db
      .prepare(
        `SELECT id, applicant_account_hex, contract_hex, payout_account_hex, status, decided_at, code_hash,
                first_funder, first_funder_is_faucet, sweep_to, sweep_bps
           FROM grant_applications`,
      )
      .all()).results || [];

    let contractCode = null;
    try {
      contractCode = await rpcCall(env.TESTNET_RPC_URL || DEFAULT_RPC_URL, 'boing_getContractCode', [app.contract_hex]);
    } catch {
      return Response.json(
        { ok: false, error_code: 'rpc_unavailable', message: 'Could not reach the testnet RPC to check your contract. Try again in a few minutes.' },
        { status: 503 },
      );
    }

    const now = new Date();
    const checks = evaluateGrantChecks(app, { registration, dapp, contractCode, signals, funding, others, now });
    if (!checks.eligible) {
      return Response.json(
        {
          ok: false,
          error_code: 'not_eligible',
          message: checks.failures[0].message,
          failures: checks.failures,
        },
        { status: 422 },
      );
    }

    const iso = now.toISOString();
    const res = await db
      .prepare(
        `INSERT INTO grant_applications
           (rules_version, applicant_account_hex, contract_hex, payout_account_hex, project_name, summary, plan, contact,
            repo_url, demo_url, tier, amount_base, status, checks, code_hash, first_funder, first_funder_is_faucet,
            sweep_to, sweep_bps, submitted_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'in_review', ?, ?, ?, ?, ?, ?, ?, ?)`,
      )
      .bind(
        GRANTS_RULES.rules_version,
        app.applicant_account_hex,
        app.contract_hex,
        app.payout_account_hex,
        app.project_name,
        app.summary,
        app.plan,
        app.contact,
        app.repo_url,
        app.demo_url,
        app.tier,
        app.amount_base,
        JSON.stringify({ failures: [], flags: checks.flags }),
        contractCode?.code_hash ? String(contractCode.code_hash).toLowerCase() : null,
        funding?.first_funder ? String(funding.first_funder).toLowerCase() : null,
        funding?.first_funder_is_faucet ? 1 : 0,
        funding?.sweep_to ? String(funding.sweep_to).toLowerCase() : null,
        Number(funding?.sweep_bps || 0),
        iso,
        iso,
      )
      .run();

    const id = res?.meta?.last_row_id ?? null;
    const site = env.PUBLIC_SITE_URL || new URL(request.url).origin;
    const alert = sendGrantAlert(env, grantAlertMessage({ id, app, flags: checks.flags, site }));
    if (typeof context.waitUntil === 'function') context.waitUntil(alert);
    else await alert;

    return Response.json({
      ok: true,
      id,
      status: 'in_review',
      message: `Application received. It passed the automatic checks and is waiting for review (usually within ${GRANTS_RULES.review.response_days} days).`,
    });
  } catch (e) {
    if (/no such table/i.test(String(e?.message || ''))) {
      return Response.json({ ok: false, message: 'Grant applications are not set up on this server yet.' }, { status: 503 });
    }
    return Response.json({ ok: false, message: 'Server error' }, { status: 500 });
  }
}
