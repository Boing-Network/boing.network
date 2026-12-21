# Boing status monitor

Status page and JSON feed for **https://status.boing.network**. It runs on the bootnode server,
not on our own server and not on Cloudflare: the validator, RPC, websites and explorer run on our
own server, and a monitor hosted there would go down with what it is meant to report.

A small Node app with no npm dependencies (Node 22.13+: built-in `fetch` and `node:sqlite`).

## What it checks (every 2 minutes)

| Group | Check | How |
|---|---|---|
| Boing Testnet | Public RPC | `boing_health` on `https://testnet-rpc.boing.network/`: HTTP 2xx, `ok: true`, chain id 6913 |
| | Chain head | Head height from the RPC check. Blocks are produced only when there are transactions, so a head that stays put is **not** an outage; the page shows when a new block was last seen. A head that goes backwards is degraded. |
| | Bootnode | TCP connect to `bootnode.boing.network:4001` |
| | Faucet | `boing_getBalance` of the public faucet account: down below one 20 BOING claim, degraded below 2,000 BOING |
| Websites | boing.network, docs.boing.network, boing.observer, boing.express | HTTP GET, 2xx/3xx. A short maintenance notice or a maintenance title or main heading reports degraded. |
| boing.finance | App, its RPC proxy (`/api/boing-rpc`), API Worker (`boing-api-prod`), native DEX directory | HTTP GET / `boing_health` |

Failed probes are retried once after 2 s before they count. Responses slower than 5 s count as
degraded. The list lives in `src/checks.mjs`.

Overall: **Major outage** if the public RPC or chain check is down, **Partial outage** if any other
check is down, **Degraded** if any is degraded. A check that cannot be evaluated (the faucet while
the RPC is down) shows "No data" and does not count twice.

Because the monitor shares a machine with the bootnode, losing that whole server takes down both:
the page then cannot load at all, which is itself the signal. Everything else it watches runs
elsewhere.

## Endpoints

- `GET /` status page
- `GET /v1/status` JSON feed (CORS open). boing.finance `/status` reads it.
- `GET /v1/health` when the last check ran

## Storage

One SQLite file (`STATUS_DB`, default `./status.db`): `latest` (current state), `daily` (counts per
UTC day for the 90-day bars), `samples` (raw results kept 48 h), `incidents` (opened when a check
leaves "up", closed when it is up again), `meta`. It stays a few MB.

## Run locally

```sh
cd ops/status-monitor
npm test
npm start            # http://127.0.0.1:8790
```

Env: `STATUS_PORT` (8790), `STATUS_HOST` (127.0.0.1), `STATUS_DB` (status.db), `STATUS_INTERVAL`
(120 s), `FAUCET_ACCOUNT` (the public testnet faucet account).

## Install on the bootnode server (Docker)

The bootnode server (Oracle Always Free, arm64, 6 GB) already runs the bootnode in Docker. The
monitor gets two small containers on a private Docker network; only Caddy publishes ports.
Memory is capped so the monitor can never crowd the bootnode.

```sh
# From a checkout of this repo on the server
docker build -t boing-status ops/status-monitor
docker network create boing-status-net
docker run -d --name boing-status --network boing-status-net --restart unless-stopped \
  --memory 128m --cpus 0.25 -v boing-status-data:/data \
  -e FAUCET_ACCOUNT=0xa4f008fb1b312ba1316fa3ad8bb3a3f64e4d6fca65d69ada04bfdaa84340ec63 \
  boing-status
docker run --rm --network boing-status-net curlimages/curl -s http://boing-status:8790/v1/health

# HTTPS (needs: DNS-only A record status.boing.network -> this server; TCP 80 + 443 open in the
# Oracle security list and the host firewall)
docker run -d --name boing-status-caddy --network boing-status-net --restart unless-stopped \
  --memory 96m -p 80:80 -p 443:443 \
  -v "$PWD/ops/status-monitor/deploy/Caddyfile:/etc/caddy/Caddyfile:ro" \
  -v boing-status-caddy-data:/data caddy:2
```

Ports on the bootnode server (Ubuntu 24.04, plain iptables): add an Oracle security-list ingress
rule for TCP 80 and 443 from 0.0.0.0/0 in the Oracle console. Docker publishes Caddy's ports
through its own iptables chains, so no INPUT rule is needed for them; the monitor container
publishes nothing.

`FAUCET_ACCOUNT` is passed explicitly so an image built before a faucet key change cannot
keep checking the old account; update it here whenever the faucet account changes.

Update: `git pull`, rebuild the image, then `docker rm -f boing-status` and run it again (history
is kept in the `boing-status-data` volume). Logs: `docker logs boing-status`.

Remove completely: `docker rm -f boing-status boing-status-caddy`, then
`docker volume rm boing-status-data boing-status-caddy-data` and `docker network rm boing-status-net`.
