#!/usr/bin/env node
/**
 * Quest Rewards rules file (website/src/config/rewards-rules-v1.json; docs/QUEST-REWARDS.md).
 *
 *   node scripts/quest-rewards-rules.mjs check
 *       Exit 1 and list the problems if the rules file is inconsistent. CI runs this.
 *
 *   node scripts/quest-rewards-rules.mjs publish --version 2.0.0 --cutoff 2027-01-04 [--snapshot-week 2027-W01]
 *                                           [--published 2026-12-20] [--note "what changed"]
 *       Make the rules live: status "live", live true, activity cutoff, publish date (default today, UTC),
 *       round 1 snapshot week (default: the ISO week that starts on or after the cutoff) and a changelog entry.
 *       Refuses if the result does not pass `check`. Commit the file, deploy, then announce.
 *
 *   node scripts/quest-rewards-rules.mjs add-distributor --account 0x…
 *       Record a round's fresh distributor account before custodians fund it. `pay --execute` on mainnet
 *       refuses a distributor that is not listed here.
 *
 * Pick the cutoff on a Monday (UTC): the weekly Passport snapshot is taken just after Monday 00:00 UTC, so a
 * Monday cutoff makes "activity up to the cutoff" and "the snapshot" the same thing.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { validateRules, isoWeekStartMs } from '../website/functions/api/portal/_lib/rewards.js';
import { isoWeek } from '../website/functions/api/portal/_lib/passportScore.js';

const RULES_PATH = join(dirname(fileURLToPath(import.meta.url)), '..', 'website', 'src', 'config', 'rewards-rules-v1.json');

function parseArgs(argv) {
  const [cmd, ...rest] = argv;
  const o = { cmd };
  for (let i = 0; i < rest.length; i++) {
    if (!rest[i].startsWith('--')) continue;
    const v = rest[i + 1];
    if (v === undefined || v.startsWith('--')) o[rest[i].slice(2)] = true;
    else { o[rest[i].slice(2)] = v; i++; }
  }
  return o;
}

/** First ISO week that starts on or after `cutoff` (YYYY-MM-DD). */
export function snapshotWeekFor(cutoff) {
  const c = Date.parse(`${cutoff}T00:00:00Z`);
  let week = isoWeek(new Date(c));
  if (isoWeekStartMs(week) < c) week = isoWeek(new Date(c + 7 * 86400000));
  return week;
}

/** Pure: a copy of `rules` made live. Throws with the list of problems if the result is inconsistent. */
export function publishRules(rules, { version, cutoff, snapshotWeek, published, note }) {
  if (rules.live) throw new Error(`rules ${rules.rules_version} are already live; ship changes as a new version by hand`);
  if (!version) throw new Error('--version is required (e.g. 2.0.0)');
  if (!cutoff) throw new Error('--cutoff YYYY-MM-DD is required');
  const out = structuredClone(rules);
  out.rules_version = version;
  out.status = 'live';
  out.live = true;
  out.published = published || new Date().toISOString().slice(0, 10);
  out.activity_cutoff = cutoff;
  const r1 = out.rounds[0];
  r1.snapshot_week = snapshotWeek || snapshotWeekFor(cutoff);
  if (r1.status === 'planned') r1.status = 'announced';
  out.disclaimer = `Round ${r1.id} counts Testnet Passport activity up to ${cutoff} (snapshot ${r1.snapshot_week}). Amounts are paid in mainnet BOING (chain 6914) from the community_quests allocation after mainnet beta launches, and only to accounts that pass the eligibility checks below. Rules can change only as a new rules_version.`;
  out.changelog = [{ version, date: out.published, notes: note || `Published. Activity cutoff ${cutoff}; round ${r1.id} snapshot ${r1.snapshot_week}.` }, ...(out.changelog || [])];
  const problems = validateRules(out);
  if (problems.length) throw new Error(`not published:\n- ${problems.join('\n- ')}`);
  return out;
}

/** Pure: a copy of `rules` with the distributor account added. */
export function addDistributor(rules, account) {
  const acct = String(account || '').toLowerCase();
  if (!/^0x[0-9a-f]{64}$/.test(acct)) throw new Error('--account must be 0x + 64 hex');
  const out = structuredClone(rules);
  const list = out.distribution.distributor_accounts_hex;
  if (!list.includes(acct)) list.push(acct);
  return out;
}

function main() {
  const a = parseArgs(process.argv.slice(2));
  const rules = JSON.parse(readFileSync(RULES_PATH, 'utf8'));
  const write = (r) => writeFileSync(RULES_PATH, JSON.stringify(r, null, 2) + '\n');
  try {
    if (a.cmd === 'check') {
      const problems = validateRules(rules);
      if (problems.length) {
        console.error(`rewards rules ${rules.rules_version}:\n- ${problems.join('\n- ')}`);
        process.exit(1);
      }
      console.log(`rewards rules ${rules.rules_version} (${rules.status}): ok`);
    } else if (a.cmd === 'publish') {
      const out = publishRules(rules, { version: a.version, cutoff: a.cutoff, snapshotWeek: a['snapshot-week'], published: a.published, note: a.note });
      write(out);
      console.log(`rewards rules ${out.rules_version} are live: cutoff ${out.activity_cutoff}, round ${out.rounds[0].id} snapshot ${out.rounds[0].snapshot_week}. Commit, deploy, then announce.`);
    } else if (a.cmd === 'add-distributor') {
      write(addDistributor(rules, a.account));
      console.log(`distributor ${String(a.account).toLowerCase()} recorded.`);
    } else {
      console.log('usage: node scripts/quest-rewards-rules.mjs check | publish --version X --cutoff YYYY-MM-DD | add-distributor --account 0x…');
      process.exit(a.cmd ? 2 : 0);
    }
  } catch (e) {
    console.error(`quest-rewards-rules: ${e.message}`);
    process.exit(2);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] || '').href) main();
