---
title: Host public RPC
description: How the Boing public testnet RPC is hosted, and the checklist for operators who serve RPC to others.
---

This page is for operators who serve JSON-RPC to wallets and apps. To run a node for yourself, start with
[Run a full node](/nodes/run-a-node/).

## How the public testnet is hosted

| Piece | Role |
|-------|------|
| Our own server | Hosted validator, faucet and RPC origin; the RPC gateway (the `workers/public-rpc-gateway` code, same method allow-list and per-IP limits); the website, testnet portal and its database; this documentation site; Boing Observer and the indexers |
| A separate cloud server | The public bootnode `bootnode.boing.network` (not a validator, no RPC) |
| Cloudflare | DNS, HTTPS and attack protection in front of all of the above (proxy and Cloudflare Tunnel) |

Since 2026-12-05 the public testnet no longer runs on Fly.io or Cloudflare Workers/Pages. The Fly machine
`boing-testnet-1` is stopped and kept only for rollback; `boing-testnet-2` was retired on 2026-10-24. The hosted
node pauses for about a minute each day around 09:40 UTC for a backup. It accepts no inbound peers; new nodes
join through a separate bootnode server, `bootnode.boing.network` (see [Bootnodes](/nodes/bootnodes/)).

boing.finance and its API, and the boing.express wallet site, are still hosted on Cloudflare.

## Checklist for an RPC node

1. Run the same `boing-node` build on every node you operate.
2. Leave consensus heights to the testnet preset. Only set the four
   [consensus settings](/nodes/run-a-node/#install-and-start).
3. Restart after changing environment variables; redeploy after changing the binary.
4. Verify with `boing_health`, `boing_getNetworkInfo`, and `boing_getMediaBlobParams`.
5. Allow the browser origins you serve with `BOING_RPC_CORS_EXTRA_ORIGINS`.
6. Set `BOING_OPERATOR_RPC_TOKEN` if you need operator methods. They are disabled without it, and it is required
   on the planned mainnet (6914).
7. Put a rate limit or WAF in front of the node
   ([PUBLIC-RPC-WAF-GUIDANCE.md](https://github.com/Boing-Network/boing.network/blob/main/docs/PUBLIC-RPC-WAF-GUIDANCE.md)).

Native DEX pools are not created automatically. Operators deploy them with the scripts in
[`examples/native-boing-tutorial`](https://github.com/Boing-Network/boing.network/tree/main/examples/native-boing-tutorial).

## Runbooks

| Topic | Document |
|-------|----------|
| Operator hub | [TESTNET-RPC-INFRA.md](https://github.com/Boing-Network/boing.network/blob/main/docs/TESTNET-RPC-INFRA.md) |
| Fly.io hosting (former setup, rollback reference) | [FLY-IO.md](https://github.com/Boing-Network/boing.network/blob/main/docs/FLY-IO.md) |
| Runbook | [RUNBOOK.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RUNBOOK.md) · [PDF](https://boing.network/pdfs/RUNBOOK.pdf) |
| All environment variables | [ENVIRONMENT-VARIABLES.md](https://github.com/Boing-Network/boing.network/blob/main/docs/ENVIRONMENT-VARIABLES.md) |
| Copy-paste commands | [NODE-OPERATOR-COMMANDS.md](https://github.com/Boing-Network/boing.network/blob/main/docs/NODE-OPERATOR-COMMANDS.md) |
| systemd, Docker Compose, Kubernetes examples | [`tools/`](https://github.com/Boing-Network/boing.network/tree/main/tools) |
| Node listing API | [NETWORKS-API.md](https://github.com/Boing-Network/boing.network/blob/main/docs/NETWORKS-API.md) |
