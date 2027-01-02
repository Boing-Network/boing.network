# Boing Network — Implementation Roadmap

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.

> At finalized block **360,053**, [public RPC](https://testnet-rpc.boing.network/) reported **four validators**, locked two-phase BFT and commit-certificate finality. Check `boing_getNetworkInfo` for the latest count and height.
>
> Use `testnet-v0.1.40` before block **420,000**. Verify that `boing_getNetworkInfo` reports `execution_safety_activation_height: 420000`. After activation, only blocks made entirely of independent transfers with fully declared access lists qualify for parallel execution. Mixed blocks execute in transaction order.

> 👋 **Everyday users:** testnet is live. A **mainnet beta** (chain 6914, one validator, published limits) is **postponed** (no date set) while security fixes continue. Full mainnet is still ahead. Track phases here; day-to-day use is [wallet](https://boing.express) + [explorer](https://boing.observer).  
> 🛠️ **Developers:** Foundation and networking crates are in-tree. Remaining work is listed by phase — do not treat TBD vision docs as shipped.  
> 🛰️ **Operators:** since 2026-12-05 the hosted validator, public RPC, explorer, indexers, website and docs run on our own server behind Cloudflare. See the public RPC upgrade checklist ([PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md](PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md)).

**Priorities:** Security → Scalability → Decentralization → Authenticity → Transparency → True QA  
**Goal:** Build an independent, efficient L1 with protocol-level quality assurance.  
**Aligned with:** [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md), [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md)

```mermaid
flowchart LR
  F[Foundation, networking, VM ✅] --> PoS[PoS / production 🚧]
  PoS --> T[Public testnet ✅]
  T --> B[Mainnet beta 🚧 postponed]
  B --> UX[UX + automation 🚧]
  UX --> X[Cross-chain 📋]
  X --> M[Full mainnet 📋]
```

---

## Progress through 27 December 2026

### Done since the last roadmap update

- [x] **Internal security review (November 2026)** with fixes merged on `main`: VM gas accounting and Quality Gate (#196), declared per-tx gas limit (#198), consensus v2 (#201), DEX pool v12 + v2 pool factory + strict fungible v4 (#202), consensus v2 testnet activation path and soak tests (#207), and the second review pass: bridge claim replay, RPC rate limits, blob reads (#208).
- [x] **Consensus v2:** locked two-phase BFT (prepare + commit votes, view changes) with commit certificates (#201). Mainnet beta runs it from genesis.
- [x] **Mainnet beta groundwork:** genesis spec pinned (`genesis.mainnet-6914.json`, accounts filled at the key ceremony), startup rails the node enforces, Fly configs (superseded 2026-12-06: mainnet will not run on Fly) and the launch runbook (#195). Economics locked 30 Nov 2026 (BN-155).
- [x] **Boing SDK 0.6.0** published to npm as `@boing-network/boing-sdk` (1 Dec 2026), with native DEX v2 helpers (#206).
- [x] **Terms of Use and Privacy Policy** pages on the website (#200).
- [x] **Bug bounty policy:** tiers, amounts and the public awards ledger are in the repo ([MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) §10, [BUG-BOUNTY-AWARDS.md](BUG-BOUNTY-AWARDS.md)). The public bounty page was added to the website (#204).

### Beta preparation

- [ ] Key ceremony: generate and back up mainnet keys offline, then commit the filled genesis file
- [ ] Name the on-call roster and schedule the pre-genesis freeze window
- [x] Move the testnet validator, faucet, public RPC, explorer, indexers, website and docs off Fly.io and Cloudflare Workers/Pages to our own server (2026-12-05)
- [x] Publish a public testnet bootnode again: `bootnode.boing.network` (2026-12-06)
- [x] Activate consensus v2 on public testnet at 280,000, multisig and bridge rules at 300,000 and strict nonces at 340,000.
- [ ] Verify execution safety after block 420,000.
- [x] [LP vault v3](NATIVE-LP-VAULT-V3.md) sets the pool and token pair at deployment.

**Independent audits remain incomplete.** The beta uses the internal review, the bug bounty and the rails in [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) §1: one static validator, trusted-peer block sync, slashing off, governance / Blake3 / media blobs / Base bridge off, and pool v12 only for the DEX. Go / no-go gates: [MAINNET-READINESS.md](MAINNET-READINESS.md).

---

## Quick Start

```bash
# Build the workspace
cargo build

# Run the node
cargo run -p boing-node

# Run tests
cargo test
```

---

## Project Structure

```
boing-network/
├── Cargo.toml              # Workspace root
├── crates/
│   ├── boing-primitives/   # Types, hash, crypto, signatures
│   ├── boing-consensus/    # PoS + locked two-phase BFT
│   ├── boing-state/        # Verkle tree, state store
│   ├── boing-execution/    # VM, parallel scheduler
│   ├── boing-tokenomics/   # Block emission, fee split, dApp incentives
│   ├── boing-governance/   # Phased governance (time locks)
│   ├── boing-automation/   # Scheduler, triggers, executor incentives
│   ├── boing-qa/           # Protocol QA (Allow/Reject/Unsure)
│   ├── boing-cli/          # boing init, dev, deploy, token, metrics, qa
│   ├── boing-p2p/          # libp2p networking
│   └── boing-node/         # Node binary
├── docs/                   # All project documentation
├── fuzz/                   # Cargo-fuzz harness (boing-primitives)
└── website/                # boing.network site (Astro + Pages Functions, served from our own server)
```

---

## Phase 1: Foundation (Weeks 1–8)

### 1.1 Primitives — COMPLETE ✓

- [x] `Hash`, `Hasher` (BLAKE3)
- [x] `AccountId`, `Account`, `AccountState`
- [x] `Transaction`, `TransactionPayload`, `AccessList`
- [x] `Block`, `BlockHeader`
- [x] Ed25519 signature; `SignedTransaction`; sign/verify
- [x] Unit tests (hash, tx id, signatures, access-list conflicts)

### 1.2 Consensus — COMPLETE ✓

- [x] HotStuff state machine (Propose → Vote → Commit)
- [x] Quorum (2f+1); single-validator and multi-validator modes
- [x] Unit tests (propose_and_commit, propose + vote flow)
- [x] Leader rotation (round-robin)
- [x] Simulate 4 nodes, 1 Byzantine
- [x] Consensus v2: locked two-phase BFT with commit certificates (#201; runs from genesis on mainnet beta)
- [x] Consensus v2 testnet switch-over path and soak tests (#207; [CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md))
- [x] Consensus v2 activated at 280,000.

### 1.3 State Store

- [x] In-memory `StateStore` (HashMap)
- [x] Sparse Merkle tree for state root
- [x] Transaction root (Merkle tree of tx IDs via `tx_root`)
- [x] State root from Sparse Merkle
- [x] Apply/revert batch (checkpoint/revert)

### 1.4 Execution (Minimal)

- [x] VM: `Transfer` execution
- [x] `TransactionScheduler` (access-list batching)
- [x] Unit tests (scheduler batches)
- [x] `BlockExecutor` (execute block of txs)
- [x] Gas metering stub (fixed per tx type)
- [x] Nonce validation

---

## Phase 2: Networking & Integration (Weeks 9–16)

### 2.1 P2P Layer

- [x] libp2p swarm setup (TCP, noise, yamux, TLS)
- [x] Gossip: blocks, transactions (gossipsub)
- [x] Peer discovery (mDNS)
- [x] Request/response: get blocks by hash/height
- [x] Block propagation and import (full node receives via gossip)

### 2.2 Advanced Decentralized Peer Discovery (see [DECENTRALIZATION-AND-NETWORKING.md](DECENTRALIZATION-AND-NETWORKING.md))

- [ ] DHT-based discovery (Kademlia); minimize fixed bootnode reliance
- [ ] Gossip-first overlay: random peer selection, active probing
- [ ] Bootnode rotation (governance or community-funded)
- [ ] Peer scoring/reputation for Sybil/eclipse resistance (partial: gossipsub peer scoring is on; the `PeerScore` reputation type is not wired)
- [ ] WebRTC/WebSockets for browser light clients; decentralized signaling
- [ ] Incentivized relayers; DHT rendezvous for NAT traversal

### 2.2b Decentralized WebRTC Signaling (see [DECENTRALIZATION-AND-NETWORKING.md](DECENTRALIZATION-AND-NETWORKING.md))

- [ ] Signaling smart contract (offer/answer exchange, event emission)
- [ ] Spam prevention: on-chain rate limiting, deposit/stake for offers, identity/reputation gate
- [ ] IPFS/Filecoin integration for large SDP payloads; on-chain CID pointers
- [ ] DHT announcement of WebRTC capability; recipient lookup
- [ ] Incentivized STUN/TURN servers; protocol rewards for relay providers
- [ ] STUN/TURN on-chain registry with staking; reputation score from uptime, latency, success rate
- [ ] STUN/TURN slashing for poor performance; SDK server selection by reputation

### 2.3 Node Integration

- [x] Mempool (transaction pool)
- [x] Wire consensus ↔ execution ↔ state
- [x] Block production loop (BlockProducer + produce_block_if_ready)
- [x] Chain state (ChainState, genesis, append)
- [x] CLI: `--validator`, `--rpc-port`, `--data-dir`
- [x] JSON-RPC HTTP server (boing_submitTransaction, boing_chainHeight)
- [x] Validator loop (produce blocks every BLOCK_TIME when --validator)
- [x] Block import and validation (validate_and_execute_block, import_block)

### 2.4 End-to-End

- [x] Single node: produce blocks with txs
- [x] Two nodes: sync blocks (P2P gossip + block import)
- [x] Multi-node testnet (4+ validators)

---

## Phase 3: Verkle & VM (Weeks 17–28)

### 3.1 Verkle Tree / Sparse Merkle

- [x] Sparse Merkle tree (insert, get, delete, root)
- [x] State root from Sparse Merkle
- [x] Proof generation (MerkleProof, prove/verify)
- [x] Stateless client verification (boing_getAccountProof, boing_verifyAccountProof RPC)

### 3.2 Custom VM

- [x] Bytecode spec (PUSH, ADD, SUB, MUL, MLOAD, MSTORE, SLOAD, SSTORE, JUMP, JUMPI, RETURN, STOP)
- [x] Interpreter (deterministic stack machine)
- [x] Gas metering per opcode
- [x] Contract deployment and call
- [x] VM gas accounting fixes from the internal review (#196)
- [x] Declared per-tx gas limit, so wallets reserve only what a tx needs (#198)

### 3.3 Parallel Execution (Full)

- [x] Execute Transfer-only batches in parallel (rayon)
- [x] Conflict detection at runtime (sanity check)
- [x] Benchmarks: sequential vs parallel (criterion)

---

## Phase 4: PoS & Production Readiness (Weeks 29–40)

### 4.1 Proof of Stake

- [x] Validator set from stake (`StateStore::top_stakers`)
- [x] Staking transactions (bond, unbond)
- [x] Slashing conditions (equivocation detection in consensus)
- [x] Rewards distribution (block emission to proposer)
- [x] Sustainable tokenomics (design + boing-tokenomics crate: emission curve, fee split, burn, dApp cap)

### 4.2 Core Innovations (from Design Plan)

- [ ] Native Account Abstraction (protocol-level)
- [x] Adaptive gas model (GasConfig, multiplier with predictable caps)
- [x] Phased governance (boing-governance: proposal → cooling → execution)
- [x] Transparent slashing with appeal

### 4.3 Hardening

- [x] Fuzz testing (cargo-fuzz; fuzz/ crate, bincode Block/Transaction)
- [x] Property-based tests (proptest: balance preservation, parallel vs sequential equivalence)
- [x] Internal security review (November 2026) with fixes merged (#196, #198, #201, #202, #207, #208)
- [ ] ~~Security audit (external)~~ No external audit is planned; the mainnet beta launches behind rails instead
- [x] Documentation, runbook

### 4.4 Randomness & Fair Ordering

- [x] VDF/VRF for verifiable randomness (leader selection; RFC 9381 ECVRF + `leader_from_vrf` / stub path)
- [x] Replace or augment round-robin with VDF-driven selection (leader_from_vrf stub)

### 4.5 Security Standards (see [SECURITY-STANDARDS.md](SECURITY-STANDARDS.md))

- [x] DDoS resistance: RPC rate-limiting (RateLimitConfig, governor crate)
- [x] Disk persistence (chain + state via --data-dir)
- [x] P2P connection cap per remote IP (`RateLimitConfig.connections_per_ip`, `--max-connections-per-ip`; signed tx gossip + mempool admit on receive — see [RUNBOOK.md](RUNBOOK.md) §8.1)
- [ ] Formal verification pipeline for critical contracts (staking, DeFi, automation)
- [x] Bug bounty program: policy, tiers, awards ledger and public page (#204); awards are paid from the mainnet beta bounty pot
- [x] Incident response runbook (RUNBOOK.md §6)
- [ ] Post-quantum cryptography research and integration path
- [x] HD wallet path type (HdPath in boing-primitives)

### 4.6 Protocol Quality Assurance (QA) — see [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md)

- [x] **boing-qa crate:** Rule types (Allow / Reject / Unsure), central rule registry, deterministic checks (bytecode size, opcode whitelist, well-formedness, purpose categories including meme/community/entertainment)
- [x] **Known edge-case resolution:** Implement §11 mappings so automation handles meme leniency, ambiguous declaration, new/unknown pattern; blocklist support
- [x] **Node integration:** Run QA at submit and/or mempool insert for ContractDeploy; structured rejection (rule_id, message); optional `boing_qaCheck` RPC
- [x] **Execution defense in depth:** QA check in `execute_contract_deploy` before `set_contract_code`
- [x] **Community QA pool:** Pending QA queue (`boing_qa::pool`), pool members, voting, max time T, default outcome at expiry; on-chain integration pending
- [ ] **Governance of rules:** Add/modify rules via time-locked governance; versioned rule sets
- [x] **Purpose in payload:** `ContractDeployWithPurpose` variant; `check_contract_deploy_full` with RuleRegistry
- [x] **Always-review categories:** Policy categories that force Unsure; configurable via RuleRegistry
- [x] **Scam patterns:** Byte-sequence blocklist (legitimacy heuristic) in RuleRegistry
- [x] **Soft rules:** Example: "other" + minimal description → Unsure
- [x] **Additional enhancements (optional):** Pre-flight SDK/CLI (boing_qaCheck RPC + SDK `client.qaCheck()`), public QA metrics, appeal path, canonical malice definition, deployer checklist (in progress)

---

## Phase 5: UX & Human-Centered Innovations (Weeks 41–52)

### 5.1 Frictionless UX

- [x] Transaction simulation API (boing_simulateTransaction)
- [x] Gasless transactions (paymaster / meta-tx types: PaymasterConfig, SponsoredTransaction)
- [x] Human-readable signing (display_for_signing on SignedTransaction, SignedIntent)
- [ ] Pre-confirmation / outcome guarantees where feasible
- [ ] Automatic chain routing (cross-chain UX)

### 5.1b Intent-Based Execution (see [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md))

- [x] Intent signing format (SignedIntent, IntentPool, boing_submitIntent RPC)
- [ ] Meta-router: orchestrate optimal cross-chain path
- [ ] Solver/executor integration for intent fulfillment

### 5.2 Trust & Verification

- [x] Intent-based transaction format (SignedIntent, boing_submitIntent)
- [ ] Simulation service / SDK
- [ ] Contract/address attestation hooks
- [ ] Verified display for addresses and amounts

### 5.3 Recoverability

- [x] Social recovery types (Guardian, RecoveryRequest in boing-primitives)
- [ ] Protocol-level recovery flows
- [ ] Optional MPC / threshold custody integration points

### 5.4 MEV & Cost Predictability

- [ ] VDF-based fair ordering (or equivalent)
- [ ] Encrypted mempool options
- [x] Predictable gas model (micro fee schedule from height 1188, optional priority tips, declared per-tx gas limit #198)
- [ ] MEV-aware transaction design

### 5.5 Developer Experience

- [x] Boing CLI (`boing init`, `boing dev`, `boing deploy`)
- [x] RPC API specification ([RPC-API-SPEC.md](RPC-API-SPEC.md))
- [ ] Local/devnet parity for testing
- [ ] Cross-chain simulation support

### 5.6 Success-Based dApp Incentives & Boing SDK

- [x] dApp incentive formula (DappMetrics, dapp_incentive, VALUE_CAP_PER_DAPP)
- [ ] Per-dApp owner cap (governance parameter)
- [ ] Success metrics (tx count, fees, volume)
- [ ] Automated payout distribution
- [ ] Dynamic fee allocation & developer royalties (dApp-specified splits)
- [ ] Reputation-based resource access (priority processing, discounted gas)
- [x] Boing SDK 0.8.0 on npm with stricter game settlement and an Express purchase example.
- [x] Metrics registration API

### 5.6b Boing Studio & AI-Assisted SDK

- [ ] Boing Studio IDE (Remix-style: templates, debugging, one-click deploy)
- [ ] AI-assisted SDK (code generation, vulnerability scanning, optimization)

### 5.7 Decentralized Automation

- [x] Native scheduler (CronSchedule, Scheduler)
- [x] Execution verification (ExecutorAttestation, ZkpProof, FraudProof, OracleAttestation)
- [x] Trigger-based execution hooks
- [x] Decentralized executor incentives (executor_reward, executor_slash in boing-automation)
- [ ] User-facing automation SDK

---

## Phase 6: Technical Innovations for Ecosystem (Weeks 53–64+)

### 6.1 Cross-Chain Primitives

- [ ] Light client verification at protocol level
- [ ] Bridge standards (IBC-style or custom)
- [x] Boing ↔ Base bridge transactions (lock / claim, validator-attested) and Base Sepolia contracts in code (#181); [BOING-BASE-BRIDGE.md](BOING-BASE-BRIDGE.md)
- [ ] Boing ↔ Base bridge activated (off on public testnet and in the mainnet beta; claim replay fix merged in #208)
- [ ] Cross-chain messaging primitives
- [ ] Trust-minimized bridge design (ZKP/MPC relayers with slashing)
- [ ] Decentralized oracle networks for external data

### 6.2 Stateless & Light Clients

- [x] Verkle proof generation and verification (MerkleProof)
- [ ] Light client sync protocol
- [ ] Mobile-friendly validation
- [ ] Compact proof specs (for ecosystem adoption)
- [ ] Browser-based Wasm light clients

### 6.3 Intent & Advanced Execution

- [x] Intent signing format (SignedIntent, IntentPool, boing_submitIntent)
- [ ] Solver/executor integration points
- [ ] Pre-confirmation API
- [ ] Commit-reveal for MEV-sensitive ops

### 6.4 Compliance & Real-World

- [ ] Privacy-preserving attestation design
- [ ] Off-ramp / fiat integration points
- [ ] Payment rail primitives
- [ ] Compliance-friendly APIs (selective disclosure)

### 6.5 Open Standards

- [x] RPC/API spec ([RPC-API-SPEC.md](RPC-API-SPEC.md))
- [ ] Bridge protocol documentation
- [ ] Reference implementations for interoperability

### 6.6 Decentralized Storage & Network Monitoring

- [ ] Filecoin/Arweave integration for permanent archival (chain state, tx logs)
- [ ] SDK tools for IPFS/Filecoin dApp frontend deployment
- [ ] Network topology monitoring (node distribution, decentralization dashboards)

---

## Phase 7: Testnet & Mainnet (Ongoing from Phase 4)

### 7.1 Public Testnet

- [x] Public testnet launch (chain 6913, `https://testnet-rpc.boing.network/`)
- [ ] Testnet incentive program (future; not currently running; sustainability-first): use [TESTNET.md](TESTNET.md) Part 3 for readiness checklist, incentive design (validators, developers, users), and 2–4 week duration.
- [x] Validator onboarding (open registration on testnet; [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md))
- [x] boing.finance integration (testnet)
- [x] Testnet hosting moved off Fly.io and Cloudflare Workers/Pages to our own server (2026-12-05)
- [x] Public testnet bootnode republished at `bootnode.boing.network` (2026-12-06)
- [x] Boing Bot slash commands in Discord: `/passport`, `/leaderboard`, `/network`, `/link` (#263)
- [ ] Community engagement: grant programs, hackathons, educational content

### 7.2 Mainnet beta (chain 6914, postponed, no date set)

- [x] Genesis spec, startup rails, Fly configs and launch runbook (#195; [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md))
- [x] Economics locked (BN-155, 30 Nov 2026; [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md))
- [x] DEX templates for the beta: pool v12 (100 bps fee cap), v2 pool factory and factory-only directory, strict fungible v4 (#202); SDK helpers (#206). The DEX is off at genesis and turned on later
- [x] Terms of Use and Privacy Policy pages (#200)
- [x] Second review pass merged (#208)
- [x] Bug bounty page (#204)
- [ ] Key ceremony and filled genesis file
- [ ] On-call roster and freeze window
- [x] Cloudflare D1 free-tier reads fix for the credibility indexer (#205)
- [x] Cloudflare Workers request volume (no longer applies: the RPC gateway and indexers moved to our own server, 2026-12-05)
- [x] LP vault v3 implementation
- [ ] Token distribution at genesis (allocations locked in BN-155; accounts created at the key ceremony)
- [ ] Mainnet beta genesis

### 7.3 Full mainnet

- [ ] Bridge to boing.finance and other chains (Base bridge in code, not active)
- [ ] Lift the beta rails (multi-validator set, slashing, open block sync), each with its own release
- [ ] Governance activation (deferred past genesis; [BLAKE3-AND-GOVERNANCE-ACTIVATION.md](BLAKE3-AND-GOVERNANCE-ACTIVATION.md))

---

## Longer-term design goals

| Category | Key Items |
|----------|-----------|
| **UX** | Native AA, gasless, human-readable signing, simulation, social recovery |
| **Trust** | Intent display, attestation, verified addresses |
| **MEV** | VDF ordering, encrypted mempool, predictable gas |
| **Technical** | Verkle stateless clients, light-client bridges, intent architecture |
| **Ecosystem** | Open standards, bridge protocols, reusable specs |
| **Sustainability** | Emission curve, fee-dominant revenue, no reward cliffs |
