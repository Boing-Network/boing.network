/**
 * Private alert when a Builder Grant application arrives (docs/BUILDER-GRANTS.md).
 *
 * Config (site env), either:
 *   GRANTS_ALERT_WEBHOOK_URL  a Discord webhook of a private channel (Channel settings > Integrations > Webhooks)
 *   or DISCORD_BOT_TOKEN + GRANTS_ALERT_CHANNEL_ID  Boing Bot posts to that channel (the bot needs Send Messages there)
 * With neither set, nothing is sent. Alerts never mention anyone and never include contact details or the plan.
 */
import { formatBoing, GRANTS_RULES } from './grants.js';

const WEBHOOK_RE = /^https:\/\/(?:discord\.com|discordapp\.com|ptb\.discord\.com|canary\.discord\.com)\/api\/webhooks\/\d{17,20}\/[\w-]{20,}$/;
const SNOWFLAKE = /^\d{17,20}$/;
const FLAG_TEXT = {
  shared_funder: 'shared first funder',
  shared_sweep: 'shared sweep destination',
  funded_by_applicant: 'funded by another applicant',
  payout_differs: 'payout account differs',
  payout_shared: 'payout account reused',
  same_bytecode: 'same bytecode as another application',
  large_tier: 'Large tier: needs a call',
  funding_not_indexed: 'funding not indexed yet',
};

export function grantAlertTarget(env) {
  const hook = String(env?.GRANTS_ALERT_WEBHOOK_URL || '').trim();
  if (WEBHOOK_RE.test(hook)) return { kind: 'webhook', url: hook };
  const channel = String(env?.GRANTS_ALERT_CHANNEL_ID || '').trim();
  if (env?.DISCORD_BOT_TOKEN && SNOWFLAKE.test(channel)) {
    return { kind: 'bot', url: `https://discord.com/api/v10/channels/${channel}/messages`, token: String(env.DISCORD_BOT_TOKEN) };
  }
  return null;
}

const clip = (s, n) => {
  const t = String(s || '');
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
};

/** Discord message body for a new application. Pure. */
export function grantAlertMessage({ id, app, flags = [], site = 'https://boing.network' }) {
  const tier = GRANTS_RULES.tiers.find((t) => t.id === app.tier);
  const fields = [
    { name: 'Asked', value: `${formatBoing(app.amount_base)} BOING (${tier?.label || app.tier})`, inline: true },
    { name: 'Contract', value: `\`${app.contract_hex.slice(0, 10)}…${app.contract_hex.slice(-6)}\``, inline: true },
    { name: 'Repo', value: clip(app.repo_url, 200), inline: false },
  ];
  if (app.demo_url) fields.push({ name: 'Live app', value: clip(app.demo_url, 200), inline: false });
  fields.push({
    name: 'Review flags',
    value: flags.length ? flags.map((f) => `• ${FLAG_TEXT[f.code] || f.code}`).join('\n') : 'None',
    inline: false,
  });
  return {
    content: `New builder grant application #${id}`,
    allowed_mentions: { parse: [] },
    embeds: [{
      title: clip(app.project_name, 200),
      description: clip(app.summary, 300),
      url: `${site.replace(/\/$/, '')}/build/grants/admin#${id}`,
      color: flags.length ? 0xf5a524 : 0x3b8cff,
      fields,
    }],
  };
}

/** Send the alert. Resolves to { sent, reason? }; never throws. */
export async function sendGrantAlert(env, body, fetchImpl = fetch) {
  const target = grantAlertTarget(env);
  if (!target) return { sent: false, reason: 'not_configured' };
  try {
    const headers = { 'content-type': 'application/json' };
    if (target.kind === 'bot') headers.authorization = `Bot ${target.token}`;
    const res = await fetchImpl(target.url, { method: 'POST', headers, body: JSON.stringify(body) });
    return res.ok ? { sent: true } : { sent: false, reason: `http_${res.status}` };
  } catch {
    return { sent: false, reason: 'network' };
  }
}
