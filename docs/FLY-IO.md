# Fly.io — hosted Boing testnet (former setup, rollback reference)

> ⚠️ **Hosting changed on 2026-12-05.** The hosted testnet validator, faucet and public RPC no longer run on Fly.io or a Cloudflare Worker. They run on our own server: Cloudflare proxy → Cloudflare Tunnel → a local build of `workers/public-rpc-gateway` (same allow-list and per-IP limits, no Workers daily cap) → the node. Fly `boing-testnet-1` is **stopped and kept only for rollback**, and its bootnode address `/ip4/169.155.48.188/tcp/4001` no longer answers. New nodes join through the dedicated bootnode `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` (since 2026-12-06). Where this page says to point `testnet-rpc.boing.network` at the Worker or Fly, or never at a tunnel, read it as the former setup.

> 👋 **Everyday users:** you call `https://testnet-rpc.boing.network/` — you do not SSH to Fly.  
> 🛠️ **Developers:** that hostname is a Cloudflare Worker in front of Fly `boing-testnet-1`. Never point it at a home tunnel.  
> 🛰️ **Operators:** this is the canonical hosted cluster. First deploy creates **new chain state** on volumes.

Run **`boing-node`** on [Fly.io](https://fly.io): a validator with faucet and public JSON-RPC.

This is the **canonical hosted testnet**. Public JSON-RPC at `https://testnet-rpc.boing.network/` is served by the Cloudflare Worker in [`workers/public-rpc-gateway`](../workers/public-rpc-gateway/) (health-checked proxy to `boing-testnet-1`). The first Fly deploy creates **new chain state** on volumes — it is not the old home-lab / tunnel ledger unless you restore that volume.

```mermaid
flowchart LR
  Client[Wallets / explorer / dApps] --> GW[public-rpc-gateway]
  GW -->|"X-Boing-Origin-Gate"| F1[Fly boing-testnet-1]
```

Public clients hit **one** Worker hop: gateway → `https://boing-testnet-1.fly.dev` with **`X-Boing-Origin-Gate`** (`BOING_ORIGIN_GATE_TOKEN`). Do **not** route every RPC through `boing-origin-access-proxy` (that double-counts Free Worker invocations). Access on `origin-testnet.boing.network` is **break-glass only**.

**Related:** [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md), [INFRASTRUCTURE-SETUP.md](INFRASTRUCTURE-SETUP.md), [RUNBOOK.md](RUNBOOK.md), [`tools/boing-node-public-testnet.env.example`](../tools/boing-node-public-testnet.env.example), [`workers/public-rpc-gateway/README.md`](../workers/public-rpc-gateway/README.md).


## What gets deployed

| Fly app | Role | HTTPS RPC | P2P |
|---|---|---|---|
| **`boing-testnet-1`** | Validator + faucet + origin RPC (behind Worker) | `https://boing-testnet-1.fly.dev/` (ops/failover; **not** the wallet URL) | TCP **4001** |

`boing-testnet-2` was **re-deployed 2026-11-13** (H10 close) as a second open-validator node at the same VM cost class as testnet-1 (`shared-cpu-2x` / `2048mb`, under ~$1/day). Template: [`fly.testnet-2.toml`](../fly.testnet-2.toml) + [SECOND-VALIDATOR-RUNBOOK.md](SECOND-VALIDATOR-RUNBOOK.md). Do **not** claim BFT HA until `validator_count ≥ 4`.

### Public RPC edge

- **Wallet / dApp / explorer RPC URL:** `https://testnet-rpc.boing.network/` (Worker WAF, method allow-list, body caps).
- **Origin gate:** when Fly `BOING_ORIGIN_GATE_TOKEN` is set, naked `*.fly.dev` JSON-RPC returns **401** without matching `X-Boing-Origin-Gate` (`GET|HEAD /live` exempt for Fly health). The public gateway injects that header from the same-named Worker secret.
- **`*.fly.dev`:** operator / break-glass only (must send origin gate). Cloudflare Access on `origin-testnet.boing.network` is the human break-glass path — **not** the public RPC hot path. Operator methods still require `BOING_OPERATOR_RPC_TOKEN` (`-32057` without it).
- **Rate profile:** `fly.testnet-1.toml` uses **`BOING_RATE_PROFILE=mainnet`**. Do **not** set `dev` on a publicly reachable origin ([RUNBOOK.md](RUNBOOK.md) §2, [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md)).

### Consensus / capacity honesty

Public testnet is a **single-validator soak** (`validator_count: 1` on the live tip). It is **not** multi-validator BFT and **not HA**. A second Fly app is optional ops practice ([SECOND-VALIDATOR-RUNBOOK.md](SECOND-VALIDATOR-RUNBOOK.md)); BFT claims need `n ≥ 4`. PHASE7 **256 MiB** blob caps are active on a **2 GiB** VM — large Puts can OOM; prefer smaller blobs or scale memory before advertising heavy media load ([BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md)).

The live app:

- Uses the repo-root [`Dockerfile`](../Dockerfile) (release `boing-node`)
- Persists `--data-dir` on a Fly volume (`boing_data` → `/data`)
- Stays running (`auto_stop_machines = "off"`, `min_machines_running = 1`)
- Sets **`BOING_CHAIN_ID=6913`**, **`BOING_CHAIN_NAME=Boing Testnet`**, browser CORS for the official sites
- Requires **`BOING_OPERATOR_RPC_TOKEN`** for operator QA RPCs
- Sets **`BOING_BLOB_GET_REQUIRE_AUTH=1`** so JSON-RPC blob bytes match HTTP download auth
- Optional fee market: set **`BOING_MICRO_FEES_ACTIVATION_HEIGHT`**, then **`npm run apply-micro-fee-policy`** for Solana-like micro fees ([OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md))

Only **testnet-1** runs `--validator` today. Companion + dual-/quad-validator promotion steps: [SECOND-VALIDATOR-RUNBOOK.md](SECOND-VALIDATOR-RUNBOOK.md) (also [TESTNET.md](TESTNET.md) §1, [RUNBOOK.md](RUNBOOK.md) §8.1). Do **not** claim HA while `validator_count` is 1.

## Prerequisites

- [flyctl](https://fly.io/docs/flyctl/install/) authenticated (`fly auth whoami`)
- A Fly organization (default script org: **`personal`**)
- From this repository root

## One-command deploy

```bash
./scripts/fly-deploy-testnet.sh
```

The script creates the app, a 10 GB volume in **`iad`**, IPs, an operator token secret, builds on Fly’s remote builder, and deploys **testnet-1**. (A companion full node needs `FLY_APP_2` and `FLY_CONFIG_2`.)

On Windows Git Bash, the script sets **`MSYS_NO_PATHCONV=1`** so `/ip4/...` bootnode multiaddrs are not rewritten as filesystem paths.

Override names/region:

```bash
FLY_ORG=personal FLY_REGION=iad FLY_APP_1=boing-testnet-1 \
  ./scripts/fly-deploy-testnet.sh
```

## Manual deploy

```bash
fly apps create boing-testnet-1 --org personal
fly volumes create boing_data --region iad --size 10 -a boing-testnet-1 -y
fly secrets set BOING_OPERATOR_RPC_TOKEN="$(openssl rand -hex 24)" -a boing-testnet-1

fly deploy --config fly.testnet-1.toml --remote-only --ha=false
```

Config lives at the repo root so the Docker context includes `Cargo.toml` and `crates/`: [`fly.testnet-1.toml`](../fly.testnet-1.toml). Entrypoint: [`deploy/fly/entrypoint.sh`](../deploy/fly/entrypoint.sh).

## Verify

```bash
curl -fsS https://boing-testnet-1.fly.dev/live
curl -fsS -A boing-sdk/json-rpc -X POST https://boing-testnet-1.fly.dev/ \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'

export BOING_RPC_URL=https://boing-testnet-1.fly.dev/
# from examples/native-boing-tutorial after boing-sdk build:
npm run preflight-rpc
```

Height stays **0** until a transaction commits (a faucet request is enough). That matches local single-validator behavior: blocks are produced when the mempool is non-empty ([RUNBOOK.md](RUNBOOK.md)).

Restarts keep the tip: the node writes `chain/blocks/0.bin` on first start if it was missing, then reloads later heights from the volume.

## Public bootnodes

- **HTTPS RPC** uses Fly’s shared IPv4 + `*.fly.dev`.
- **Public P2P** (`/ip4/…/tcp/4001`) needs a **dedicated IPv4** on the app (`fly ips allocate-v4`). Shared anycast IPv4 is HTTP-only.
- Hosted public bootnode: **`/ip4/169.155.48.188/tcp/4001`** (`boing-testnet-1`). Companion `boing-testnet-2` peers over 6PN (`/dns6/boing-testnet-1.internal/tcp/4001`); keep the public gateway on testnet-1 only.

### Peer connectivity and recovery

- Bootnodes (`BOING_BOOTNODES` + optional `BOING_EXTRA_BOOTNODES`) are **kept connected**: dialed at startup, then redialed with exponential backoff (2 s doubling to 60 s) whenever they are not connected. Remote restarts, proxy restarts and dropped TCP paths heal on their own, without restarting the node.
- A libp2p `ping` runs every 15 s on each connection. A connection that misses a ping for 20 s is closed and then redialed.
- The block-sync loop asks a connected peer for `height + 1` every 2 s and chains requests while it is behind, so a node that missed gossip catches up once a peer is back.
- `boing_health` returns `p2p: { peer_count, bootnodes, bootnodes_connected }` (read-only).
- Logs record `P2P: connection established …` and `P2P: peer disconnected … cause=…` (WARN when peers reach 0).

Publish dedicated IPv4 multiaddrs in `PUBLIC_BOOTNODES` / [TESTNET.md](TESTNET.md) §6 when you want community nodes to join this hosted net.

## Public RPC edge

`https://testnet-rpc.boing.network/` is a Cloudflare Worker ([`workers/public-rpc-gateway`](../workers/public-rpc-gateway/)) that:

1. Probes **`GET /live`** on each configured Fly origin (with origin-gate header when configured).
2. Proxies JSON-RPC **POST /** (and node probe paths) to a live backend — default **`RPC_BACKENDS=https://boing-testnet-1.fly.dev`** (single Worker hop).
3. With a single backend (`boing-testnet-1`), there is no multi-origin failover; optional extra origins can be listed in **`RPC_BACKENDS`**.
4. Fans out **`boing_submitTransaction`** to **all** configured backends so contract deploys reach the validator when more than one origin is listed.

Do **not** point that hostname at a home Cloudflare Tunnel. A down laptop or `cloudflared` process is what produced explorer HTTP **530**. Do **not** set `RPC_BACKENDS=service:ORIGIN_PROXY` on the Free plan for every request — that routes through `boing-origin-access-proxy` and doubles Worker invocations.

```bash
cd workers/public-rpc-gateway && npm run deploy
curl -fsS https://testnet-rpc.boing.network/__gateway/health
export BOING_RPC_URL=https://testnet-rpc.boing.network/
# from examples/native-boing-tutorial after boing-sdk build:
npm run preflight-rpc
```

Keep **`BOING_CANONICAL_NATIVE_*`** in sync if you bootstrap DEX contracts on this chain. `boing.observer` also failsover to the Fly origins if the public hostname is down.

## Media blobs / capacity (live)

| Knob | Public testnet value |
|------|----------------------|
| Admission | `BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT=1200` |
| PHASE7 cap | `BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT=1306` → **256 MiB** consensus |
| BLS flip | unset (Ed25519 tx **32** multi-pin default) |
| VM size | **shared-cpu-2x / 2 GiB** in `fly.testnet-1.toml` (cost cut 2026-10-31; observed RSS ~0.5 GiB, peak 1.3 GiB; on OOM / exit 137 step up to 4096mb first; rollback `fly scale vm performance-2x --memory 8192 -a boing-testnet-1`) |
| Large Put body | `BOING_RPC_MAX_BODY_MB=600` on the Fly secret (gateway Worker still **8 MiB** request cap) |

Phases **1–33** media + Phase **34** download ACL are documented in [BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md). Block JSON uses **`0x` hex** byte fields; explorers should pass **`include_code: false`** for slim stubs under the gateway response cap.

## Ops

| Action | Command |
|---|---|
| Logs | `fly logs -a boing-testnet-1` |
| SSH | `fly ssh console -a boing-testnet-1` |
| Restart | `fly machines restart -a boing-testnet-1` |
| Scale (keep 1) | Do not autostop; validators must stay up |
| Secret rotate | `fly secrets set BOING_OPERATOR_RPC_TOKEN=… -a boing-testnet-1` |
| Bump advisory SDK hint | `fly secrets set BOING_RECOMMENDED_SDK_VERSION=0.5.39 -a boing-testnet-1` (restarts machines; keeps volume). Confirm via `boing_getNetworkInfo.client_hints.recommended_sdk`. |

## Upgrade / restart public RPC node

Use this when you are about to **replace or restart** the `boing-node` process behind **public testnet JSON-RPC** (Fly **`boing-testnet-1`** behind `https://testnet-rpc.boing.network/`).

### Before the change

1. **Note current height:** `npm run check-testnet-rpc` with **`BOING_RPC_URL`**, or `curl` **`boing_chainHeight`**.
2. **Build from the commit** you intend to ship: `cargo build --release -p boing-node` (or CI / Fly remote builder).
3. **Run tests** on that tree: `cargo test` (and `boing-sdk` **`npm test`** if RPC or SDK behavior changed).

### Deploy / restart (hosted Fly — preferred)

1. Keep **`fly.testnet-1.toml`** VM size at **shared-cpu-2x / 2 GiB** (since 2026-10-31; watch for OOM / exit 137 and step up to 4096mb first).
2. Preserve secrets: operator token, **`BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT=1200`**, **`BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT=1306`**, `BOING_RPC_MAX_BODY_MB`, blob download tokens if set.
3. Deploy: `fly deploy --config fly.testnet-1.toml --remote-only --ha=false` (see [One-command deploy](#one-command-deploy)).
4. Confirm `GET /live` on Fly and `GET https://testnet-rpc.boing.network/__gateway/health` (single backend).

Env reminders: **`BOING_CHAIN_ID=6913`**, **`BOING_CHAIN_NAME=Boing Testnet`**, DEX discovery **`BOING_CANONICAL_NATIVE_*`**, micro fees ([OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md)). Template: [`tools/boing-node-public-testnet.env.example`](../tools/boing-node-public-testnet.env.example).

### Self-hosted / lab restart (optional)

1. Same genesis / data dir unless intentional reset.
2. Flags aligned with prior ops ([RUNBOOK.md](RUNBOOK.md) §8.1).
3. If you expose a **private** hostname via Cloudflare Tunnel, do **not** retarget production `testnet-rpc` ([INFRASTRUCTURE-SETUP.md](INFRASTRUCTURE-SETUP.md)).

Replace binary from official zip: Windows `.\scripts\upgrade-boing-node-from-release.ps1`; Linux/macOS `./scripts/upgrade-boing-node-from-release.sh`. Or `cargo build --release -p boing-node`.

### After the change (from the internet)

1. **`npm run preflight-rpc`** (or **`check-testnet-rpc`**) with **`BOING_RPC_URL=https://testnet-rpc.boing.network/`**.
2. **`boing_getNetworkInfo`** — confirm **`chain_id` 6913**.
3. Smoke methods you rely on ([RPC-API-SPEC.md](RPC-API-SPEC.md)).
4. HTTP **530** / **1033** → Worker DNS + Fly `/live` ([RUNBOOK.md](RUNBOOK.md) §8.3).

### Rollback

Keep the previous binary / image tag; restore and restart; re-run after-change checks.

### Repo CI parity

`.github/workflows/boing-sdk-rpc-integration.yml` runs `check-testnet-rpc`, SDK verify, indexer tick, and related smokes against a local node on **8545**. Match that flow on staging when possible.

