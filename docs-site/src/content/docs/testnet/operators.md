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

The public RPC and faucet run on our own server. Inbound peer discovery uses the separate [official bootnode](/nodes/bootnodes/). The hosted endpoint and the validator set are distinct. Read `consensus.validator_count` in `boing_getNetworkInfo` to check current membership.

Use [testnet-v0.1.40](/nodes/run-a-node/) before block 420,000. Verify `execution_safety_activation_height` on each node, including followers and replay tools.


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
| Public RPC upgrades | [Upgrade checklist](https://github.com/Boing-Network/boing.network/blob/main/docs/PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md) |
| Runbook | [RUNBOOK.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RUNBOOK.md) · [PDF](https://boing.network/pdfs/RUNBOOK.pdf) |
| All environment variables | [ENVIRONMENT-VARIABLES.md](https://github.com/Boing-Network/boing.network/blob/main/docs/ENVIRONMENT-VARIABLES.md) |
| Copy-paste commands | [NODE-OPERATOR-COMMANDS.md](https://github.com/Boing-Network/boing.network/blob/main/docs/NODE-OPERATOR-COMMANDS.md) |
| systemd, Docker Compose, Kubernetes examples | [`tools/`](https://github.com/Boing-Network/boing.network/tree/main/tools) |
| Node listing API | [NETWORKS-API.md](https://github.com/Boing-Network/boing.network/blob/main/docs/NETWORKS-API.md) |
