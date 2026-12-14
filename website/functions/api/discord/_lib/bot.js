/**
 * Boing Bot slash commands (Discord HTTP interactions). Pure helpers: command definitions, signature check,
 * and message builders. The endpoint is functions/api/discord/interactions.js; commands are registered with
 * website/scripts/discord-register-commands.mjs.
 *
 * Config (Pages env): DISCORD_PUBLIC_KEY (var, from Developer Portal > General Information; not a secret),
 * optional PUBLIC_SITE_URL (default https://boing.network) and BOT_RPC_URL (default public testnet RPC).
 */
import * as ed from '@noble/ed25519';
import { sha512 } from '@noble/hashes/sha2.js';

if (typeof ed.etc.sha512Sync !== 'function') {
  ed.etc.sha512Sync = (...messages) => sha512(ed.etc.concatBytes(...messages));
}

export const ACCENT = 0x3b8cff;
export const TIER_COLOR = { gold: 0xf5c542, silver: 0xc0c7d1, bronze: 0xcd7f32, none: ACCENT };
export const TIER_LABEL = { gold: '🥇 Gold', silver: '🥈 Silver', bronze: '🥉 Bronze', none: 'No tier yet' };
export const TRACK_LABEL = { user: 'Users', developer: 'Builders', node_operator: 'Validators' };
export const LINKS = {
  explorer: 'https://boing.observer',
  wallet: 'https://boing.express',
  faucet: 'https://boing.network/faucet',
  docs: 'https://docs.boing.network',
};

// Interaction + response types (https://discord.com/developers/docs/interactions/receiving-and-responding)
export const T = { PING: 1, COMMAND: 2 };
export const R = { PONG: 1, MESSAGE: 4 };
export const EPHEMERAL = 64;

const TRACK_CHOICES = Object.entries(TRACK_LABEL).map(([value, name]) => ({ name, value }));

/** Global command definitions (PUT /applications/{id}/commands). */
export const COMMANDS = [
  {
    name: 'passport',
    description: 'Show a Testnet Passport: tiers, score and progress to the next tier',
    options: [
      { type: 6, name: 'member', description: 'Whose passport (default: yours)', required: false },
      { type: 5, name: 'private', description: 'Only show the reply to you', required: false },
    ],
  },
  {
    name: 'leaderboard',
    description: 'Top Testnet Passport holders for a track',
    options: [{ type: 3, name: 'track', description: 'Which track (default: Users)', required: false, choices: TRACK_CHOICES }],
  },
  { name: 'network', description: 'Boing testnet status and useful links' },
  { name: 'link', description: 'Link your Discord to your Boing Testnet Passport' },
  { name: 'rewards', description: 'Your Quest Rewards status (only you see the reply)' },
].map((c) => ({ ...c, type: 1, integration_types: [0], contexts: [0] }));

const hexToU8 = (h) => {
  const s = String(h || '');
  if (!/^[0-9a-fA-F]*$/.test(s) || s.length % 2) return null;
  return Uint8Array.from(s.match(/../g) || [], (x) => parseInt(x, 16));
};

/** Ed25519 check of Discord's X-Signature-Ed25519 over timestamp + raw body. */
export function verifyDiscordRequest(publicKeyHex, signatureHex, timestamp, body) {
  const pk = hexToU8(publicKeyHex);
  const sig = hexToU8(signatureHex);
  if (!pk || pk.length !== 32 || !sig || sig.length !== 64 || !timestamp) return false;
  try {
    return ed.verify(sig, new TextEncoder().encode(String(timestamp) + body), pk);
  } catch {
    return false;
  }
}

export const shortHex = (h) => {
  const s = String(h || '');
  return s.length > 16 ? `${s.slice(0, 8)}…${s.slice(-6)}` : s;
};

const linkButton = (label, url) => ({ type: 2, style: 5, label, url });
const row = (...buttons) => ({ type: 1, components: buttons });

export function message(data, { ephemeral = false } = {}) {
  return { type: R.MESSAGE, data: { allowed_mentions: { parse: [] }, ...data, ...(ephemeral ? { flags: EPHEMERAL } : {}) } };
}

export function passportUrl(site, accountHex) {
  const u = new URL('/testnet/passport/', site);
  if (accountHex) u.searchParams.set('account', accountHex);
  return u.toString();
}

/** "Link Discord" prompt, shown by /link and when /passport finds no linked account. */
export function linkPrompt(site, { self = true, memberId = null } = {}) {
  const content = self
    ? 'Link your Discord on your Testnet Passport to get your tier role and use `/passport`. Sign in with your Boing account, then press **Link Discord**.'
    : `<@${memberId}> hasn't linked Discord to a Testnet Passport yet.`;
  return message({ content, components: [row(linkButton('Open Testnet Passport', passportUrl(site)))] }, { ephemeral: true });
}

/**
 * /passport embed. `tiers` = passport_tiers rows, `progress` = { [track]: nextTierProgress() } (optional),
 * `badgeNames` = earned badge names. `showAccount` is false when someone else looks a member up.
 */
export function passportEmbed({ site, accountHex, memberId, tiers, progress = {}, badgeNames = [], showAccount, updatedAt }) {
  const rank = { none: 0, bronze: 1, silver: 2, gold: 3 };
  const best = tiers.reduce((b, t) => ((rank[t.tier] || 0) > (rank[b] || 0) ? t.tier : b), 'none');
  const fields = tiers.map((t) => {
    const p = progress[t.track];
    let next = '';
    if (p) {
      const parts = [];
      if (p.need_badges > p.have_badges) parts.push(`${p.need_badges - p.have_badges} more badge${p.need_badges - p.have_badges === 1 ? '' : 's'}`);
      if (p.missing_required?.length) parts.push(`required: ${p.missing_required.join(', ')}`);
      if (p.needs_verified_social) parts.push('a verified social link');
      next = `\nNext: **${p.next}**${parts.length ? ` (${parts.join('; ')})` : ''}`;
    }
    return { name: TRACK_LABEL[t.track] || t.track, value: `${TIER_LABEL[t.tier] || t.tier} · ${t.score} pts · ${t.badge_count} badges${next}`, inline: false };
  });
  if (!fields.length) fields.push({ name: 'No tiers yet', value: 'Badges are indexed about every 15 minutes after on-chain activity.', inline: false });
  if (badgeNames.length) {
    const shown = badgeNames.slice(0, 12).join(', ');
    fields.push({ name: `Badges (${badgeNames.length})`, value: badgeNames.length > 12 ? `${shown}, …` : shown, inline: false });
  }
  return message({
    content: memberId ? `<@${memberId}>` : undefined,
    embeds: [{
      title: `Testnet Passport · ${TIER_LABEL[best]}`,
      description: showAccount && accountHex ? `Account \`${shortHex(accountHex)}\`` : undefined,
      color: TIER_COLOR[best] || ACCENT,
      fields,
      footer: { text: 'Boing Testnet Passport' },
      timestamp: updatedAt || undefined,
    }],
    components: showAccount && accountHex ? [row(linkButton('View on boing.network', passportUrl(site, accountHex)))] : [],
  });
}

export function leaderboardEmbed({ site, track, entries, counts = {} }) {
  const medal = ['🥇', '🥈', '🥉'];
  const lines = entries.map((e, i) => `${medal[i] || `**${i + 1}.**`} \`${shortHex(e.account_id_hex)}\` · ${TIER_LABEL[e.tier] || e.tier} · ${e.score} pts`);
  const summary = ['gold', 'silver', 'bronze'].map((t) => `${TIER_LABEL[t]}: ${counts[t] || 0}`).join('  ·  ');
  return message({
    embeds: [{
      title: `Testnet Passport leaderboard · ${TRACK_LABEL[track] || track}`,
      description: lines.length ? lines.join('\n') : 'Nobody on this track yet. Be the first!',
      color: ACCENT,
      footer: { text: summary },
    }],
    components: [row(linkButton('Full leaderboard', new URL('/testnet/passport/leaderboard/', site).toString()))],
  });
}

export function networkEmbed({ site, info, rpcUrl }) {
  const fields = [];
  if (info) {
    const height = info.head_height ?? info.chain_height ?? info.height;
    if (height != null) fields.push({ name: 'Block height', value: Number(height).toLocaleString('en-US'), inline: true });
    const vc = info.consensus?.validator_count;
    if (vc != null) fields.push({ name: 'Validators', value: String(vc), inline: true });
    if (info.chain_id != null) fields.push({ name: 'Chain id', value: String(info.chain_id), inline: true });
    if (info.client_version) fields.push({ name: 'Node version', value: `\`${String(info.client_version).slice(0, 40)}\``, inline: true });
  }
  fields.push({ name: 'RPC', value: `\`${rpcUrl}\``, inline: false });
  return message({
    embeds: [{
      title: `${info?.chain_name || 'Boing Testnet'} ${info ? '🟢 online' : '🟠 status unavailable'}`,
      color: info ? ACCENT : 0xf59e0b,
      fields,
    }],
    components: [row(
      linkButton('Faucet', LINKS.faucet),
      linkButton('Explorer', LINKS.explorer),
      linkButton('Wallet', LINKS.wallet),
      linkButton('Docs', LINKS.docs),
      linkButton('Passport', passportUrl(site)),
    )],
  });
}

const REWARD_STATUS = { eligible: 'Eligible', held: 'Held for review', ineligible: 'Not eligible', excluded: 'Excluded after review', paid: '✅ Paid' };
const REWARD_REASON = {
  below_min_tier: 'below Bronze', not_registered: 'not registered', no_own_tx: 'no transactions sent',
  few_active_days: 'active on too few days', duplicate_discord: 'Discord already used', funding_unknown: 'funding still being indexed',
  funding_review: 'funding review', relay_account: 'forwards nearly everything it receives', account_too_new: 'funded too recently', no_discord: 'no linked Discord', discord_too_new: 'Discord account too new', discord_joined_late: 'joined the Boing Discord too late', discord_join_unknown: 'not in the Boing Discord server yet',
};

export function rewardsUrl(site, accountHex) {
  const u = new URL('/testnet/passport/rewards/', site);
  if (accountHex) u.searchParams.set('address', accountHex);
  return u.toString();
}

/** /rewards reply (always ephemeral). `rounds` = rowToPublic() rows from functions/api/rewards/check.js. */
export function rewardsEmbed({ site, accountHex, rules, rounds }) {
  const fields = rounds.slice(0, 5).map((r) => {
    const lines = [`${REWARD_STATUS[r.status] || r.status} · **${r.amount_boing} BOING** (${r.immediate_boing} now, ${r.vested_boing} vested)`];
    if (r.reasons.length) lines.push(`Why: ${r.reasons.map((x) => REWARD_REASON[x] || x).join(', ')}`);
    if (r.status === 'held' && r.appeal_until) lines.push(`Appeal here before ${r.appeal_until.slice(0, 10)}.`);
    if (r.vesting_url) lines.push(`[Vesting schedule ${r.vesting_schedule_id}](${r.vesting_url})`);
    return { name: `Round ${r.round}`, value: lines.join('\n'), inline: false };
  });
  const description = rounds.length
    ? `Account \`${shortHex(accountHex)}\``
    : (rules.live ? 'Your account is not in a published round yet.' : 'Quest Rewards are a draft and no round has been published yet.');
  return message({
    embeds: [{
      title: rules.live ? 'Quest Rewards' : 'Quest Rewards (draft, not live)',
      description,
      color: ACCENT,
      fields,
      footer: { text: `Rules v${rules.rules_version}` },
    }],
    components: [row(linkButton('Rules and lookup', rewardsUrl(site, accountHex)))],
  }, { ephemeral: true });
}
