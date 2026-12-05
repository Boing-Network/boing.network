#!/usr/bin/env node
/**
 * Register (overwrite) Boing Bot's global slash commands.
 *   DISCORD_BOT_TOKEN=... DISCORD_CLIENT_ID=... node scripts/discord-register-commands.mjs [--guild <id>] [--dry-run]
 * --guild registers to one server only (shows up instantly, good for testing); global commands can take up to an hour.
 * The token is read from the environment only and is never printed.
 */
import { COMMANDS } from '../functions/api/discord/_lib/bot.js';

const args = process.argv.slice(2);
const dry = args.includes('--dry-run');
const gi = args.indexOf('--guild');
const guild = gi >= 0 ? args[gi + 1] : null;
const appId = process.env.DISCORD_CLIENT_ID || process.env.DISCORD_APPLICATION_ID;
const token = process.env.DISCORD_BOT_TOKEN;

if (dry) { console.log(JSON.stringify(COMMANDS, null, 2)); process.exit(0); }
if (!appId || !token) { console.error('Set DISCORD_CLIENT_ID and DISCORD_BOT_TOKEN.'); process.exit(1); }
if (guild && !/^\d{17,20}$/.test(guild)) { console.error('--guild must be a server id'); process.exit(1); }

const url = `https://discord.com/api/v10/applications/${appId}${guild ? `/guilds/${guild}` : ''}/commands`;
const res = await fetch(url, {
  method: 'PUT',
  headers: { Authorization: `Bot ${token}`, 'Content-Type': 'application/json' },
  body: JSON.stringify(COMMANDS),
});
const out = await res.json().catch(() => ({}));
if (!res.ok) { console.error(`Discord said ${res.status}:`, JSON.stringify(out)); process.exit(1); }
console.log(`Registered ${out.length} command(s) ${guild ? `in guild ${guild}` : 'globally'}: ${out.map((c) => '/' + c.name).join(', ')}`);
