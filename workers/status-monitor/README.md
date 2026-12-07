# Boing status monitor

Cloudflare Worker `boing-status`, served at **https://status.boing.network**.

It runs on Cloudflare on purpose: the validator, public RPC, boing.network, docs and the explorer
run on our own server, and a monitor hosted there would go down with what it is meant to report.

## What it checks (every 2 minutes)

| Group | Check | How |
|---|---|---|
| Boing Testnet | Public RPC | `boing_health` on `https://testnet-rpc.boing.network/`: HTTP 2xx, `ok: true`, chain id 6913 |
| | Chain head | Head height from the RPC check. Blocks are produced only when there are transactions, so a head that stays put is **not** an outage; the page shows when a new block was last seen. A head that goes backwards is degraded. |
| | Bootnode | TCP connect to `bootnode.boing.network:4001` |
| | Faucet | `boing_getBalance` of the public faucet account: down below one 20 BOING claim, degraded below 2,000 BOING |
| Websites | boing.network, docs.boing.network, boing.observer, boing.express | HTTP GET, 2xx/3xx |
| boing.finance | App, API Worker (`boing-api-prod`), native DEX directory Worker | HTTP GET, 2xx/3xx |

Failed HTTP, RPC and TCP probes are retried once after 2 s before they count. Responses slower
than 5 s count as degraded. The list lives in `src/checks.ts`.

Overall status: **Major outage** if the RPC or chain check is down, **Partial outage** if any
other check is down, **Degraded** if any is degraded. Checks that cannot be evaluated (for example
the faucet while the RPC is down) show "No data" and do not raise the overall level twice.

## Endpoints

- `GET /` status page (HTML)
- `GET /v1/status` JSON feed, CORS open, cached 30 s at the edge. boing.finance `/status` reads it.
- `GET /v1/health` when the last check ran

## Storage (D1 `boing-status`)

`latest` (current state per check), `daily` (counts per UTC day, 90-day bars), `samples` (raw
results kept 48 h for the latency series), `incidents` (opened when a check leaves "up", closed
when it is up again), `meta` (last run, chain head). About 35 D1 writes per tick, ~25k per day,
within the Free plan.

## Deploy

```sh
cd workers/status-monitor && npm install
npx wrangler d1 create boing-status            # first time: paste database_id into wrangler.toml
npx wrangler d1 migrations apply boing-status --remote
npx wrangler deploy
```

The cron is the account's fifth (Workers Free allows 5). Local preview:
`npx wrangler d1 migrations apply boing-status --local && npm run dev`, then
`curl "localhost:8787/__scheduled?cron=*/2+*+*+*+*"` to run one tick.
