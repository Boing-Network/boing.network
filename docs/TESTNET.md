# Boing Network — Testnet

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.
>
> [Builder Grants](https://boing.network/build/grants) applications are open. [Bug bounties](https://boing.network/bug-bounty) have separate rules. Quest rewards remain a draft. Testnet BOING has no cash value and participation creates no automatic mainnet claim.

> **Operator upgrade required before block 420,000.** Use a node that reports `execution_safety_activation_height` of 420000 in `boing_getNetworkInfo`. The v0.1.39 binaries predate these [execution rules](EXECUTION-SAFETY.md). Upgrade one node at a time and verify finality before proceeding.

> 👋 **Everyday users:** create a [wallet](https://boing.express), request testnet BOING at [the faucet](https://boing.network/faucet), then watch it on [boing.observer](https://boing.observer). You do **not** need to run a node.  
> 🛠️ **Developers:** public RPC is `https://testnet-rpc.boing.network/`. Smoke with `npm run preflight-rpc` from the tutorial package.  
> 🛰️ **Operators:** Part 1 (nodes + bootnodes), [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md), and §9 release tags.

> **Incentivized testnet status:** The incentivized testnet is not currently running. We hope to run one in the future; announcements will be posted on our official channels. Running a testnet node is currently not incentivized. **Testnet Passport:** verified activity may be considered for any future program; it is not a promise of tokens or a mainnet claim ([TESTNET-PASSPORT.md](TESTNET-PASSPORT.md)). Plain framing: [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md).

**Purpose:** Single guide for joining the testnet, using the Testnet Portal, and the design notes for a future incentivized testnet program (readiness, promotion, mainnet migration).  
**References:** [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) (single map: testnet ops + public RPC + infra), [RUNBOOK.md](RUNBOOK.md), [TESTNET.md](TESTNET.md#31-readiness--launch), [RPC-API-SPEC.md](RPC-API-SPEC.md), [INFRASTRUCTURE-SETUP.md](INFRASTRUCTURE-SETUP.md), [NETWORKS-API.md](NETWORKS-API.md), [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md)

```mermaid
flowchart LR
  subgraph skipNode [No node required]
    W[👛 Wallet] --> F[🚰 Faucet]
    F --> E[🔭 Explorer]
  end
  subgraph runNode [Run infrastructure]
    B[Bootnodes] --> N[boing-node]
    N --> R[Public RPC gateway]
  end
  skipNode --> R
```

| I want to… | Do this |
|---|---|
| 👛 Use the chain today | [boing.express](https://boing.express) → [faucet](https://boing.network/faucet) → [explorer](https://boing.observer) |
| 📡 Call JSON-RPC | `POST https://testnet-rpc.boing.network/` with `boing_health` / `boing_chainHeight` |
| 📦 Node packages | Release zips and defaults via `GET https://boing.network/api/networks` ([NETWORKS-API.md](NETWORKS-API.md)) |
| 🛰️ Join as a validator | Part 1 below: P2P listen + hosted bootnodes + faucet + Bond |

**Hosted bootnode:** `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` — a dedicated non-validator bootnode (since 2026-12-06). Since 2026-12-05 the hosted validator, faucet and public RPC run on our own server behind Cloudflare (the RPC gateway is the same `workers/public-rpc-gateway` code, run locally); that server accepts no inbound peers, so new nodes join through the bootnode. Retired: `/ip4/169.155.48.188/tcp/4001` (Fly `boing-testnet-1`, stopped 2026-12-04) and `/ip4/109.105.220.118/tcp/4001` (`boing-testnet-2`, 2026-10-24).

---

## Table of Contents

- [Part 1 — Join Testnet](#part-1--join-testnet) — Run nodes, bootnodes, faucet, single vs multi-node ([§9 release tags](#9-ship-a-new-testnet-node-binary-release-tags))
- [Part 2 — Testnet Portal](#part-2--testnet-portal) — Registration, dashboards, community quests
- [Part 3 — Incentivized Testnet](#part-3--incentivized-testnet) — Readiness, promotion, mainnet migration

---

# Part 1 — Join Testnet

Run nodes on the testnet, get testnet BOING from the faucet, and join as a validator or developer.

## 1. Single node vs multi-node

| Mode | Use case | How to run |
|------|----------|------------|
| **Single node** | Local dev, trying the chain alone, no P2P | Run `boing-node` **without** `--p2p-listen`. The node runs in isolation: it produces blocks if `--validator`, and serves RPC. No other peers. |
| **Multi-node testnet** | Public testnet: many nodes syncing and validating together | Run `boing-node` **with** `--p2p-listen` and `--bootnodes`. Your node joins the P2P network, syncs blocks from peers, and (if `--validator`) can produce blocks when it's the leader. For **multi-validator BFT** (votes over P2P), also set `--validators` / `BOING_VALIDATORS` and `--validator-key` / `BOING_VALIDATOR_KEY` (see [RUNBOOK.md](RUNBOOK.md) §8.1). Default without those flags remains single-validator. |

**Summary:**  
- **Single node** = one machine, one chain, no peer discovery. Good for "run a chain on my laptop."  
- **Multi-node** = many nodes connected via P2P; they discover each other using **bootnodes** and stay in sync.

## 2. What are bootnodes?

**Bootnodes** are well-known peer addresses that new nodes **dial on startup** to join the network. Without them, a node with P2P enabled would only see peers on the same LAN (via mDNS). With bootnodes, your node can connect to the public testnet even from home.

- **Format:** Multiaddr, e.g. `/ip4/1.2.3.4/tcp/4001` (IP + port where a testnet node is listening).
- **Who runs them:** Usually the team or community; they run a node with a stable IP and publish its address.
- **How you use them:** Pass `--bootnodes /ip4/.../tcp/4001,/ip4/.../tcp/4002` when starting your node (comma-separated).

Example (official public testnet bootnode; see [§6](#6-bootnode-list-testnet)):

```bash
./boing-node --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  --rpc-port 8545 --data-dir ./boing-data
```

To join the **public** testnet you also need the four consensus settings in §4.

## 3. Running a single node (no P2P)

```bash
cargo build --release

# Full node (no block production)
./target/release/boing-node --rpc-port 8545 --data-dir ./data

# Validator (produces blocks)
./target/release/boing-node --validator --rpc-port 8545 --data-dir ./data
```

RPC: `http://127.0.0.1:8545/`. No bootnodes needed.

## 4. Running on the multi-node testnet

Step-by-step guides: [Run a full node](https://docs.boing.network/nodes/run-a-node/) and [Become a validator](https://docs.boing.network/nodes/validator/) on docs.boing.network. Full reference: [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md).

1. **Get a binary:** Download [`testnet-v0.1.40`](https://github.com/Boing-Network/boing.network/releases/tag/testnet-v0.1.40) before block 420,000 or build the tag with `cargo build --release -p boing-node -p boing-cli`.

2. **Start with the testnet consensus settings, P2P and the bootnode.** These four values must match the public nodes; with `BOING_CHAIN_ID=6913` the node applies the rest of the testnet preset (genesis, fee history, activation heights):

   ```bash
   export BOING_CHAIN_ID=6913 BOING_VALIDATOR_SET=open \
          BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
   ./boing-node \
     --data-dir ./boing-data \
     --p2p-listen /ip4/0.0.0.0/tcp/4001 \
     --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
     --rpc-port 8545
   ```

   Do not set `--validators` / `BOING_VALIDATORS` or other consensus heights; the preset supplies them.

3. **Get testnet BOING** from the [Faucet](https://boing.network/faucet) (see §5).

4. **Become a validator (optional):** register with a **100 BOING bond** from the Boing Express **Validate** tab or `boing validator register`, then restart the node with `--validator` and `BOING_VALIDATOR_KEY`. You join at the next epoch (every 100 blocks). See [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md). The stake-weighted mode (`BOING_VALIDATOR_SET=stake`) is implemented but **not active** on the public testnet.

## 5. Faucet (testnet BOING)

Testnet nodes can expose a **faucet** so users get test BOING for free.

### 5.1 RPC method: `boing_faucetRequest`

When the node is started with **`--faucet-enable`**, it accepts:

| Method | Params | Description |
|--------|--------|-------------|
| `boing_faucetRequest` | `[hex_account_id]` | Send **20** testnet BOING (`FAUCET_DISPENSE_AMOUNT` in `crates/boing-node/src/faucet.rs`; the RPC `amount` field reports what was sent) to the given account (32-byte hex). After the 18-decimal switch (height **1050**), ledger amounts are base units (`20 × 10^18`); a simple transfer costs about **0.021 BOING** at full fee schedule (**~0.00021 BOING** with micro fees), so one faucet fill covers many transfers. A few requests cover the **100 BOING** validator registration bond. Rate limit: **1 request per 24 hours per account** (node `BOING_FAUCET_COOLDOWN_SECS`, default **86400**), node-wide **`BOING_FAUCET_MAX_PER_MINUTE`** (default **30**) and **`BOING_FAUCET_MAX_PER_HOUR`** (default **120**). The public RPC edge (`workers/public-rpc-gateway`) also enforces the 24 h per-address cooldown (`FAUCET_ADDRESS_COOLDOWN_SECS`), **3 successful requests per IP per day** (`FAUCET_IP_MAX_PER_DAY`) and refuses faucet calls inside batches; blocked requests return HTTP 429 with JSON-RPC `-32016` and `error.data.reason` / `retry_after_secs`. |

**Example (curl):**

```bash
# Your account ID as 32-byte hex (e.g. from your wallet)
curl -s -X POST http://127.0.0.1:8545/ -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_faucetRequest","params":["0xYOUR_32_BYTE_ACCOUNT_ID_HEX"]}'
```

**Response (success):**

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "ok": true,
    "amount": 20,
    "to": "hex_account_id",
    "message": "Check your wallet; tx is in the mempool."
  }
}
```

**Notes:**

- Only nodes started with `--faucet-enable` support this. **Do not use on mainnet.**
- The faucet signs with a **secret** key: `BOING_FAUCET_SECRET_KEY_FILE` (a file with the 32-byte key as hex) or `BOING_FAUCET_SECRET_KEY_HEX`. On the public testnet (chain 6913) the node refuses `--faucet-enable` without one. Keep the key only on the faucet node; never commit it.
- The genesis faucet key is derived from a public seed (`hash("boing-testnet-faucet-v1")`, account `0x1e1a11f9…3615`), so anyone can spend from that account. It was retired on 2026-12-17 and its balance moved to the secret-key account. Local devnets (any other chain id) still fall back to it; `BOING_FAUCET_ALLOW_PUBLIC_SEED=1` forces it on 6913. **Mainnet never runs a faucet** (the node refuses `--faucet-enable` on chain id 6914, and the genesis faucet account is reserved).
- Each request sends **20** (`FAUCET_DISPENSE_AMOUNT`); the RPC response `amount` reports the amount actually sent.
- If you get "Faucet cooldown", wait until the time in the message (24 hours per address by default) and try again.

### 5.2 Public faucet page

The website provides a **dedicated faucet page** at [boing.network/faucet](https://boing.network/faucet) (or your deployment path). Enter your account ID (hex) and request testnet BOING; the page calls the testnet RPC's `boing_faucetRequest` for you.

**Testnet RPC URL:** `https://testnet-rpc.boing.network/` (also on the [Testnet](https://boing.network/testnet/join) page).

### 5.3 Native constant-product AMM pool (chain 6913)

The in-ledger **MVP constant-product pool** is a normal **32-byte contract `AccountId`**. Integrators should read **`boing_getNetworkInfo.end_user.canonical_native_cp_pool`** on public RPC (or set **`REACT_APP_BOING_NATIVE_AMM_POOL`** on a private chain). The public testnet publishes **`0x5b60d6f8514d1a8a40340fa354951d778b0821cd3ff7e534d0bea50f67d38976`** (and related `canonical_native_*` module ids) on `end_user` (verified **2026-12-27**). Always prefer the live RPC snapshot over embedded SDK/website hexes after a rotation. New pool rotations: [OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md](OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md).

## 6. Bootnode list (testnet)

Public testnet connectivity (as of **2026-11-24**):

- **Website:** [boing.network/testnet/join](https://boing.network/testnet/join) and [Bootnodes](https://boing.network/bootnodes) (`website/src/config/testnet.ts` or env **`PUBLIC_BOOTNODES`**)
- **Networks API:** `GET https://boing.network/api/networks` — release tag, bootnodes and download listing for clients
- **RPC:** `https://testnet-rpc.boing.network/` — smoke: **`npm run preflight-rpc`**, **`npm run verify-public-testnet-rpc`**, **`npm run verify-qa-alignment`**
- **Explorer:** [boing.observer](https://boing.observer) — token/NFT metadata on `/asset/:address` and `/tokens`

| Bootnode | Multiaddr | Notes |
|----------|-----------|-------|
| Primary | `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` | Dedicated bootnode (not a validator, no RPC), since 2026-12-06 |
| ~~Former primary~~ | ~~`/ip4/169.155.48.188/tcp/4001`~~ | Fly.io `boing-testnet-1`, **stopped 2026-12-04**. Remove it from your config. |
| ~~Secondary~~ | ~~`/ip4/109.105.220.118/tcp/4001`~~ | `boing-testnet-2`, **retired 2026-10-24**. Remove it from your config. |

**Operator maintenance:**

1. **Bootnodes:** Keep at least one stable P2P listener on **4001**; update the table when adding another IP.
2. **Public RPC:** The hosted node on our own server, behind Cloudflare and the local RPC gateway, at **`https://testnet-rpc.boing.network/`**. Publish **`BOING_CANONICAL_NATIVE_*`** per [`tools/boing-node-public-testnet.env.example`](../tools/boing-node-public-testnet.env.example).
3. **Genesis:** All validators must share genesis so the faucet account holds testnet BOING.
4. **Docs:** Incentive program — [Part 3](#part-3--incentivized-testnet). Critical path — [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) §3 (go-live) and [Part 3](#part-3--incentivized-testnet) below.

**Local multi-node dev** (no public bootnodes required):

**Terminal 1 (first node):**

```bash
./target/release/boing-node --p2p-listen /ip4/127.0.0.1/tcp/4001 --validator --rpc-port 8545
```

**Terminal 2 (second node, dials the first):**

```bash
./target/release/boing-node --p2p-listen /ip4/127.0.0.1/tcp/4002 \
  --bootnodes /ip4/127.0.0.1/tcp/4001 \
  --rpc-port 8546
```

## 7. Two-node setup on Windows

**Goal:** One **validator** and one **full node** on separate Windows PCs, both joined to the public testnet.

| Need | How |
|------|-----|
| Correct **`boing-node` build** | Zips from the latest [GitHub release](https://github.com/Boing-Network/boing.network/releases) or **`GET https://boing.network/api/networks`** ([NETWORKS-API.md](NETWORKS-API.md)) |
| **Bootnodes + P2P** | Pass **`--bootnodes`** and **`--p2p-listen`** ([§6](#6-bootnode-list-testnet)) |
| **Validator** | One machine with **`--validator`** and a staked account |
| **Full node** | Second machine **without** **`--validator`** — local RPC for tools |

**Automated preflight** (from a `boing.network` clone):

```bash
npm run public-testnet-node-preflight
# lighter: npm run compare-local-public-tip
```

| Variable | Default | Purpose |
|----------|---------|---------|
| **`BOING_LOCAL_RPC_URL`** | `http://127.0.0.1:8545` | Local node JSON-RPC |
| **`BOING_PUBLIC_RPC_URL`** | `https://testnet-rpc.boing.network` | Reference tip + `chain_id` |
| **`BOING_SYNC_MAX_LAG`** | `256` | Max blocks local may trail public |

**Manual checklist:** outbound/inbound TCP **4001**; **one** validator process per staked identity; same network settings on both PCs; public tunnel only if **you** publish RPC to others.

See also [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md), [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md), [NODE-OPERATOR-COMMANDS.md](NODE-OPERATOR-COMMANDS.md).

## 8. Incentivized testnet (summary)

When the Boing team runs an **incentivized testnet** (rewarding validators, developers, and users), the same testnet setup applies: use the published bootnodes and public RPC, get testnet BOING from the faucet for fees, and register a validator with a **100 BOING** bond (open registration; see [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md)). For incentive rules, duration (e.g. 2–4 weeks), launch checklist, promotion, and mainnet migration, see [Part 3 — Incentivized Testnet](#part-3--incentivized-testnet) below. Check the website and announcements for the current phase and any leaderboards or reward criteria.

## 9. Ship a new testnet node binary (release tags)

GitHub Actions builds **`release-{linux-x86_64,macos-aarch64,windows-x86_64}.zip`** when you push a tag matching `testnet*` or `v*` (see `.github/workflows/release.yml`).

1. Ensure `main` has the code you want shipped.
2. Create and push an **annotated** tag (example `testnet-v0.1.8`):

   ```bash
   git checkout main
   git pull
   git tag -a testnet-v0.1.8 -m "Testnet node: describe changes"
   git push origin testnet-v0.1.8
   ```

3. Wait for workflow **Release binaries** to finish. For **`testnet*`** tags the workflow **publishes** the release immediately so `https://github.com/.../releases/download/<tag>/...` works. For **`v*`** tags it may create a **draft** until you click **Publish release** in GitHub → Releases.
4. If downloads return HTTP **404**, the release is usually still a **draft** or uploads are incomplete — open **Releases** and confirm the assets exist.
5. Refresh Boing website D1 listing SHAs (from repo root or `website/`):

   ```bash
   node scripts/network-listings-release-sql.mjs testnet-v0.1.8
   node scripts/network-listings-release-sql.mjs testnet-v0.1.8 --apply
   # or: cd website && node scripts/network-listings-release-sql.mjs testnet-v0.1.8 [--apply]
   ```

6. Bump **`BOING_TESTNET_DOWNLOAD_TAG`** in **`website/functions/api/networks.js`** (and **`BOING_ZIP_SHA`**; also extend **`STALE_TESTNET_TAG_RE`** to include the previous tag, otherwise D1 rows still on that tag keep serving its URL and SHA) so **`GET /api/networks`** returns the new **`meta.boing_testnet_download_tag`**. Deploy **boing.network**; see [NETWORKS-API.md](NETWORKS-API.md).

### 9.1 Release checklist (ordered)

Use when shipping a new **`testnet-v0.1.x`** so release downloads, **`GET /api/networks`**, and D1 listings stay aligned.

**0. CI permissions** — If **Release binaries** builds zips but the release job fails with **HTTP 403**, ensure [`.github/workflows/release.yml`](../.github/workflows/release.yml) has **`permissions: contents: write`**. One-off recovery: `gh release create <tag> release-*.zip` from failed run artifacts.

**1. Tag and wait for assets**

1. Ensure `main` contains the code you want in the zips.
2. Push an annotated tag (example **`testnet-v0.1.8`**):

   ```bash
   git checkout main && git pull
   git tag -a testnet-v0.1.8 -m "Testnet node: describe changes"
   git push origin testnet-v0.1.8
   ```

3. Wait for **Release binaries** to finish. Confirm each asset returns **200**:
   - `release-windows-x86_64.zip`
   - `release-linux-x86_64.zip`
   - `release-macos-aarch64.zip`

**2. Pin SHA256 (Boing repo)**

```bash
node scripts/network-listings-release-sql.mjs testnet-v0.1.8
# optional: --apply
```

Paste the three zip hashes into **`website/functions/api/networks.js`** — `BOING_ZIP_SHA`. Empty or non-64-hex values skip integrity verification.

**3. D1 / listings**

- **boing.network:** apply generated SQL (e.g. **`website/migrations/2026-04-08-network-listings-boing-testnet-v0-1-8.sql`**) on **`boing-network-db`**.

**4. Deploy** — Merge, then rebuild **boing.network** on our server so **`/api/networks`** matches the release (a push alone no longer redeploys the site).

**5. Public RPC (separate)** — Updating listing URLs does **not** upgrade **`https://testnet-rpc.boing.network`**. Upgrade the hosted node on our server to the same **`boing-node`** build (the Fly steps in [FLY-IO.md](FLY-IO.md#upgrade--restart-public-rpc-node) apply only to the rollback machine).

**Also:** [WEBSITE-AND-DEPLOYMENT.md](WEBSITE-AND-DEPLOYMENT.md), [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md).

---

# Part 2 — Testnet Portal

A dedicated testnet portal where participants register as **developer**, **user**, or **node operator**, with role-specific dashboards, community pages, and metrics. Replaces the standalone quests page with a unified experience. References: [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md), [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md).

## 2.1 Overview

The **Testnet Portal** is the single place to:

- **Sign up** — Register with a testnet account ID and choose role: **Developer**, **User**, or **Node operator**.
- **Track metrics** — Each role has a dedicated dashboard and community page with relevant metrics.
- **Qualify for rewards** — Registration and activity feed into the incentivized testnet rules (Community & Grants pool). Developers have a dedicated portion of the ecosystem pool for **successful dApps** (mainnet); testnet dev participation qualifies for grants and recognition.

**Site structure:**

| Path | Purpose |
|------|---------|
| `/testnet` | Portal landing: choose role, register, or go to dashboard |
| `/testnet/register` | Registration form (account ID + role + optional contact) |
| `/testnet/developers` | Developers community + dashboard (dApps, metrics, link to dApp incentive pool) |
| `/testnet/users` | Users community + dashboard (quests, faucet, feedback) |
| `/testnet/operators` | Node operators community + dashboard (leaderboard, uptime, blocks) |

The **Join Testnet** hub is at `/testnet/join` (bootnodes, faucet, single-vs-multi). It links prominently to the portal for registration and dashboards. **Community Quests** live under **Users** at `/testnet/users/quests` (the old `/network/quests` URL redirects there).

## 2.2 Registration

- **Required:** Account ID (32-byte hex), Role (developer | user | node_operator).
- **Optional:** Email, Discord handle, GitHub username (for devs), node multiaddr (for operators).
- **Storage:** D1 table `portal_registrations`. One registration per account ID; role can be updated (e.g. user → developer) until testnet end.
- **API:** `POST /api/portal/register` — validate account_id and role; insert or update; return success. Rate limit per IP.
- **Verification:** No email verification required for Phase 1. Optional: later, link registration to on-chain identity (e.g. sign a message with the account key).

## 2.3 Role-Specific Dashboards & Metrics

### Developers

- **Community page:** `/testnet/developers` — Who's building, links to docs, SDK, CLI, and **success-based dApp incentives**.
- **Dashboard (per account):** Registered dApps; metrics placeholder (fees, tx count when indexer/RPC supports it). **Rewards:** Testnet BOING, bug bounties, dApp recognition; mainnet eligibility for grants and dApp incentive pool.

### Users

- **Community page:** `/testnet/users` — Quests, faucet link, feedback. **Dashboard:** Quest progress, faucet/first tx badges. **Testnet Passport:** verified activity is recorded and may be considered for any future program — not a promise of tokens, an airdrop, or a mainnet claim. See [TESTNET-PASSPORT.md](TESTNET-PASSPORT.md).

### Node operators

- **Community page:** `/testnet/operators` — How to run a node, bootnodes, leaderboard. **Dashboard:** Validator metrics (blocks, uptime when available), leaderboard. **Rewards:** Testnet BOING (blocks) + leaderboard/uptime; mainnet allocation or NFT for top N (capped).

## 2.4 Data Model (D1)

```sql
CREATE TABLE IF NOT EXISTS portal_registrations (
  account_id_hex TEXT PRIMARY KEY,
  role TEXT NOT NULL,
  email TEXT,
  discord_handle TEXT,
  github_username TEXT,
  node_multiaddr TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS portal_dapps (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  contract_hex TEXT NOT NULL,
  owner_account_hex TEXT NOT NULL,
  name TEXT,
  registered_at TEXT NOT NULL,
  UNIQUE(contract_hex)
);
CREATE INDEX IF NOT EXISTS idx_portal_dapps_owner ON portal_dapps(owner_account_hex);
```

## 2.5 API (website Pages Functions, served from our own server)

| Method | Path | Purpose |
|--------|------|---------|
| POST | `/api/portal/register` | Register or update role |
| GET | `/api/portal/me?account_id_hex=0x...` | Registration + role-specific summary |
| GET | `/api/portal/leaderboard?role=node_operator&limit=20` | Leaderboard for operators |
| POST | `/api/portal/dapps` | Register a dApp (dev only) |
| GET | `/api/portal/me?account_id_hex=0x...` | Tracks + quest progress (all tracks) |

## 2.6 Implementation Phases

| Phase | Scope |
|-------|--------|
| **Phase 0** | Static portal: landing, register, community pages with placeholders. |
| **Phase 1** | D1 + API: register, me; dashboards show "Registered as X" and (users) link to quests. |
| **Phase 2** | Quest integration: quest list and progress; on-chain verification for faucet/first_tx. |
| **Phase 3** | Operator metrics: leaderboard and per-account blocks/uptime from indexer or RPC. |

## 2.7 Community Quests

Community quests are user-facing tasks (e.g. "Use the faucet", "Send a transaction", "Share feedback") that qualify participants for testnet rewards. Completion can be **auto-verifiable on-chain** or **manual with proof**.

### Quests (Testnet Passport rules v1.0.0)

Source of truth: [`website/src/config/passport-rules-v1.json`](../website/src/config/passport-rules-v1.json), published at [`/testnet/passport/rules-v1.json`](https://boing.network/testnet/passport/rules-v1.json). Full design: [TESTNET-PASSPORT.md](TESTNET-PASSPORT.md).

| Quest ID | Name | Tracks | Verification | What counts |
|----------|------|--------|--------------|-------------|
| `faucet` | First drip | Users | Auto (RPC) | Request testnet BOING from the faucet. |
| `first_tx` | First transaction | Users, Builders, Validators | Auto (RPC) | Send any transaction on testnet. |
| `express_wallet` | Open Express | Users | Manual | Create or unlock a Boing Express wallet and copy your testnet address. |
| `finance_swap` | Try Finance | Users | Auto (RPC) | Swap tokens or add liquidity on Boing Finance. |
| `observer_lookup` | Look up on Observer | Users | Manual | Find your account or a recent block on Boing Observer. |
| `first_deploy` | Ship a contract | Builders | Auto (RPC) | Deploy a contract that passes the on-chain QA gate. |
| `validator_connect` | Join the validator set | Validators | Auto (RPC) | Run a node and register it as an open validator. |
| `feedback` | Share feedback | Users, Builders, Validators | Manual | Answer a few short questions about UX, docs, or bugs. |
| `social` | Join community | Users, Builders, Validators | Manual | Join Discord and post in #testnet-intros. |

### D1 tables (quests)

```sql
CREATE TABLE IF NOT EXISTS quests (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  description TEXT,
  verification_type TEXT NOT NULL,
  reward_tier TEXT,
  active INTEGER DEFAULT 1,
  created_at TEXT
);

CREATE TABLE IF NOT EXISTS quest_completions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  quest_id TEXT NOT NULL,
  account_id_hex TEXT NOT NULL,
  proof_type TEXT,
  proof_value TEXT,
  submitted_at TEXT NOT NULL,
  verified_at TEXT,
  rejected_reason TEXT,
  FOREIGN KEY (quest_id) REFERENCES quests(id)
);
CREATE INDEX IF NOT EXISTS idx_quest_completions_account ON quest_completions(account_id_hex);
CREATE INDEX IF NOT EXISTS idx_quest_completions_quest ON quest_completions(quest_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_completions_unique ON quest_completions(quest_id, account_id_hex);
```

### Quest API

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/quests` | List active quests |
| POST | `/api/quests/submit` | Submit a completion |
| GET | `/api/portal/me?account_id_hex=0x...` | Tracks + quest completions (with `verification_status`) |
| GET | `/api/passport/rules` | Current Passport rules JSON |
| GET | `/api/passport/check?account_id_hex=0x...` | Read-only dry run of the auto quests (no writes) |

Rules are versioned in the Passport rules JSON; any change bumps `rules_version`.

---

# Part 3 — Incentivized Testnet

> **Status: not currently running.** The incentivized testnet is not currently running. We hope to run one in the future; announcements will be posted on our official channels. Everything in this part is planning material for a possible future program. It is not an offer, and no rewards, dates or amounts are committed. **Testnet activity ≠ mainnet claim** unless a live rules page says otherwise.

Readiness, promotion, and mainnet migration design for a possible future incentivized testnet where validators, developers, and users could earn rewards. Allocation / pots draft: [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md). Everyday framing: [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md). Also: [TESTNET.md](TESTNET.md#31-readiness--launch), [RUNBOOK.md](RUNBOOK.md), [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md), [BUILD-ROADMAP.md](BUILD-ROADMAP.md).

## 3.1 Readiness & Launch

### Beta quality checklist (engineering)

| Item | Command / doc |
|------|----------------|
| Workspace builds / tests | `cargo build --release`, `cargo test` |
| CLI / node binaries | `target/release/boing`, `target/release/boing-node` |
| Operator go-live order | [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) §3 |
| Pre-beta verify | `cargo build --release && cargo test && ./target/release/boing --version && ./target/release/boing-node --help` |
| Six-pillar pre-infra items | Done — see [SIX-PILLARS.md](SIX-PILLARS.md); security contacts in [SECURITY-STANDARDS.md](SECURITY-STANDARDS.md); RUNBOOK §6b/§6c; QA appendices A/B |


### Current Status

Clients show "no nodes" until bootnodes and public RPC are live. Complete [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) §3 and [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) §3 (go-live) and [Part 3](#part-3--incentivized-testnet) below before announcing the incentivized testnet.

### Duration

| Duration | Recommendation |
|----------|----------------|
| **1 week** | Soft launch or rehearsal only |
| **2–4 weeks** | **Recommended** for first incentivized testnet |
| **1 month+** | Consider for Phase 2 after a 2–4 week Phase 1 |

### Technical Readiness Checklist

- [ ] Bootnodes running; multiaddrs in this doc (§6) and website
- [ ] Public RPC live; faucet enabled and tested
- [ ] Genesis and chain ID documented; multi-node sync verified
- [ ] Website testnet/faucet pages show correct RPC and bootnodes

### Incentive Program Design

| Role | Primary incentive | Optional mainnet link |
|------|-------------------|------------------------|
| Validators | Testnet BOING (blocks) + leaderboard/uptime | Small allocation or NFT for top N (capped) |
| Developers | Testnet BOING, bug bounties, dApp recognition | Grant eligibility |
| Users | Faucet + quests/feedback | Optional NFT (capped) |

Document caps and eligibility in a single "Incentivized Testnet Rules" page.

### Pre-Launch Checklist

- [ ] Incentive program documented with criteria and caps
- [ ] **Testnet Portal** live: registration (developer / user / node operator), dashboards; see [Part 2](#part-2--testnet-portal). Community quests live under **Users** at `/testnet/users`.
- [x] [Bug bounty scope and disclosure instructions](https://boing.network/bug-bounty) published
- [ ] Feedback channel live (Discord, GitHub Discussions)
- [ ] Announcement draft with start/end dates and links

### Launch Day

1. Publish bootnode list and public RPC URL
2. Announce start with duration and links
3. Monitor RPC and bootnodes
4. Pin quick start in Discord/Telegram

### Phase 1 Parameters (fill before launch)

| Parameter | Placeholder |
|-----------|-------------|
| Start date | e.g. 2025-03-15 |
| End date | 2–4 weeks recommended |
| Public RPC | https://testnet-rpc.boing.network/ |
| Validator rewards | TBD — define criteria and caps |
| Developer rewards | TBD — per track |
| Bug bounty | [Private advisory](https://github.com/Boing-Network/boing.network/security/advisories/new) |

## 3.2 Promotion

**One-liner:** "Earn testnet BOING and qualify for mainnet BOING. Run a validator, build a dApp, or complete quests — rewards from our Community & Grants pool."

**Channels and timeline:** Teaser 2–3 weeks before; publish full rules 1 week before; announce on launch day; link testnet, faucet, rules. Promote via Twitter/X, Discord, Telegram, blog, website, partners. Link to the **Testnet Portal** (`/testnet`) for registration and dashboards.

## 3.3 Mainnet Migration

**Before testnet ends:** Fix end date; clarify "mainnet reward" meaning; collect validator addresses, bug reports, quest submissions.

**After testnet ends:** Thank-you post; publish results/leaderboards; no new promises; stick to published rules.

**Mainnet launch:** "Same chain you tested is now mainnet"; publish "Testnet rewards claim" page; distribute mainnet BOING from Community & Grants pool per rules. Reserve a defined **Testnet Rewards** slice (e.g. X% of initial supply) from **Community & Grants (15%)**; publish the cap.

## 3.4 Appendix A — Reddit Post Draft (Promotion)

**Do not post this while the incentivized testnet is not running.** It is kept for a possible future program. Use this draft to promote the incentivized testnet on Reddit. Fill in **[PLACEHOLDERS]** (dates, links) before posting. Check each subreddit's rules and use the right flair.

> **Template only — not a current announcement.** The titles and body below are hypothetical wording for a possible future program. They do not describe anything that is running today.

### Title options (pick one or adapt)

- **[Template] Boing Network — Incentivized testnet is live: earn testnet BOING as validator, developer, or user (L1 with protocol-enforced QA)**
- **[Template] We're running an incentivized testnet for Boing Network — an L1 where only quality deployments are accepted on-chain. Validators, devs, and users can earn rewards.**
- **[Template] Boing Network incentivized testnet: 2–4 weeks to run a validator, build a dApp, or complete quests — rewards from our Community & Grants pool**

### Post body (short)

**Boing Network** is an L1 blockchain built from first principles with **protocol-enforced quality assurance**. Deployments are checked against a configurable rule registry (size/opcode gates always on; blocklists, scam patterns, and content policy grow via governance/operator policy — see `QUALITY-ASSURANCE-NETWORK.md (canonical JSON under docs/config/)`). Edge cases can land in the community QA pool as `Unsure` rather than auto-accepting. We're launching our **incentivized testnet** and invite validators, developers, and users to participate. **Validators:** Earn testnet BOING for blocks and uptime; top performers can qualify for mainnet recognition. **Developers:** Testnet BOING, bug bounties, dApp recognition, grant eligibility. **Users:** Faucet, quests, feedback; optional rewards per rules. All rewards from our **Community & Grants pool**. Timeline: Start [DATE], End [DATE], 2–4 weeks. **How to start:** [boing.network/testnet/join](https://boing.network/testnet/join) · [boing.network/faucet](https://boing.network/faucet) · Build from source (see the validator guide). Rules & rewards: [Link to Incentivized Testnet Rules when live]. Tech: Rust, HotStuff BFT, libp2p, custom VM, Sparse Merkle. CLI: `boing init`, `boing dev`, `boing deploy`; TypeScript SDK. Questions welcome below.

### Links to include

- Website: https://boing.network
- Join testnet: https://boing.network/testnet/join
- Faucet: https://boing.network/faucet
- GitHub: https://github.com/Boing-Network/boing.network
- Testnet doc: https://github.com/Boing-Network/boing.network/blob/main/docs/TESTNET.md

### Subreddit tips

- **r/cryptocurrency** / **r/CryptoCurrency:** Use flair; respect karma rules; no referral links.
- **Large general forums:** Keep it technical and factual; avoid hype.
- **r/altcoin:** Focus on participation, not price.
- Post once per subreddit; answer comments; add a short comment after posting to seed discussion.

---

*Boing Network — Quality, enforced by the protocol.*
