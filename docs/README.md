# 📚 Boing Network — Documentation Index

> **Quality, enforced by the protocol.** Brand foundation, naming and approved phrases: [../BRAND.md](../BRAND.md).

This folder is the **canonical map** of protocol docs. Website pages and PDFs are generated from a subset of these files — keep them aligned with what is actually shipped. The public left-nav docs site is **[docs.boing.network](https://docs.boing.network)** (Astro Starlight in [`docs-site/`](../docs-site/)): **authored** guides audited against the node/SDK/RPC — not a mirror of this folder. PDFs under `website/public/pdfs/` stay available.

> **New here? Read [docs.boing.network](https://docs.boing.network) first.** It has short guides for each audience; this folder holds the full reference.
>
> 👋 **Everyday users:** [Get started](https://docs.boing.network/start/get-started/), then [SIX-PILLARS.md](SIX-PILLARS.md), the [Boing Express wallet](https://boing.express), [faucet](https://boing.network/faucet), and [Boing Observer explorer](https://boing.observer).
> 🛠️ **Developers:** [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](BOING-NETWORK-TECHNICAL-ESSENTIALS.md), [BOING-DAPP-INTEGRATION.md](BOING-DAPP-INTEGRATION.md), [RPC-API-SPEC.md](RPC-API-SPEC.md), and [boing-sdk](../boing-sdk/README.md).
> 🛰️ **Node operators:** [Run a full node](https://docs.boing.network/nodes/run-a-node/), then [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md). Hosting public RPC: [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) and [RUNBOOK.md](RUNBOOK.md).

Contributors: [CONTRIBUTING.md](../CONTRIBUTING.md).

```mermaid
flowchart TB
  subgraph users [Everyday users]
    Pillars[SIX-PILLARS]
    TestnetUser[TESTNET join plus faucet]
    WalletSpec[BOING-EXPRESS-WALLET]
  end
  subgraph builders [Developers]
    Dapp[BOING-DAPP-INTEGRATION]
    Rpc[RPC-API-SPEC]
    Sdk[boing-sdk]
    Dex[Native DEX docs]
  end
  subgraph ops [Operators]
    Infra[TESTNET-RPC-INFRA]
    Runbook[RUNBOOK]
    Upgrade[Public RPC upgrades]
  end
  Pillars --> TestnetUser
  TestnetUser --> WalletSpec
  Dapp --> Rpc
  Rpc --> Sdk
  Sdk --> Dex
  Infra --> Runbook
  Runbook --> Upgrade
```

PDFs on the site (`website/public/pdfs/`) are built with `npm run build:pdfs` in `website/`. Mermaid diagrams in the Markdown are rendered into those PDFs.

---

## 👋 Everyday users

| Doc | What you get |
|-----|----------------|
| [SIX-PILLARS.md](SIX-PILLARS.md) | Why Boing exists, in order of priority (also `/pdfs/SIX-PILLARS.pdf`) |
| [BOING-NETWORK-WHITEPAPER.md](BOING-NETWORK-WHITEPAPER.md) | Protocol + product whitepaper for public testnet 6913 (also `/pdfs/BOING-NETWORK-WHITEPAPER.pdf`) |
| [BOING-NETWORK-ESSENTIALS.md](BOING-NETWORK-ESSENTIALS.md) | Plain-language overview: products, what you can do, honest testnet limits |
| [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](BOING-NETWORK-TECHNICAL-ESSENTIALS.md) | Technical companion: chain id, activations, VM/fees, RPC/DEX/blobs, ops (also `/pdfs/BOING-NETWORK-TECHNICAL-ESSENTIALS.pdf`) |
| [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md) | Plain-language BOING allocation, fees, quest/bounty pots, testnet ≠ mainnet claim (also `/pdfs/…`) |
| [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md) | Draft allocation / emissions / fee split with Proposed vs Undecided markers |
| [FEATURES.md](FEATURES.md) | Product/protocol features with **when implemented** + status (also `/pdfs/FEATURES.pdf`) |
| [TESTNET.md](TESTNET.md) | Join testnet, faucet, portal, quests |
| [TESTNET-PASSPORT.md](TESTNET-PASSPORT.md) | Testnet Passport: tracks, auto-verified quests, rules JSON, roadmap |
| [BOING-EXPRESS-WALLET.md](BOING-EXPRESS-WALLET.md) | How the wallet works (product lives at [boing.express](https://boing.express)) |
| [BOING-OBSERVER-AND-EXPRESS.md](BOING-OBSERVER-AND-EXPRESS.md) | Explorer + wallet: what each app is for |
| [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md) | Allow / Reject / Unsure in plain language + deployer checklist |
| [QA-GATE-RULES.md](QA-GATE-RULES.md) | Operational catalog of every automated gate (also observer `/qa/rules` PDF) |
| [Executive-Summary-Pitch-Deck.md](Executive-Summary-Pitch-Deck.md) | Short pitch (PDF on the site) |

---

## 🛠️ Developers

| Doc | What you get |
|-----|----------------|
| [BOING-DAPP-INTEGRATION.md](BOING-DAPP-INTEGRATION.md) | Connect `window.boing`, simulate, submit, native DEX |
| [RPC-API-SPEC.md](RPC-API-SPEC.md) | **Source of truth** for the JSON-RPC surface (every implemented method, errors, rejection reasons, DEX discovery, media blobs, HTTP probes); enforced by a unit test |
| [TECHNICAL-SPECIFICATION.md](TECHNICAL-SPECIFICATION.md) | Crypto, bincode, VM, gas, QA rules |
| [OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md) | Micro base fee (~0.00021 BOING/transfer) + optional priority tips |
| [NATIVE-DENOMINATION.md](NATIVE-DENOMINATION.md) | 18-decimal ledger units, fee schedule, faucet amounts |
| [NATIVE-BATCH-TRANSACTIONS.md](NATIVE-BATCH-TRANSACTIONS.md) | Native batch payload |
| [NATIVE-VALUE-AND-WBOING.md](NATIVE-VALUE-AND-WBOING.md) | Contract-call value + wrapped BOING |
| [BOING-MINI-IR.md](BOING-MINI-IR.md) | Mini-IR for Boing VM tooling |
| [INTERFACE-REGISTRY.md](INTERFACE-REGISTRY.md) | Interface / selector registry |
| [BOING-RPC-ERROR-CODES-FOR-DAPPS.md](BOING-RPC-ERROR-CODES-FOR-DAPPS.md) | Error codes wallets and UIs should map |
| [BOING-SIGNED-TRANSACTION-ENCODING.md](BOING-SIGNED-TRANSACTION-ENCODING.md) | **Source of truth** for the tx / block bincode layout, signing domains (v2, priority tip), payload indices |
| [ENVIRONMENT-VARIABLES.md](ENVIRONMENT-VARIABLES.md) | Every `BOING_*` environment variable, defaults, ports |
| [STORAGE-TREE-V2-ACTIVATION.md](STORAGE-TREE-V2-ACTIVATION.md) | Gated fix for the 64-bit storage-key prefix collision (testnet H=1500 crossed): design, activation, migration |
| [ACCOUNT-TREE-V3-ACTIVATION.md](ACCOUNT-TREE-V3-ACTIVATION.md) | Gated fix for the 64-bit account-id prefix collision (audit #61 item 30; testnet H=1500 crossed) |
| [PERFORMANCE.md](PERFORMANCE.md) | Benchmarks (state root, mempool admission) with before/after numbers |
| [BOING-CANONICAL-DEPLOY-ARTIFACTS.md](BOING-CANONICAL-DEPLOY-ARTIFACTS.md) | Pinned fungible / NFT bytecode |
| [BOING-REFERENCE-TOKEN.md](BOING-REFERENCE-TOKEN.md) | Reference fungible |
| [BOING-REFERENCE-NFT.md](BOING-REFERENCE-NFT.md) | Reference NFT (v3 `mint_batch` `0x06`, n≤500) |
| [BOING-REFERENCE-MULTI-TOKEN.md](BOING-REFERENCE-MULTI-TOKEN.md) | Reference multi-token v1 (ERC-1155-style shared item types: `balance[item][account]`, selectors `0x20`–`0x29`, batch n≤16) |
| [BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md) | L1 media blobs (Phases 1–34, PHASE7 256 MiB on testnet, PutBlob / ACL download, Express publish sessions) |
| [BOING-LINKED-NFT-TOKEN.md](BOING-LINKED-NFT-TOKEN.md) | Enforced on-chain NFT↔token registry (live testnet AccountId, selectors `0xE0`–`0xE8`) |
| [BOING-BUILDER-ATTESTATION.md](BOING-BUILDER-ATTESTATION.md) | On-chain builder attestation registry (live testnet AccountId, selectors `0xE0`–`0xE6`; builder signal, not companions) |
| [E2-PARTNER-APP-NATIVE-BOING.md](E2-PARTNER-APP-NATIVE-BOING.md) | Partner native Boing apps |
| [BOING-BASE-BRIDGE.md](BOING-BASE-BRIDGE.md) | Boing ↔ Base inventory-free bridge (shipped in code; not live until activated) |

### Native DEX and AMM

| Doc | What you get |
|-----|----------------|
| [BOING-NATIVE-DEX-CAPABILITY.md](BOING-NATIVE-DEX-CAPABILITY.md) | What ships today, engineering checklist, product surfaces |
| [NATIVE-AMM-INTEGRATION-CHECKLIST.md](NATIVE-AMM-INTEGRATION-CHECKLIST.md) | End-to-end integration + manual E2E smoke |
| [NATIVE-AMM-CALLDATA.md](NATIVE-AMM-CALLDATA.md) | Pool selectors, storage, Log2, CREATE2 salts |
| [NATIVE-AMM-CLI.md](NATIVE-AMM-CLI.md) | CLI helpers for native AMM |
| [NATIVE-DEX-CUSTODY-ROUTER.md](NATIVE-DEX-CUSTODY-ROUTER.md) | Custody router for v8/v9 pools |
| [AUDIT-61-PROTOCOL-SEMANTICS.md](AUDIT-61-PROTOCOL-SEMANTICS.md) | Audit #61 item 29 — why LP `min` / XOR allowance / custody `min_out=1` stay as-is |
| [NATIVE-LP-VAULT-V2.md](NATIVE-LP-VAULT-V2.md) | LP vault v2 (token-pair pools) |
| [NATIVE-LP-VAULT-V3.md](NATIVE-LP-VAULT-V3.md) | LP vault v3 (pairing set at deploy, no configure front-run) |
| [NATIVE-DEX-FACTORY.md](NATIVE-DEX-FACTORY.md) | Pair directory VM |
| [NATIVE-DEX-CREATE-AND-SEED.md](NATIVE-DEX-CREATE-AND-SEED.md) | CREATE2 create-and-seed factory (one-approval pool create) |
| [NATIVE-DEX-LEDGER-ROUTER.md](NATIVE-DEX-LEDGER-ROUTER.md) | Ledger forwarders v1–v3 |
| [NATIVE-DEX-SWAP2-ROUTER.md](NATIVE-DEX-SWAP2-ROUTER.md) | Two-hop router |
| [NATIVE-DEX-MULTIHOP-SWAP-ROUTER.md](NATIVE-DEX-MULTIHOP-SWAP-ROUTER.md) | Multihop router (2–6 hops) |
| [NATIVE-AMM-LP-VAULT.md](NATIVE-AMM-LP-VAULT.md) | LP vault |
| [NATIVE-LP-SHARE-TOKEN.md](NATIVE-LP-SHARE-TOKEN.md) | LP share token |
| [HANDOFF_Boing_Network_Global_Token_Discovery.md](HANDOFF_Boing_Network_Global_Token_Discovery.md) | `boing_listDexPools` / `boing_listDexTokens` / `boing_getDexToken` |
| [HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md](HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md) | Native DEX directory Worker (source of truth) |

---

## 🛰️ Operators and testnet

| Doc | What you get |
|-----|----------------|
| [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md) | **Operator hub:** go-live order, env matrix, verification |
| [TESTNET.md](TESTNET.md) | Join testnet; **§9.1** node zip release checklist |
| [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md) | **Run a node:** hardware, binaries, sync settings, open validator registration, bond, liveness |
| [PUBLIC-RPC-WAF-GUIDANCE.md](PUBLIC-RPC-WAF-GUIDANCE.md) | WAF / edge guidance for public RPC |
| [RUNBOOK.md](RUNBOOK.md) §9 | Operations watchlist (1500 soak, gateway edge; CF Free limits no longer apply to public RPC) |
| [HANDOFF_BLOB_DOWNLOAD_ACL.md](HANDOFF_BLOB_DOWNLOAD_ACL.md) | Blob download ACL (Phase 34) |
| [NODE-OPERATOR-COMMANDS.md](NODE-OPERATOR-COMMANDS.md) | Copy/paste RPC smoke and tutorial `npm run` commands |
| [INFRASTRUCTURE-SETUP.md](INFRASTRUCTURE-SETUP.md) | Home-lab / tunnel appendix |
| [Public RPC upgrade checklist](PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md) | Upgrade and verify the hosted node |
| [SECOND-VALIDATOR-RUNBOOK.md](SECOND-VALIDATOR-RUNBOOK.md) | H10 — companion / dual / 4-validator path; do not claim HA at n=1 |
| [MAINNET-READINESS.md](MAINNET-READINESS.md) | In-repo go/no-go + residual checklist (pair with Project scorecard) |
| [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) | Mainnet beta (6914): rails, key ceremony, infra, halt / cutover, launch-day sequence, bug bounty |
| [DEVNET-OPERATOR-NATIVE-AMM.md](DEVNET-OPERATOR-NATIVE-AMM.md) | Self-hosted RPC + deploy native DEX stack |
| [NETWORKS-API.md](NETWORKS-API.md) | Public node listing API: `/api/networks`, `meta` fields, D1 refresh |
| [TESTNET.md](TESTNET.md) §7 | Validator + full node on two Windows PCs |
| [OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md](OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md) | Canonical pool + aux CREATE2 + fresh bootstrap (**OPS hub**) |
| [NATIVE-DEX-OPERATOR-DEPLOYMENT-RECORD.md](NATIVE-DEX-OPERATOR-DEPLOYMENT-RECORD.md) | Operator deployment snapshots |
| [NATIVE-DEX-FULL-STACK-OUTPUT.md](NATIVE-DEX-FULL-STACK-OUTPUT.md) | `deploy-native-dex-full-stack` JSON reference |
| [WEBSITE-AND-DEPLOYMENT.md](WEBSITE-AND-DEPLOYMENT.md) | boing.network site deploy |
| [PLAYWRIGHT-E2E-CI-OPS.md](PLAYWRIGHT-E2E-CI-OPS.md) | Extension E2E CI limits |
| [WINDOWS-AUTHENTICODE.md](WINDOWS-AUTHENTICODE.md) | Hub Windows Authenticode secrets + readiness CI (no .pfx in repo) |

### Activations (planned and gated)

| Doc | What you get |
|-----|----------------|
| [GOVERNANCE-CONSENSUS-TX-ACTIVATION.md](GOVERNANCE-CONSENSUS-TX-ACTIVATION.md) | Audit #61 item 41 — quorum votes + consensus-tx activation plan |
| [BLAKE3-AND-GOVERNANCE-ACTIVATION.md](BLAKE3-AND-GOVERNANCE-ACTIVATION.md) | M6 checklist — Blake3 + governance heights (one-step flip) |
| [LIVENESS-SLASH-ACTIVATION.md](LIVENESS-SLASH-ACTIVATION.md) | H2 residual — stake-mode liveness slash blocker + smallest patch path |

---

## ✅ Quality, security, alignment

| Doc | What you get |
|-----|----------------|
| [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md) | Protocol QA, community pool, content blocklist, canonical JSON index (`docs/config/`) |
| [QA-GATE-RULES.md](QA-GATE-RULES.md) | Enforced rule IDs, opcode whitelist, content matching, live vs canonical lists |
| [SECURITY-STANDARDS.md](SECURITY-STANDARDS.md) | Protocol, network, application security |
| [THREE-CODEBASE-ALIGNMENT.md](THREE-CODEBASE-ALIGNMENT.md) | Sync boing.network / express / observer / finance |
| [HANDOFF-DEPENDENT-PROJECTS.md](HANDOFF-DEPENDENT-PROJECTS.md) | Cross-repo work backlog |
| [HANDOFF_Universal_Contract_Deploy_Indexer.md](HANDOFF_Universal_Contract_Deploy_Indexer.md) | Universal deploy registry Worker |
| [HANDOFF_NFT_OWNER_INDEX.md](HANDOFF_NFT_OWNER_INDEX.md) | Durable reference-NFT owner index Worker (`/v1/nfts/by-owner`) |
| [INDEXER-RECEIPT-AND-LOG-INGESTION.md](INDEXER-RECEIPT-AND-LOG-INGESTION.md) | Receipt + log ingestion spec |
| [OBSERVER-HOSTED-SERVICE.md](OBSERVER-HOSTED-SERVICE.md) | Hosted observer architecture (OBS-1) |
| [INDEXER-OPERATOR-STATS.md](INDEXER-OPERATOR-STATS.md) | Operator stats / leaderboard |

---

## 🗺️ Roadmaps and design

| Doc | What you get |
|-----|----------------|
| [FEATURES.md](FEATURES.md) | Shipped / gated / deferred timeline (heights + tags) |
| [TESTNET.md](TESTNET.md) Part 3.1 | Beta readiness checklist (former READINESS.md) |
| [BUILD-ROADMAP.md](BUILD-ROADMAP.md) | Implementation phases (historical + remaining) |
| [NEXT-STEPS-FUTURE-WORK.md](NEXT-STEPS-FUTURE-WORK.md) | Backlog router — infra, native AMM, indexer, ops |
| [BOING-VM-CAPABILITY-PARITY-ROADMAP.md](BOING-VM-CAPABILITY-PARITY-ROADMAP.md) | Full-stack capability matrix |
| [EXECUTION-PARITY-TASK-LIST.md](EXECUTION-PARITY-TASK-LIST.md) | VM / receipts / RPC code tasks |
| [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md) | Strategic vision (non-normative TBD sections) |
| [PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md](PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md) | Protocol drafts: simulate, LP positions, indexer |
| [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md) | Architecture, tokenomics, design decisions |
| [BOING-INFRASTRUCTURE-INDEPENDENCE.md](BOING-INFRASTRUCTURE-INDEPENDENCE.md) | Hosting independence + Boing VM independence (§9) |
| [BOING-DESIGN-SYSTEM.md](BOING-DESIGN-SYSTEM.md) | Site design tokens |
| [DECENTRALIZATION-AND-NETWORKING.md](DECENTRALIZATION-AND-NETWORKING.md) | P2P, discovery roadmap |
| [NETWORK-COST-ESTIMATE.md](NETWORK-COST-ESTIMATE.md) | Cost overview |
| [ACCELERATOR-APPLICATIONS.md](ACCELERATOR-APPLICATIONS.md) | Draft accelerator answers |

### Patterns

| Doc | What you get |
|-----|----------------|
| [BOING-PATTERN-AMM-LIQUIDITY.md](BOING-PATTERN-AMM-LIQUIDITY.md) | AMM pattern |
| [BOING-PATTERN-ORACLE-PRICE-FEEDS.md](BOING-PATTERN-ORACLE-PRICE-FEEDS.md) | Oracle pattern (future) |
| [BOING-PATTERN-UPGRADE-PROXY.md](BOING-PATTERN-UPGRADE-PROXY.md) | Upgrade proxy pattern (future) |
| [NATIVE-DEX-LIMITS-RATIONALE.md](NATIVE-DEX-LIMITS-RATIONALE.md) | Why native DEX differs from EVM |
