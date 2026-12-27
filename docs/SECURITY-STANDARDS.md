# Boing Network — Security Standards

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.
>
> The [bug bounty](https://boing.network/bug-bounty) is open. Report privately through [GitHub Security Advisories](https://github.com/Boing-Network/boing.network/security/advisories/new). Medium and Low awards approved before launch are credited at mainnet beta genesis if the address arrives in time. Later approvals pay when the fix ships. Critical and High awards vest over 36 months.

> 👋 **Everyday users:** keys never leave [Boing Express](https://boing.express). Treat anyone asking for a private key as hostile.  
> 🛠️ **Developers:** Ed25519 + BLAKE3 + bincode — not secp256k1 / keccak. Simulate before submit.  
> 🛰️ **Operators:** BFT 1/3, RPC rate limits, incident path below.

**Purpose:** Top-tier security across protocol, network, application, and operational layers.  
**References:** [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md), [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md), [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md)

```mermaid
flowchart TB
  subgraph protocol [Protocol]
    BFT[Two-phase BFT and commit certificates]
    Crypto[Ed25519 + BLAKE3]
    QA[Deploy QA]
  end
  subgraph network [Network]
    Noise[libp2p Noise]
    Rate[RPC rate limits]
  end
  subgraph app [Application]
    Wallet[Client-side keys]
    Sim[Simulate then submit]
  end
  protocol --> network --> app
```

---

## Table of Contents

1. [Protocol-Level Security](#1-protocol-level-security)
2. [Network-Level Security](#2-network-level-security)
3. [Application-Level Security](#3-application-level-security)
4. [Operational Security & Governance](#4-operational-security--governance)
5. [Security Contacts](#5-security-contacts)

---

## 1. Protocol-Level Security

### 1.1 Consensus (Locked two-phase BFT with proof of stake)

| Measure | Description | Status |
|---------|-------------|--------|
| **Byzantine Fault Tolerance** | Finality requires a commit certificate under the configured quorum rules | Consensus v2 active since testnet block 280,000 |
| **PoS + Slashing** | Validators stake BOING; malicious behavior penalized | ✓ Implemented |
| **VRF Leader Selection** | Unpredictable, unbiased leader election (`LeaderElection::Vrf` / `BOING_LEADER_ELECTION=vrf`, ECVRF proofs; RoundRobin remains default) | ✓ Implemented (optional; flag + tests) |
| **Equivocation Detection** | Double-signing detected and slashed | ✓ Consensus |

### 1.2 Cryptography

| Measure | Description | Status |
|---------|-------------|--------|
| **Cryptographic primitives** | Ed25519 signatures, BLAKE3 hashing | ✓ In use |
| **Secure Key Management** | HD wallets, multi-sig for critical ops | Roadmap |
| **Post-Quantum** | Investigate quantum-resistant algorithms for long-term integrity | Research target |

### 1.3 Smart Contract Security (Rust VM)

| Measure | Description | Status |
|---------|-------------|--------|
| **Memory Safety** | Rust prevents buffer overflows, null derefs | ✓ Core in Rust |
| **Formal Verification** | Mathematical proof for critical contracts (staking, DeFi, automation) | Roadmap |
| **Continuous Audits** | Independent audits of core protocol and contracts | Roadmap |

### 1.4 State Management (Verkle Trees)

| Measure | Description | Status |
|---------|-------------|--------|
| **Data Integrity** | Verkle trees for compact proofs; smaller, verifiable state | ✓ Sparse Merkle |
| **Stateless Clients** | More participants can validate without full state | ✓ Proof APIs |

---

## 2. Network-Level Security

### 2.1 P2P Layer

| Measure | Description | Status |
|---------|-------------|--------|
| **Decentralized Bootstrapping** | DHT + gossip-first; bootnode rotation | Roadmap |
| **Encrypted Transport** | Noise + TLS over TCP (libp2p) | ✓ libp2p |
| **DDoS Resistance** | HTTP RPC rate limits (`RateLimitConfig`); P2P **per-IP connection cap** (`--max-connections-per-ip`); gossip payload signature verification before mempool | ✓ See [RUNBOOK.md](RUNBOOK.md) §8.1, [TECHNICAL-SPECIFICATION.md](TECHNICAL-SPECIFICATION.md) §12.3 |
| **Gossip integrity** | Signed tx gossip (`SignedTransaction`); invalid signatures dropped | ✓ `boing-node` P2P ingest |
| **Sybil / Eclipse Mitigation** | Reputation, stake requirements, diverse connections; partial relief via per-IP connection limits | Partial / roadmap |

### 2.2 Client Diversity

| Measure | Description |
|---------|-------------|
| **Multiple Implementations** | Encourage independent clients (different languages/teams) |
| **Rationale** | Single client bug cannot compromise entire network |

---

## 3. Application-Level Security

### 3.1 Boing SDK

| Measure | Description |
|---------|-------------|
| **Secure Defaults** | Guide developers toward secure patterns |
| **Integrated Security Tools** | Static analysis, vulnerability scanning, testing |
| **Human-Readable Signing** | Users understand what they authorize |

### 3.2 Decentralized Automation

| Measure | Description | Status |
|---------|-------------|--------|
| **ZKPs / Fraud Proofs** | Verify off-chain execution | Design in DEVELOPMENT-AND-ENHANCEMENTS (appendix) |
| **Decentralized Oracles** | External data via decentralized oracle networks | Roadmap |
| **Executor Incentives & Slashing** | Economic alignment for honest execution | ✓ ExecutorIncentive |

### 3.3 User-Facing Security

| Measure | Description |
|---------|-------------|
| **Account Abstraction** | Smart-contract wallets; MFA, limits, spending policies |
| **Social Recovery** | Recovery without single seed phrase; guardians, time locks |

---

## 4. Operational Security & Governance

### 4.1 Audits & Bug Bounties

| Measure | Description |
|---------|-------------|
| **Continuous Audits (goal)** | Multiple independent firms; core protocol and new features |
| **Bug Bounty Program** | Generous rewards for responsible disclosure |
| **Scope** | Consensus, execution, automation, bridges |

### 4.2 Governance

| Measure | Description | Status |
|---------|-------------|--------|
| **Phased Upgrades** | Proposal → Cooling → Execution | ✓ boing-governance |
| **Community Vetting** | Security-critical changes reviewed by community |
| **No Central Control** | Parameter and upgrade control decentralized |

### 4.3 Transparency & Incident Response

| Measure | Description |
|---------|-------------|
| **Transparency** | Public security posture, audit reports, incidents |
| **Incident Response Plan** | Clear, tested process for vulnerabilities and attacks |
| **Communication** | Fast, accurate disclosure to users and ecosystem |

---

## 5. Security Contacts

| Channel | Use |
|---------|-----|
| **Security advisories** | [GitHub Security Advisories](https://github.com/Boing-Network/boing.network/security/advisories/new) — for responsible disclosure of vulnerabilities |
| **Bug bounty** | [Program scope and award terms](https://boing.network/bug-bounty) |
| **Incident response** | See [RUNBOOK.md](RUNBOOK.md) §6; severity-driven communication |

**For vulnerabilities:** Please report via GitHub Security Advisories. Do not open public issues for security-sensitive findings.

---

## Security Checklist

- [ ] VRF/VDF for leader selection
- [ ] Post-quantum cryptography research
- [ ] Formal verification for critical contracts
- [ ] Continuous external audits
- [x] Bug bounty program published
- [x] DDoS resistance (RPC rate limits, mempool per-sender cap)
- [ ] Sybil/eclipse mitigation in P2P
- [ ] SDK security tools (static analysis, scanning)
- [x] Incident response runbook (RUNBOOK §6)

---

*Boing Network — Quality, enforced by the protocol.*
