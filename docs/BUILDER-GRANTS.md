# Builder Grants

**Status: live, applications open (rules 1.0.0, 2026-12-10).** Builder Grants pay mainnet BOING (chain 6914) from the
`community_grants` genesis allocation (60M BOING) to developers who ship dApps on Boing. A grant is only promised once it is
approved, and payouts start after the mainnet beta launches.

| Piece | Where |
|---|---|
| Rules (tiers, caps, milestones, vesting, checks) | `website/src/config/grants-rules-v1.json`, served at `GET /api/grants/rules` |
| Public page and application form | `/build/grants` (`website/src/pages/build/grants.astro`), linked from `/build#grants` |
| Validation and automatic checks | `website/functions/api/portal/_lib/grants.js` (pure, tested in `website/scripts/grants.test.mjs`) |
| Submit | `POST /api/grants/apply` (tested against SQLite and a fake RPC in `website/scripts/grants-api.test.mjs`) |
| Lookup | `GET /api/grants/applications` (funded list), `?account_id_hex=0x…` (one applicant) |
| Storage | `grant_applications`, `grant_milestones` (`website/migrations/2026-12-10-builder-grants.sql`) |
| Review and payout bookkeeping | Private page `/build/grants/admin` (API under `/api/grants/admin/*`) or `scripts/builder-grants.mjs`; both use `website/functions/api/portal/_lib/grantsAdmin.js` |
| New-application alert | `website/functions/api/portal/_lib/grantsAlert.js` (Discord) |
| Claiming | boing.finance/vesting over native vesting ([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)) |

## The deal

Three tiers: Small up to 25,000 BOING, Medium up to 100,000, Large up to 250,000 (needs a call). Minimum request
5,000 BOING; at most 250,000 per project and 500,000 per developer in 12 months; at most 15M BOING committed in the first
year.

An approved grant is split into milestones, and only an approved milestone is ever paid:

| Milestone | Share | Approved when | Deadline |
|---|---|---|---|
| Working on testnet | 10% | With the application | — |
| Live on mainnet | 30% | Contract on mainnet, front end uses it | 180 days |
| Real usage | 60% | Tier's usage target (100 / 250 / 500 distinct callers in 30 days), after the anti-farming filter | 365 days |

Each paid milestone is one `VestingCreate` to the payout account: 6 monthly steps, the first on the approval date. Native
vesting cannot be cancelled, so the milestone split is what limits the loss if a project stops. A missed deadline cancels
that milestone and its BOING stays in `community_grants`.

## Automatic checks

`POST /api/grants/apply` refuses (HTTP 403) while `applications_open` is false. Otherwise it validates the form, proves
the applicant owns the account (portal password, or a signed Authorize message with action `grant_apply`), then checks:

- registered with the developer track;
- the contract is in `portal_dapps` and owned by the applicant;
- `boing_getContractCode` on the testnet RPC (`TESTNET_RPC_URL`, default public) returns bytecode;
- `passport_signals`: first activity at least 14 days ago, at least 3 active days;
- no other open (`in_review` / `approved`) application from the account or for the contract, no decline in 30 days.

A failure is returned to the applicant with every reason and nothing is stored. A pass is stored as `in_review` with
**review flags** that are never shown publicly: shared non-faucet first funder or sweep destination with another
applicant, funded by another applicant, payout account differs from the applicant or is reused, same bytecode hash as
another application (normal for templates, so check the app), Large tier, or funding not indexed yet. Rate limit: 10
submissions per IP per hour.

## Alerts

Each application that passes the checks posts a private Discord message (project, amount, repo, review flags and a
link to the admin page; never the contact details or the plan, and it never pings anyone). Set one of these in the
site environment:

| Variable | Meaning |
|---|---|
| `GRANTS_ALERT_WEBHOOK_URL` | Webhook of a private channel (Channel settings > Integrations > Webhooks). Secret. |
| `GRANTS_ALERT_CHANNEL_ID` + `DISCORD_BOT_TOKEN` | Boing Bot posts to that channel instead. The bot needs View Channel and Send Messages there. |

With neither set, no alert is sent and applications are still saved.

## Admin page

`/build/grants/admin` (not indexed) lists applications with their flags, shows the full plan and contact, and has
buttons to approve (with the amount), decline, approve or cancel milestones, show the `VestingCreate` parameters, and
record a payment. It calls the same code as the script below.

Only accounts in `GRANTS_ADMIN_ACCOUNTS` (comma separated `0x…` accounts, site environment) can sign in, with a
signed Authorize message (action `grant_admin`) from Boing Express. A portal password is not accepted: a portal
registration (and its password) can be created for any account that has none without proving ownership, so a password
does not prove control of an admin account. A sign-in lasts 12 hours; the token is kept in
the browser tab only and stored on the server as a SHA-256 hash (`grant_admin_sessions`, migration
`website/migrations/2026-12-11-builder-grants-admin.sql`). Removing an account from the variable ends its access at
once. Sign-in is rate limited to 10 tries per IP per 15 minutes.

## Reviewing and paying from the command line

Run on the server that holds the site database (Node 22.5+). Apply the migrations once:

```bash
sqlite3 /path/to/site.sqlite < website/migrations/2026-12-10-builder-grants.sql
sqlite3 /path/to/site.sqlite < website/migrations/2026-12-11-builder-grants-admin.sql
```

```bash
G="--db /path/to/site.sqlite"
node scripts/builder-grants.mjs list $G --status in_review          # CSV with review flags
node scripts/builder-grants.mjs show $G --id 3                       # plan, contact, flags, milestones
node scripts/builder-grants.mjs decide $G --id 3 --status approved --amount 20000 --note "played it, solid"
node scripts/builder-grants.mjs decide $G --id 4 --status declined --note "copy of another app"
node scripts/builder-grants.mjs milestone $G --id 3 --milestone mainnet --approve --evidence "https://boing.observer/…"
node scripts/builder-grants.mjs pay-plan $G --id 3 --milestone testnet  # VestingCreate parameters
node scripts/builder-grants.mjs paid $G --id 3 --milestone testnet --tx 0x… --schedule 41
node scripts/builder-grants.mjs overdue $G [--execute]               # cancel milestones past their deadline
node scripts/builder-grants.mjs summary $G
```

`decide --status approved` refuses an amount above the tier, above the per-developer cap, or past the year-one budget
(`--force` overrides the last two). It creates the milestones with "Working on testnet" already approved. The script holds
no keys: a `community_grants` custodian sends each `VestingCreate` with the `pay-plan` parameters (the create form on
boing.finance/vesting works) on mainnet, then records the tx hash and schedule id with `paid`. When nothing is left
pending, the application becomes `completed` (or `cancelled` if nothing was paid).

Usage milestones: count distinct accounts that sent successful transactions to the app's contracts in a 30-day window,
drop the grantee's own accounts and any group of 5 or more sharing a first funder or sweep destination (the same filter
as [Quest Rewards](QUEST-REWARDS.md)), and put the numbers in `--evidence`.

## Changing the rules

Edit the rules file with a new `rules_version` and changelog entry, then rebuild the site. Set `applications_open: false`
to pause applications. Before the first rebuild with grants, apply the migration above on the server, or the form answers
"not set up on this server yet".
