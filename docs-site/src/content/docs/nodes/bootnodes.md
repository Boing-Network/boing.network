---
title: Bootnodes
description: The status of the official Boing public testnet bootnode, and addresses you should no longer use.
---

A **bootnode** is a stable peer your node dials first to find the rest of the network. Pass it with
`--bootnodes` (or `BOING_BOOTNODES` in Docker). Separate several addresses with commas.

## Official bootnode

:::caution[Peer joining is paused]
There is **no public bootnode right now**. On 2026-12-04 the hosted validator moved off Fly.io to a server
that does not accept incoming peers, and the old Fly address stopped answering. Until a new bootnode is
published, a new node can't connect to the public testnet and sync.

The public RPC (`https://testnet-rpc.boing.network/`), the faucet, Boing Express and Boing Observer keep
working as normal. We'll publish the new address here, on
[boing.network/bootnodes](https://boing.network/bootnodes) and in the
[Discord](https://discord.gg/K3w9nbUw4N) when peering reopens.
:::

When a bootnode is published, the same list also appears as JSON at
[boing.network/api/networks](https://boing.network/api/networks) (`meta.official_bootnodes`, format in
[NETWORKS-API.md](https://github.com/Boing-Network/boing.network/blob/main/docs/NETWORKS-API.md)).

## Retired addresses

Remove these from your configuration. Dialing them only adds a failed connection on every start.

| Multiaddr | Host | Retired |
|-----------|------|---------|
| `/ip4/169.155.48.188/tcp/4001` | Fly.io `boing-testnet-1` | 2026-12-04 (machine stopped) |
| `/ip4/109.105.220.118/tcp/4001` | Fly.io `boing-testnet-2` | 2026-10-24 |

## Check that you can reach a bootnode

```bash
nc -vz <bootnode-ip> 4001
```

A successful TCP connect means your network allows the connection. From a checkout of the repository,
`npm run public-testnet-node-preflight` checks the bootnode, your local node, and the public tip together.

If the bootnode is reachable but your node does not sync, see [Troubleshooting](/nodes/troubleshooting/).

## Run your own bootnode

Any synced node with a static public IP and inbound TCP 4001 open can act as a bootnode for others. Share its
multiaddr (`/ip4/<public-ip>/tcp/4001`) in the [Discord](https://discord.gg/K3w9nbUw4N) or list it through the
[operator registration](https://boing.network/testnet/register/operator) page. The peer id stays stable because
it is stored in `<data-dir>/p2p_identity.key`.
