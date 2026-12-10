/**
 * Builder Grants review operations over a D1-style database (prepare().bind().first/all/run).
 * Used by the private admin API (functions/api/grants/admin/*) and by scripts/builder-grants.mjs, so both
 * apply the same rules. Throws GrantAdminError with a message safe to show the reviewer.
 */
import {
  GRANTS_RULES, APPLICATION_STATUSES, milestonePlan, vestingParams, approvedInLastYear, boingToBase, formatBoing,
} from './grants.js';

const DAY_MS = 86_400_000;

export class GrantAdminError extends Error {
  constructor(message, status = 400) {
    super(message);
    this.status = status;
  }
}
const fail = (msg, status) => { throw new GrantAdminError(msg, status); };

/** Admin accounts from env GRANTS_ADMIN_ACCOUNTS (comma or space separated 0x hex). */
export function adminAccounts(env) {
  return String(env?.GRANTS_ADMIN_ACCOUNTS || '')
    .split(/[\s,]+/)
    .map((s) => s.trim().toLowerCase())
    .filter((s) => /^0x[0-9a-f]{64}$/.test(s));
}

export function flagsOf(row) {
  try { return JSON.parse(row.checks || '{}').flags || []; } catch { return []; }
}

async function run(db, sql, ...args) {
  return db.prepare(sql).bind(...args).run();
}

export async function getApplication(db, id) {
  const row = await db.prepare('SELECT * FROM grant_applications WHERE id = ?').bind(Number(id)).first();
  if (!row) fail(`No application ${id}`, 404);
  return row;
}

async function getMilestone(db, id, milestoneId) {
  const m = await db.prepare('SELECT * FROM grant_milestones WHERE application_id = ? AND milestone_id = ?')
    .bind(Number(id), String(milestoneId)).first();
  if (!m) fail(`Application ${id} has no milestone "${milestoneId}"`, 404);
  return m;
}

/** Full reviewer view of one application. */
export async function applicationDetail(db, id) {
  const r = await getApplication(db, id);
  const ms = (await db.prepare('SELECT * FROM grant_milestones WHERE application_id = ? ORDER BY rowid').bind(r.id).all()).results || [];
  const order = GRANTS_RULES.milestones.map((m) => m.id);
  ms.sort((a, b) => order.indexOf(a.milestone_id) - order.indexOf(b.milestone_id));
  return {
    ...r,
    amount_boing: formatBoing(r.amount_base),
    approved_boing: r.approved_base ? formatBoing(r.approved_base) : null,
    flags: flagsOf(r),
    checks: undefined,
    milestones: ms.map((m) => ({
      ...m,
      label: GRANTS_RULES.milestones.find((x) => x.id === m.milestone_id)?.label || m.milestone_id,
      amount_boing: formatBoing(m.amount_base),
    })),
  };
}

export async function listApplications(db, { status } = {}) {
  const rows = status
    ? (await db.prepare('SELECT * FROM grant_applications WHERE status = ? ORDER BY id DESC').bind(String(status)).all()).results || []
    : (await db.prepare('SELECT * FROM grant_applications ORDER BY id DESC').all()).results || [];
  return rows.map((r) => ({
    id: r.id,
    status: r.status,
    project_name: r.project_name,
    summary: r.summary,
    tier: r.tier,
    amount_boing: formatBoing(r.amount_base),
    approved_boing: r.approved_base ? formatBoing(r.approved_base) : null,
    applicant_account_hex: r.applicant_account_hex,
    contract_hex: r.contract_hex,
    repo_url: r.repo_url,
    demo_url: r.demo_url,
    flags: flagsOf(r).map((f) => f.code),
    submitted_at: r.submitted_at,
    decided_at: r.decided_at,
  }));
}

/** Close the application once no milestone is pending or approved-but-unpaid. */
async function settle(db, id) {
  const ms = (await db.prepare('SELECT status FROM grant_milestones WHERE application_id = ?').bind(Number(id)).all()).results || [];
  if (!ms.length || ms.some((m) => m.status === 'pending' || m.status === 'approved')) return null;
  const status = ms.some((m) => m.status === 'paid') ? 'completed' : 'cancelled';
  await run(db, 'UPDATE grant_applications SET status = ?, updated_at = ? WHERE id = ?', status, new Date().toISOString(), Number(id));
  return status;
}

export async function committedBase(db) {
  const rows = (await db.prepare("SELECT approved_base FROM grant_applications WHERE status IN ('approved','completed') AND approved_base IS NOT NULL").all()).results || [];
  const cancelled = (await db.prepare(
    `SELECT m.amount_base FROM grant_milestones m JOIN grant_applications a ON a.id = m.application_id
      WHERE m.status = 'cancelled' AND a.status IN ('approved','completed')`,
  ).all()).results || [];
  return rows.reduce((s, r) => s + BigInt(r.approved_base), 0n) - cancelled.reduce((s, r) => s + BigInt(r.amount_base), 0n);
}

/**
 * Approve, decline or withdraw an in-review application. Approving creates the milestones, with the first
 * ("Working on testnet") approved at once. Returns { status, amount_boing?, milestones? }.
 */
export async function decide(db, id, { status, amountBoing, note, force = false, now = new Date() }) {
  const r = await getApplication(db, id);
  if (!['approved', 'declined', 'withdrawn'].includes(status)) fail('Status must be approved, declined or withdrawn');
  if (r.status !== 'in_review') fail(`Application ${r.id} is ${r.status}, not in review`, 409);
  const iso = now.toISOString();
  const noteVal = note ? String(note).slice(0, 2000) : null;
  if (status !== 'approved') {
    await run(db, 'UPDATE grant_applications SET status = ?, review_note = ?, decided_at = ?, updated_at = ? WHERE id = ? AND status = ?',
      status, noteVal, iso, iso, r.id, 'in_review');
    return { status };
  }
  const raw = String(amountBoing ?? '').replace(/[,_\s]/g, '');
  if (!/^\d{1,12}$/.test(raw)) fail('Amount must be a whole number of BOING');
  const amount = boingToBase(raw);
  const tier = GRANTS_RULES.tiers.find((t) => t.id === r.tier);
  if (amount > boingToBase(tier.max_boing)) fail(`${raw} BOING is over the ${tier.label} tier maximum of ${tier.max_boing} BOING`);
  if (amount < boingToBase(GRANTS_RULES.limits.min_request_boing)) fail(`The smallest grant is ${GRANTS_RULES.limits.min_request_boing} BOING`);
  const all = (await db.prepare('SELECT applicant_account_hex, status, decided_at, approved_base, amount_base FROM grant_applications').all()).results || [];
  const prior = approvedInLastYear(all, r.applicant_account_hex, now);
  if (prior + amount > boingToBase(GRANTS_RULES.limits.per_applicant_cap_boing) && !force) {
    fail(`This developer would have ${formatBoing(prior + amount)} BOING approved in 12 months, over the ${GRANTS_RULES.limits.per_applicant_cap_boing} cap. Tick "override caps" to approve anyway.`);
  }
  const committed = await committedBase(db);
  if (committed + amount > boingToBase(GRANTS_RULES.budget.year_one_boing) && !force) {
    fail(`Approving would commit ${formatBoing(committed + amount)} BOING, over the year-one budget of ${GRANTS_RULES.budget.year_one_boing}. Tick "override caps" to approve anyway.`);
  }
  const plan = milestonePlan(amount);
  const stmts = [
    db.prepare('UPDATE grant_applications SET status = ?, approved_base = ?, review_note = ?, decided_at = ?, updated_at = ? WHERE id = ? AND status = ?')
      .bind('approved', amount.toString(), noteVal, iso, iso, r.id, 'in_review'),
    ...plan.map((m, i) => {
      const first = i === 0;
      const due = m.deadline_days ? new Date(now.getTime() + m.deadline_days * DAY_MS).toISOString() : null;
      return db.prepare('INSERT INTO grant_milestones (application_id, milestone_id, amount_base, status, due_at, approved_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)')
        .bind(r.id, m.milestone_id, m.amount_base, first ? 'approved' : 'pending', due, first ? iso : null, iso);
    }),
  ];
  if (typeof db.batch === 'function') await db.batch(stmts);
  else for (const st of stmts) await st.run();
  return {
    status: 'approved',
    amount_boing: formatBoing(amount),
    milestones: plan.map((m) => ({ milestone_id: m.milestone_id, amount_boing: formatBoing(m.amount_base) })),
  };
}

/** Approve or cancel a pending milestone of an approved grant. */
export async function updateMilestone(db, id, milestoneId, { action, evidence, force = false, now = new Date() }) {
  const r = await getApplication(db, id);
  if (r.status !== 'approved') fail(`Application ${r.id} is ${r.status}, not approved`, 409);
  const m = await getMilestone(db, r.id, milestoneId);
  if (m.status !== 'pending') fail(`Milestone ${m.milestone_id} is ${m.status}, not pending`, 409);
  const iso = now.toISOString();
  const ev = evidence ? String(evidence).slice(0, 2000) : null;
  if (action === 'approve') {
    if (m.due_at && now.getTime() > new Date(m.due_at).getTime() && !force) {
      fail(`Milestone ${m.milestone_id} was due ${m.due_at.slice(0, 10)}. Tick "override" to approve it anyway.`);
    }
    await run(db, 'UPDATE grant_milestones SET status = ?, approved_at = ?, evidence = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?',
      'approved', iso, ev, iso, r.id, m.milestone_id);
    return { milestone_id: m.milestone_id, status: 'approved', amount_boing: formatBoing(m.amount_base) };
  }
  if (action === 'cancel') {
    await run(db, 'UPDATE grant_milestones SET status = ?, evidence = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?',
      'cancelled', ev, iso, r.id, m.milestone_id);
    return { milestone_id: m.milestone_id, status: 'cancelled', application_status: await settle(db, r.id) };
  }
  return fail('Action must be approve or cancel');
}

/** VestingCreate parameters for an approved milestone. */
export async function payPlan(db, id, milestoneId) {
  const r = await getApplication(db, id);
  const m = await getMilestone(db, r.id, milestoneId);
  if (m.status !== 'approved') fail(`Milestone ${m.milestone_id} is ${m.status}; only approved milestones are paid`, 409);
  const p = vestingParams(r.payout_account_hex, m.amount_base, m.approved_at);
  return {
    chain_id: GRANTS_RULES.payout_chain_id,
    from_allocation: GRANTS_RULES.source_allocation,
    payload: 'VestingCreate',
    ...p,
    amount_boing: formatBoing(m.amount_base),
    first_unlock_utc: new Date(p.first_unlock_time * 1000).toISOString(),
  };
}

/** Record the mainnet VestingCreate that paid an approved milestone. */
export async function recordPaid(db, id, milestoneId, { tx, schedule, now = new Date() }) {
  const r = await getApplication(db, id);
  const m = await getMilestone(db, r.id, milestoneId);
  if (m.status !== 'approved') fail(`Milestone ${m.milestone_id} is ${m.status}, not approved`, 409);
  const txHash = String(tx || '').trim().toLowerCase();
  if (!/^0x[0-9a-f]{64}$/.test(txHash)) fail('Transaction hash must be 0x + 64 hex characters');
  const sched = String(schedule ?? '').trim();
  if (!/^\d{1,20}$/.test(sched)) fail('Vesting schedule id must be a number');
  const iso = now.toISOString();
  await run(db, 'UPDATE grant_milestones SET status = ?, vesting_tx_hash = ?, vesting_schedule_id = ?, paid_at = ?, updated_at = ? WHERE application_id = ? AND milestone_id = ?',
    'paid', txHash, sched, iso, iso, r.id, m.milestone_id);
  return { milestone_id: m.milestone_id, status: 'paid', application_status: await settle(db, r.id) };
}

/** Pending milestones past their deadline; cancels them when execute is true. */
export async function overdue(db, { execute = false, now = new Date() } = {}) {
  const rows = (await db.prepare(
    `SELECT m.application_id, m.milestone_id, m.amount_base, m.due_at FROM grant_milestones m
       JOIN grant_applications a ON a.id = m.application_id
      WHERE a.status = 'approved' AND m.status = 'pending' AND m.due_at IS NOT NULL AND m.due_at < ?`,
  ).bind(now.toISOString()).all()).results || [];
  if (execute) {
    for (const m of rows) {
      await run(db, "UPDATE grant_milestones SET status = 'cancelled', evidence = 'missed deadline', updated_at = ? WHERE application_id = ? AND milestone_id = ?",
        now.toISOString(), m.application_id, m.milestone_id);
      await settle(db, m.application_id);
    }
  }
  return rows.map((m) => ({ ...m, amount_boing: formatBoing(m.amount_base) }));
}

export async function summary(db) {
  const by = (await db.prepare('SELECT status, COUNT(*) AS n FROM grant_applications GROUP BY status').all()).results || [];
  const paidRows = (await db.prepare("SELECT amount_base FROM grant_milestones WHERE status = 'paid'").all()).results || [];
  const paid = paidRows.reduce((s, r) => s + BigInt(r.amount_base), 0n);
  const toPay = (await db.prepare("SELECT amount_base FROM grant_milestones WHERE status = 'approved'").all()).results || [];
  const committed = await committedBase(db);
  return {
    rules_version: GRANTS_RULES.rules_version,
    applications: Object.fromEntries(APPLICATION_STATUSES.map((s) => [s, Number(by.find((b) => b.status === s)?.n || 0)])),
    committed_boing: formatBoing(committed),
    paid_boing: formatBoing(paid),
    approved_unpaid_boing: formatBoing(toPay.reduce((s, r) => s + BigInt(r.amount_base), 0n)),
    year_one_budget_boing: GRANTS_RULES.budget.year_one_boing,
    pool_remaining_after_commitments_boing: formatBoing(boingToBase(GRANTS_RULES.pool_boing) - committed),
  };
}
