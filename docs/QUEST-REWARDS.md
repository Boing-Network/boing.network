# Quest Rewards

**Status: draft, not live.** Quest Rewards pay mainnet BOING (chain 6914) from the `community_quests` genesis allocation
(60M BOING) to Testnet Passport holders, after mainnet beta launches (postponed, no date set). Nothing is promised until
[`rewards-rules-v1.json`](../website/src/config/rewards-rules-v1.json) says `"live": true` and a round is announced.

| Piece | Where |
|---|---|
| Rules (budget, weights, cap, vesting, eligibility) | `website/src/config/rewards-rules-v1.json`, served at `GET /api/rewards/rules` and `/testnet/passport/rewards-rules-v1.json` |
| Checking and publishing the rules | `scripts/quest-rewards-rules.mjs` (`check`, `publish`, `add-distributor`; tested in `scripts/quest-rewards-rules.test.mjs`) |
| Anti-farming signals | `passport_funding`, written by the credibility indexer each refresh (`computeFunding`) |
| Eligibility and amounts | `website/functions/api/portal/_lib/rewards.js` (pure, tested in `website/scripts/rewards.test.mjs`) |
| Rounds and items | `payout_rounds`, `payout_items` (`website/migrations/2026-12-07-quest-rewards.sql`; relay columns: `2026-12-10-quest-rewards-relay.sql`) |
| Payout job | `scripts/quest-rewards-round.mjs` (tested end to end in `scripts/quest-rewards-round.test.mjs`) |
| Lookup | `/testnet/passport/rewards`, `GET /api/rewards/check?account_id_hex=0x…`, Boing Bot `/rewards` |
| Claiming vested BOING | boing.finance/vesting (`?id=<schedule id>`) over native vesting ([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)) |

## How amounts are worked out

Each round has a fixed budget. An account's weight is the sum of its tier weights over its tracks (rules
`allocation.weights`; node operators get half weight because validators also earn from the staking reserve). Its share is
`budget × weight ÷ total weight`, capped at `per_account_cap_boing`; the excess is shared among the others by weight until
nobody is over the cap. Held accounts get a provisional share; if they stay held, that BOING is never sent and stays in
`community_quests`.

Each share is split: 25% is sent at once (native batch transfers, 16 per tx) and 75% is locked with one `VestingCreate`
per account (6 monthly steps, the first one month after payout). The beneficiary claims on boing.finance/vesting.

## Who qualifies

From the round's Passport snapshot, an account needs Bronze or better in a track and must be registered, have sent its
own transactions on at least 3 days, and not share a Discord account with another address. Since rules 1.1.0-draft it must
also have been first funded at least 7 days before the activity cutoff (or the snapshot), and it is **not eligible** if it was
not first funded by the faucet and passed on 90% or more of everything it received (`pass_through_bps`): the relay pattern
seen on testnet from 2026-12-09, where a bot forwards small amounts through chains of fresh addresses. Accounts are **held**
for review when 5 or more snapshot accounts share a non-faucet first funder, a seed funder reached by following first
funders through a chain (`root:`), or a sweep destination (`sweep_bps ≥ 5000`), or when their funding history is not
indexed yet. Faucet-and-swap waves from many addresses in one hour fail the 3-active-day rule on their own.

Since rules 1.2.0-draft, aimed at a patient bot that spreads activity over 3 days and waits out the 7-day age:

- **Verified Discord required for every payout**, not only Gold: one address per Discord account, and the Discord
  account must be at least 90 days old at the cutoff (its age comes from the Discord id itself, no API call). Fresh
  addresses are free for a bot; aged Discord accounts are not.
- **Cohorts held:** 10 or more accounts first funded in the same UTC hour that reached exactly the same tiers (`cohort:`).
- **Group cap:** a linked group (any funding cluster or cohort) receives at most 0.5% of a round's budget in total
  (`allocation.max_group_share_bps`), even if review releases it. The difference stays in `community_quests`.

Since rules 1.3.0-draft, aimed at bought aged Discord accounts and scripted volume:

- **Server membership age:** the linked Discord account must have joined the Boing Discord server at least 30 days
  before the cutoff (`eligibility.min_guild_member_days`). The credibility indexer's Discord sync records the join date
  (`discord_links.guild_joined_at`, migration `2026-12-14-discord-guild-joined-at.sql`). Accounts whose join date is
  not known (not in the server, or not synced yet) are held. A bot buying aged Discord accounts still has to join the
  server early, and a wave of joins is visible to moderators.
- **Bronze-only ceiling:** accounts that are Bronze in every track share at most 25% of a round
  (`allocation.max_bronze_only_share_bps`). If the plain split gives them more, they share 25% and everyone else shares
  the rest, each still under the per-account cap. Bronze is the tier scripts reach most easily.

As of the Dec 5 copy of the Passport database, 6,651 accounts were registered (about 600 a day, around the clock, for two
weeks) and only one had a verified Discord link, so almost none of that volume can be paid.

What still gets through: a bot operator with many aged Discord accounts, funding each address from the faucet at
different times and acting on different days. The per-account cap (20,000 BOING), manual review of Gold and the 100
largest payouts, and the appeal window are the remaining checks; reviewing the `review` CSV for look-alike accounts
matters. Every Gold account and the 100 largest payouts are reviewed by hand. Cluster
details are never shown publicly; the lookup says "held for a funding review".

## Running a round

Run on the server that holds the site database (Node 22.5+, `npm run build --prefix boing-sdk`). `--db` is the site
SQLite file.

```bash
R="--db /path/to/site.sqlite --round r1"
node scripts/quest-rewards-round.mjs prepare $R --week 2026-W03   # freeze a snapshot; prints eligible / held counts
node scripts/quest-rewards-round.mjs review  $R > r1-review.csv   # held + Gold + top 100, for manual review
node scripts/quest-rewards-round.mjs set     $R --account 0x… --status eligible --note "reviewed"   # or held / excluded
node scripts/quest-rewards-round.mjs publish $R --out r1.json     # items root + appeal window; prints the round total
```

Publish `r1.json` (the checker page and `/rewards` read the database directly). After the appeal window
(`rounds[].appeal_days`, default 14):

1. Make a fresh distributor key offline. Record its account with
   `node scripts/quest-rewards-rules.mjs add-distributor --account 0x…`, commit and deploy.
2. The `community_quests` custodians send exactly the round total printed by `publish`, plus about 0.01 BOING per tx for fees.
3. Pay, dry run first:

```bash
node scripts/quest-rewards-round.mjs pay $R --rpc https://<mainnet rpc>/ --distributor 0x…        # dry run: plan + balance check
BOING_DISTRIBUTOR_SECRET_HEX=… node scripts/quest-rewards-round.mjs pay $R --rpc https://<mainnet rpc>/ --execute
node scripts/quest-rewards-round.mjs reconcile $R --rpc https://<mainnet rpc>/                    # receipts, schedule ids
node scripts/quest-rewards-round.mjs status $R
```

`pay` refuses before the appeal window ends, if the RPC's chain id is not 6914 (`--chain-id` only for a test chain), if
the distributor holds too little, or if earlier txs have no receipt yet. On mainnet, `pay --execute` also refuses
unless the rules are live and list the distributor. Every signed tx is stored before it is submitted.
`reconcile` records receipts and vesting schedule ids, `reconcile --resubmit` resends stored bytes that were dropped, and a
second `pay` retries only failed parts. Nothing is paid twice. Return any leftover distributor balance to `community_quests`.

## Publishing the rules

Nothing is public as a promise until the rules are live. When the decisions below are made:

```bash
node scripts/quest-rewards-rules.mjs publish --version 2.0.0 --cutoff 2027-02-01   # a Monday, UTC
node scripts/quest-rewards-rules.mjs check
```

`publish` sets `status: "live"`, `live: true`, the publish date, `activity_cutoff`, round 1's `snapshot_week` (the
week that starts on or after the cutoff; the weekly snapshot is taken just after Monday 00:00 UTC, so a Monday cutoff
means the snapshot and the cutoff are the same moment), a changelog entry and a disclaimer naming the cutoff. It refuses
a file that fails `check` (weights that don't rise by tier, a cap above the budget, a vesting split that isn't 100%, a
snapshot week before the cutoff, and so on). CI runs `check` on every change to the rules. Commit, deploy the site, then
announce on boing.network and Discord. After that, `prepare` uses round 1's snapshot week by default.

### Decisions before publishing

The draft carries these values, and Nico accepted them on 2026-12-14, with the cutoff moved to Feb 1, 2027 so people
who join the Discord after the announcement still qualify. Each is a
field in the rules file.

| Decision | Draft value | Field |
|---|---|---|
| Round 1 budget | 6,000,000 BOING (10% of the 60M allocation) | `rounds[0].budget_boing` |
| Tier weights | Users and builders 2 / 6 / 16 (Bronze / Silver / Gold); validators half (1 / 3 / 8) | `allocation.weights` |
| Per-account cap | 20,000 BOING per round | `allocation.per_account_cap_boing` |
| Vesting | 25% at payout, 75% over 6 monthly steps | `vesting` |
| Activity cutoff | Monday, Feb 1, 2027 (snapshot 2027-W05); Discord server joined by Jan 2 | `activity_cutoff`, `rounds[0].snapshot_week` |
| Linked-group cap | 0.5% of a round | `allocation.max_group_share_bps` |
| Bronze-only ceiling | 25% of a round | `allocation.max_bronze_only_share_bps` |
| Discord server membership | Joined at least 30 days before the cutoff | `eligibility.min_guild_member_days` |
| Later rounds | Quarterly in year one, each announced with its own budget | `rounds_note` |

Run the migration on the site database and deploy the credibility indexer at least a few days before publishing, so join
dates are filled in. Tell people in the announcement to link Discord on their Passport and join the server.

Mainnet beta has no date, so round 1 is paid after genesis whenever that is. Publishing early tells participants what
counts; activity after round 1's cutoff can still count toward later rounds.

## Rehearsal on testnet

Native vesting has been on on testnet since block 177,700 (testnet-v0.1.28), so a small rehearsal round can run there
end to end with real `VestingCreate` txs: `prepare --round t1 --budget 1000`, `publish`, then
`pay --rpc https://testnet-rpc.boing.network/ --chain-id 6913 --skip-appeal-window` (dry run, then `--execute` from a
testnet key holding about 1,001 testnet BOING), `reconcile`, and claim one schedule on boing.finance/vesting. Use a
separate copy of the site database, since a rehearsal round is stored in the same tables. The `--chain-id` override
skips the live-rules and distributor checks, which apply only to mainnet.
