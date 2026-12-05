# Boing Network

**Quality, enforced by the protocol.**

Boing is an independent Layer 1 where quality is enforced by the protocol. A decentralized, high-performance blockchain built from first principles, with transparent, protocol-level quality assurance (the **Boing Quality Gate**).

> **Status: public testnet. Mainnet is not live.** Independent audits are not yet complete. See the [honest roadmap](https://boing.network/#roadmap) and [FEATURES.md](docs/FEATURES.md) · [TESTNET.md](docs/TESTNET.md) Part 3.1. Naming, tone and visual identity: [BRAND.md](BRAND.md).

> 👋 **Everyday users** start with a wallet, faucet, and explorer.  
> 🛠️ **Developers** start with JSON-RPC, [`@boing-network/boing-sdk`](https://www.npmjs.com/package/@boing-network/boing-sdk), and the native DEX tutorial.  
> 🛰️ **Operators** start with a node binary, bootnodes, and the runbook.

## 🗺️ Where to go

```mermaid
flowchart LR
  You[You] --> Q{What do you want?}
  Q -->|Hold / send BOING| Wallet[👛 Boing Express]
  Q -->|Look up a block or account| Explorer[🔭 Boing Observer]
  Q -->|Swap / deploy tokens| Finance[💱 Boing Finance]
  Q -->|Build a dApp or node| Docs[📚 docs/]
  Wallet --> Rpc[📡 testnet-rpc.boing.network]
  Explorer --> Rpc
  Finance --> Rpc
  Docs --> Rpc
```

| I want to… | Go here |
|---|---|
| 👛 Your gateway to Boing: create a wallet and get testnet BOING | [Boing Express](https://boing.express) → [Faucet](https://boing.network/faucet) |
| 🔭 See what happens on-chain: blocks, accounts, QA decisions and DEX | [Boing Observer](https://boing.observer) |
| 💱 The DEX for Boing Network | [Boing Finance](https://boing.finance) |
| 📖 Read the written pillars | [docs/SIX-PILLARS.md](docs/SIX-PILLARS.md) · [PDF](website/public/pdfs/SIX-PILLARS.pdf) |
| 🛠️ Call JSON-RPC or ship a dApp | [docs/RPC-API-SPEC.md](docs/RPC-API-SPEC.md) · [docs/BOING-DAPP-INTEGRATION.md](docs/BOING-DAPP-INTEGRATION.md) |
| 🛰️ Run a node or join testnet | [docs/TESTNET.md](docs/TESTNET.md) · [docs/RUNBOOK.md](docs/RUNBOOK.md) |

**Canonical doc map:** [docs/README.md](docs/README.md). **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md).

---

## 🚀 Quick start (developers)

```bash
cargo build
cargo run -p boing-node
```

The node serves **JSON-RPC over HTTP POST** on **`http://127.0.0.1:8545/`** by default (`--rpc-port` to change).

```bash
curl -s -X POST http://127.0.0.1:8545/ -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'
```

**Public testnet RPC:** `https://testnet-rpc.boing.network/`. Since 2026-12-05 it is served from our own server: Cloudflare proxy → Cloudflare Tunnel → a local copy of the `workers/public-rpc-gateway` code (same method allow-list and per-IP limits) → the validator. The old Fly `boing-testnet-1` machine is stopped and kept only for rollback.

**TypeScript:** install **`@boing-network/boing-sdk@^0.7.0`** from npm (`npm i @boing-network/boing-sdk`), or build the in-repo package under `boing-sdk/` for monorepo / `file:` consumers. See [boing-sdk/README.md](boing-sdk/README.md). Do **not** install unscoped `boing-sdk` (abandoned/locked on npm).

**Tutorial CLI from repo root** (after `boing-sdk` build + `examples/native-boing-tutorial` install): `npm run preflight-rpc`, `npm run deploy-native-dex-full-stack`, `npm run fetch-native-amm-reserves`, `npm run print-native-dex-routes`. Full command map: [docs/NODE-OPERATOR-COMMANDS.md](docs/NODE-OPERATOR-COMMANDS.md).

The `boing-node` binary does **not** auto-create pools or seed reserves on first start. Operators run the tutorial orchestrator against a live RPC when they want a native DEX stack.

---

## ⚙️ Node operators

Set **`BOING_CHAIN_ID`** and **`BOING_CHAIN_NAME`** so `boing_getNetworkInfo` and `boing_health` expose chain metadata to wallets ([docs/RPC-API-SPEC.md](docs/RPC-API-SPEC.md)).

Browser dApps need CORS: extra origins via **`BOING_RPC_CORS_EXTRA_ORIGINS`**. **`GET /ws`** supports a **newHeads** WebSocket (handshake in `boing_getNetworkInfo.developer`). Machine-readable API: `boing_getRpcMethodCatalog` and `boing_getRpcOpenApi`.

Ops probes on the same port: **`GET /live`**, **`GET /ready`**, JSON-RPC batch on **`POST /`**, optional **`X-Request-Id`**. Details live with the rest of the RPC surface in [docs/RPC-API-SPEC.md](docs/RPC-API-SPEC.md).

**Operator RPC is fail-closed.** Operator-only methods (fee/QA policy, slash appeals, BLS key registration, blob sample offers, admin-only QA votes) are rejected with `-32057` unless the node has `BOING_OPERATOR_RPC_TOKEN` set and the request sends a matching `X-Boing-Operator` header. On mainnet (chain id 6914) the node refuses to start without the token or with `--faucet-enable`. See [docs/ENVIRONMENT-VARIABLES.md](docs/ENVIRONMENT-VARIABLES.md) and [docs/RUNBOOK.md](docs/RUNBOOK.md).

Hosted bootnode: **none right now — peer joining is paused.** The hosted node on our own server accepts no inbound peers, and the old Fly address `/ip4/169.155.48.188/tcp/4001` (`boing-testnet-1`) stopped answering on 2026-12-04. The new address will appear on [boing.network/bootnodes](https://boing.network/bootnodes).

Details: [docs/FLY-IO.md](docs/FLY-IO.md), [docs/NETWORKS-API.md](docs/NETWORKS-API.md).

---

## 📦 Crates

| Crate | Description |
|-------|-------------|
| `boing-primitives` | Types, hashing (BLAKE3), cryptography |
| `boing-consensus` | PoS + HotStuff BFT |
| `boing-state` | State store (sparse Merkle commitments today; Verkle documented as an upgrade path) |
| `boing-execution` | VM + parallel transaction scheduler |
| `boing-tokenomics` | Emission and block-timing constants shared by node/consensus |
| `boing-automation` | Scheduler, triggers, executor incentives |
| `boing-governance` | Governance types and helpers used by the protocol stack |
| `boing-telemetry` | Structured logging and RPC telemetry helpers |
| `boing-qa` | Protocol QA: Allow/Reject/Unsure checks for deployment ([QUALITY-ASSURANCE-NETWORK.md](docs/QUALITY-ASSURANCE-NETWORK.md)) |
| `boing-cli` | `boing init`, `dev`, `deploy`, `token`, `pool`, `validator`, `name`, `iface`, `metrics register`, `qa apply`, `completions` (run `boing --help` for the full list) |
| `boing-p2p` | libp2p networking |
| `boing-node` | Node binary |

---

## 📚 Docs

All project documentation lives in **[docs/](docs/)**. Start at the **[docs index](docs/README.md)** — it splits **everyday users**, **developers**, and **operators**.

| Doc | Description |
|-----|-------------|
| [**docs/README.md**](docs/README.md) | **Index of all `docs/*.md` files** — pick your path |
| [SIX-PILLARS.md](docs/SIX-PILLARS.md) | Written six pillars (also PDF on `/about`) |
| [BOING-NETWORK-WHITEPAPER.md](docs/BOING-NETWORK-WHITEPAPER.md) | Protocol + product whitepaper (also `/pdfs/BOING-NETWORK-WHITEPAPER.pdf`) |
| [BOING-NETWORK-ESSENTIALS.md](docs/BOING-NETWORK-ESSENTIALS.md) | Plain-language overview of products and what is live today |
| [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](docs/BOING-NETWORK-TECHNICAL-ESSENTIALS.md) | Technical companion: chain id, activations, VM, fees, RPC, DEX, ops |
| [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](docs/BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md) | Plain-language tokenomics + incentivized-testnet framing |
| [BOING-INITIAL-TOKENOMICS.md](docs/BOING-INITIAL-TOKENOMICS.md) | Initial allocation draft (Proposed vs Undecided) |
| [TECHNICAL-SPECIFICATION.md](docs/TECHNICAL-SPECIFICATION.md) | Crypto, data formats, bytecode, gas, RPC, QA rules |
| [RPC-API-SPEC.md](docs/RPC-API-SPEC.md) | JSON-RPC reference (source of truth, all methods) |
| [BOING-SIGNED-TRANSACTION-ENCODING.md](docs/BOING-SIGNED-TRANSACTION-ENCODING.md) | Tx / block wire format and signing domains (source of truth) |
| [ENVIRONMENT-VARIABLES.md](docs/ENVIRONMENT-VARIABLES.md) | All `BOING_*` environment variables and default ports |
| [TESTNET.md](docs/TESTNET.md) | Join testnet, portal, and design notes for a future incentivized program (not currently running) |
| [RUNBOOK.md](docs/RUNBOOK.md) | Operational runbook for node operators |
| [BOING-DAPP-INTEGRATION.md](docs/BOING-DAPP-INTEGRATION.md) | dApp checklist + SDK patterns |
| [BOING-LINKED-NFT-TOKEN.md](docs/BOING-LINKED-NFT-TOKEN.md) | On-chain companions (NFT↔token) registry |
| [BOING-BUILDER-ATTESTATION.md](docs/BOING-BUILDER-ATTESTATION.md) | On-chain builder attestation registry |
| [THREE-CODEBASE-ALIGNMENT.md](docs/THREE-CODEBASE-ALIGNMENT.md) | Wallet, explorer, website URLs and env |

---

## 🌐 Website & ecosystem

The [boing.network](https://boing.network) website lives in `website/` (Astro + Pages Functions, served from our own server; a merge goes live after a rebuild there). See `website/README.md` and [docs/WEBSITE-AND-DEPLOYMENT.md](docs/WEBSITE-AND-DEPLOYMENT.md).

| App | URL | Description |
|-----|-----|-------------|
| **Explorer** | [Boing Observer](https://boing.observer) | Blocks, accounts, search, QA, DEX directory |
| **Wallet** | [Boing Express](https://boing.express) | Non-custodial Boing wallet (web + extension) |
| **DeFi** | [Boing Finance](https://boing.finance) | Cross-chain app with a native Boing L1 path |

## 💬 Community

Join the conversation on [Discord](https://discord.gg/K3w9nbUw4N) or the discussion on [GitHub](https://github.com/Boing-Network/boing.network/discussions).

---

## Boing Quality Gate

**Secure by design. Open participation. Transparent by default. Built for real applications.**

The Boing Quality Gate screens deployments against transparent rules before they reach the ledger. Automated checks handle clear cases; a decentralized community pool reviews edge cases. It is designed to reduce malicious, deceptive and low-quality deployments through transparent, protocol-level checks. See [BOING-NETWORK-ESSENTIALS.md](docs/BOING-NETWORK-ESSENTIALS.md) and [QUALITY-ASSURANCE-NETWORK.md](docs/QUALITY-ASSURANCE-NETWORK.md).
