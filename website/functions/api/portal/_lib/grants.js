/**
 * Builder Grants: application validation, automatic eligibility checks and milestone payouts.
 * Pure functions, no I/O. Shared by POST /api/grants/apply, GET /api/grants/applications and
 * scripts/builder-grants.mjs. Rules: website/src/config/grants-rules-v1.json. Plan: docs/BUILDER-GRANTS.md.
 */
import rules from '../../../../src/config/grants-rules-v1.json' with { type: 'json' };
import { boingToBase, formatBoing } from './rewards.js';

export const GRANTS_RULES = rules;
export { boingToBase, formatBoing };

const DAY_MS = 86_400_000;
const lc = (s) => String(s || '').trim().toLowerCase();
const isHex32 = (s) => /^0x[0-9a-f]{64}$/.test(s);
const ZERO = '0x' + '0'.repeat(64);

/** Application statuses that block another application from the same account or for the same contract. */
export const OPEN_STATUSES = ['in_review', 'approved'];
export const APPLICATION_STATUSES = ['in_review', 'approved', 'declined', 'withdrawn', 'completed', 'cancelled'];
export const MILESTONE_STATUSES = ['pending', 'approved', 'paid', 'cancelled'];

function text(v, min, max, label, errors, { required = true, oneLine = false } = {}) {
  if (v == null || (typeof v === 'string' && !v.trim())) {
    if (required) errors.push({ field: label, message: `${label} is required` });
    return null;
  }
  if (typeof v !== 'string') {
    errors.push({ field: label, message: `${label} must be text` });
    return null;
  }
  let t = v.replace(/\r\n?/g, '\n').replace(/[<>]/g, '').trim();
  if (oneLine) t = t.replace(/\s+/g, ' ');
  if (t.length < min) errors.push({ field: label, message: `${label} must be at least ${min} characters` });
  if (t.length > max) errors.push({ field: label, message: `${label} must be at most ${max} characters` });
  return t;
}

function httpsUrl(v, label, errors, { required, hosts } = {}) {
  if (v == null || (typeof v === 'string' && !v.trim())) {
    if (required) errors.push({ field: label, message: `${label} is required` });
    return null;
  }
  let u;
  try {
    u = new URL(String(v).trim());
  } catch {
    errors.push({ field: label, message: `${label} must be a full https:// link` });
    return null;
  }
  if (u.protocol !== 'https:' || u.username || u.password || u.port) {
    errors.push({ field: label, message: `${label} must be a plain https:// link` });
    return null;
  }
  const host = u.hostname.toLowerCase().replace(/^www\./, '');
  if (hosts) {
    if (!hosts.includes(host)) {
      errors.push({ field: label, message: `${label} must be on ${hosts.join(', ')}` });
      return null;
    }
    const parts = u.pathname.split('/').filter(Boolean);
    if (parts.length < 2) {
      errors.push({ field: label, message: `${label} must link to a repository (https://${host}/owner/repo)` });
      return null;
    }
  }
  const out = u.toString();
  if (out.length > 300) {
    errors.push({ field: label, message: `${label} is too long` });
    return null;
  }
  return out;
}

/**
 * Validate and normalize a submitted application body. Returns { ok, app, errors }.
 * Amounts: `amount_boing` is a whole number of BOING (string or number).
 */
export function validateApplication(body, r = GRANTS_RULES) {
  const errors = [];
  const b = body && typeof body === 'object' ? body : {};
  const applicant = lc(b.applicant_account_hex);
  const contract = lc(b.contract_hex);
  const payout = lc(b.payout_account_hex || b.applicant_account_hex);
  if (!isHex32(applicant)) errors.push({ field: 'applicant_account_hex', message: 'Your account must be 0x + 64 hex characters' });
  if (!isHex32(contract)) errors.push({ field: 'contract_hex', message: 'Contract address must be 0x + 64 hex characters' });
  if (!isHex32(payout)) errors.push({ field: 'payout_account_hex', message: 'Payout account must be 0x + 64 hex characters' });
  else if (payout === ZERO) errors.push({ field: 'payout_account_hex', message: 'Payout account cannot be the zero account' });

  const project_name = text(b.project_name, 2, 80, 'project_name', errors, { oneLine: true });
  const summary = text(b.summary, 20, 200, 'summary', errors, { oneLine: true });
  const plan = text(b.plan, 200, 4000, 'plan', errors);
  const contact = text(b.contact, 2, 120, 'contact', errors, { oneLine: true });
  const repo_url = httpsUrl(b.repo_url, 'repo_url', errors, { required: true, hosts: r.eligibility.repo_hosts });
  const demo_url = httpsUrl(b.demo_url, 'demo_url', errors, { required: false });

  const tier = r.tiers.find((t) => t.id === lc(b.tier));
  if (!tier) errors.push({ field: 'tier', message: `tier must be one of ${r.tiers.map((t) => t.id).join(', ')}` });

  let amountBase = null;
  const rawAmount = String(b.amount_boing ?? '').replace(/[,_\s]/g, '');
  if (!/^\d{1,12}$/.test(rawAmount)) {
    errors.push({ field: 'amount_boing', message: 'Amount must be a whole number of BOING' });
  } else {
    amountBase = boingToBase(rawAmount);
    const min = boingToBase(r.limits.min_request_boing);
    const projectCap = boingToBase(r.limits.per_project_cap_boing);
    if (amountBase < min) errors.push({ field: 'amount_boing', message: `The smallest grant is ${r.limits.min_request_boing} BOING` });
    if (tier && amountBase > boingToBase(tier.max_boing)) {
      errors.push({ field: 'amount_boing', message: `${tier.label} grants are at most ${tier.max_boing} BOING` });
    } else if (amountBase > projectCap) {
      errors.push({ field: 'amount_boing', message: `Grants are capped at ${r.limits.per_project_cap_boing} BOING per project` });
    }
  }
  if (b.accept_rules !== true) errors.push({ field: 'accept_rules', message: 'Please confirm you have read the grant rules' });

  if (errors.length) return { ok: false, errors };
  return {
    ok: true,
    errors: [],
    app: {
      applicant_account_hex: applicant,
      contract_hex: contract,
      payout_account_hex: payout,
      project_name,
      summary,
      plan,
      contact,
      repo_url,
      demo_url,
      tier: tier.id,
      amount_base: amountBase.toString(),
    },
  };
}

/**
 * Automatic eligibility checks, run after validation and the ownership proof.
 *
 * ctx: {
 *   registration: { role, tracks: [] } | null,
 *   dapp: { owner_account_hex } | null,          // portal_dapps row for the contract
 *   contractCode: { code_hash } | null,           // boing_getContractCode on testnet
 *   signals: { active_days, first_activity_at } | null,  // passport_signals for the applicant
 *   funding: { first_funder, first_funder_is_faucet, sweep_to, sweep_bps } | null,
 *   others: [{ id, applicant_account_hex, contract_hex, payout_account_hex, status, decided_at,
 *              code_hash, first_funder, first_funder_is_faucet, sweep_to, sweep_bps }],  // every other application
 *   now: Date,
 * }
 * Returns { eligible, failures: [{ code, message }], flags: [{ code, message }] }.
 * Failures stop the application; flags only tell the reviewer what to look at.
 */
export function evaluateGrantChecks(app, ctx, r = GRANTS_RULES) {
  const failures = [];
  const flags = [];
  const now = ctx.now || new Date();
  const fail = (code, message) => failures.push({ code, message });
  const flag = (code, message) => flags.push({ code, message });

  const reg = ctx.registration;
  const tracks = new Set([...(reg?.tracks || []), reg?.role].filter(Boolean));
  if (!reg) fail('not_registered', 'Register on the Testnet Portal as a developer first.');
  else if (!tracks.has('developer')) fail('not_developer', 'Your account needs the developer track. Register as a developer first.');

  if (!ctx.dapp) fail('dapp_not_registered', 'Add the contract on the Developer Dashboard first.');
  else if (lc(ctx.dapp.owner_account_hex) !== app.applicant_account_hex) {
    fail('dapp_other_owner', 'That contract is registered to a different account.');
  }

  if (!ctx.contractCode) fail('no_bytecode', 'No contract bytecode at that address on the public testnet.');

  const s = ctx.signals;
  const first = s?.first_activity_at ? new Date(s.first_activity_at) : null;
  const ageDays = first && !Number.isNaN(first.getTime()) ? (now.getTime() - first.getTime()) / DAY_MS : 0;
  if (!s || !first) {
    fail('no_activity', 'We have no testnet activity for your account yet. The Passport indexer refreshes a few times a day.');
  } else {
    if (ageDays < r.eligibility.min_account_age_days) {
      const wait = Math.ceil(r.eligibility.min_account_age_days - ageDays);
      fail('account_too_new', `Your account's first testnet activity must be at least ${r.eligibility.min_account_age_days} days old (about ${wait} more day${wait === 1 ? '' : 's'}).`);
    }
    if (Number(s.active_days || 0) < r.eligibility.min_active_days) {
      fail('too_few_active_days', `Your account must have sent transactions on at least ${r.eligibility.min_active_days} different days.`);
    }
  }

  const others = ctx.others || [];
  const isOpen = (o) => OPEN_STATUSES.includes(o.status);
  if (others.some((o) => isOpen(o) && o.applicant_account_hex === app.applicant_account_hex)) {
    fail('open_application', 'You already have an open application. Wait for its decision, or withdraw it in Discord.');
  }
  if (others.some((o) => isOpen(o) && o.contract_hex === app.contract_hex)) {
    fail('contract_has_application', 'That contract already has an open application.');
  }
  const cooldownMs = r.limits.reapply_after_decline_days * DAY_MS;
  const recentDecline = others.find((o) => o.status === 'declined'
    && (o.applicant_account_hex === app.applicant_account_hex || o.contract_hex === app.contract_hex)
    && o.decided_at && now.getTime() - new Date(o.decided_at).getTime() < cooldownMs);
  if (recentDecline) {
    const until = new Date(new Date(recentDecline.decided_at).getTime() + cooldownMs).toISOString().slice(0, 10);
    fail('recently_declined', `A recent application was declined. You can apply again from ${until}.`);
  }

  // Flags for the reviewer (never shown publicly in detail).
  const live = others.filter((o) => o.applicant_account_hex !== app.applicant_account_hex && o.status !== 'withdrawn');
  const f = ctx.funding;
  if (f) {
    const funder = !f.first_funder_is_faucet && f.first_funder ? lc(f.first_funder) : null;
    const sweep = f.sweep_to && Number(f.sweep_bps || 0) >= 5000 ? lc(f.sweep_to) : null;
    if (funder && live.some((o) => !o.first_funder_is_faucet && lc(o.first_funder) === funder)) {
      flag('shared_funder', 'First funded by the same account as another applicant.');
    }
    if (sweep && live.some((o) => lc(o.sweep_to) === sweep && Number(o.sweep_bps || 0) >= 5000)) {
      flag('shared_sweep', 'Sends most of its BOING to the same account as another applicant.');
    }
    if (funder && live.some((o) => o.applicant_account_hex === funder)) {
      flag('funded_by_applicant', 'First funded by another applicant.');
    }
  } else {
    flag('funding_not_indexed', 'Funding history not indexed yet.');
  }
  if (app.payout_account_hex !== app.applicant_account_hex) {
    flag('payout_differs', 'Payout account is not the applicant account.');
  }
  if (live.some((o) => o.payout_account_hex === app.payout_account_hex || o.applicant_account_hex === app.payout_account_hex)) {
    flag('payout_shared', 'Payout account is used by another application.');
  }
  const codeHash = lc(ctx.contractCode?.code_hash);
  if (codeHash && live.some((o) => lc(o.code_hash) === codeHash)) {
    flag('same_bytecode', 'Same contract bytecode as another application (fine for templates, check the app itself).');
  }
  if (app.tier === 'large') flag('large_tier', 'Large tier: schedule a call before approval.');

  return { eligible: failures.length === 0, failures, flags };
}

/**
 * Milestone amounts for an approved grant (base units). The last milestone takes the rounding remainder,
 * so the parts always add up to the grant.
 */
export function milestonePlan(amountBase, r = GRANTS_RULES) {
  const total = BigInt(amountBase);
  const ms = r.milestones;
  let used = 0n;
  return ms.map((m, i) => {
    const amount = i === ms.length - 1 ? total - used : (total * BigInt(m.share_bps)) / 10000n;
    used += amount;
    return { milestone_id: m.id, label: m.label, amount_base: amount.toString(), deadline_days: m.deadline_days };
  });
}

/**
 * VestingCreate parameters for paying an approved milestone (docs/BOING-NATIVE-VESTING.md).
 * `approvedAt` is the milestone approval time; the first step unlocks then.
 */
export function vestingParams(beneficiaryHex, amountBase, approvedAt, r = GRANTS_RULES) {
  const amount = BigInt(amountBase);
  const count = BigInt(r.vesting.period_count);
  if (amount < count) throw new Error('amount smaller than period_count');
  const t = Math.floor(new Date(approvedAt).getTime() / 1000);
  if (!Number.isFinite(t) || t <= 0) throw new Error('bad approval time');
  return {
    beneficiary: lc(beneficiaryHex),
    amount: amount.toString(),
    first_unlock_time: t,
    period_secs: r.vesting.period_secs,
    period_count: r.vesting.period_count,
  };
}

/** Sum of approved grants (base units) for an applicant within the last 12 months, for the per-applicant cap. */
export function approvedInLastYear(applications, applicantHex, now = new Date()) {
  const since = now.getTime() - 365 * DAY_MS;
  let sum = 0n;
  for (const a of applications || []) {
    if (lc(a.applicant_account_hex) !== lc(applicantHex)) continue;
    if (!['approved', 'completed'].includes(a.status)) continue;
    if (!a.decided_at || new Date(a.decided_at).getTime() < since) continue;
    sum += BigInt(a.approved_base || a.amount_base || '0');
  }
  return sum;
}

/** Public, applicant-safe view of an application (no contact, no plan, no review flags). */
export function publicApplication(row) {
  return {
    id: row.id,
    project_name: row.project_name,
    summary: row.summary,
    contract_hex: row.contract_hex,
    repo_url: row.repo_url,
    demo_url: row.demo_url || null,
    tier: row.tier,
    amount_boing: formatBoing(row.amount_base),
    approved_boing: row.approved_base ? formatBoing(row.approved_base) : null,
    status: row.status,
    submitted_at: row.submitted_at,
    decided_at: row.decided_at || null,
  };
}
