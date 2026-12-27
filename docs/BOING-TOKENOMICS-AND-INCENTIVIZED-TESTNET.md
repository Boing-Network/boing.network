# BOING tokenomics & incentivized testnet

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.

A plain-language guide to how BOING is meant to work, and how the **public testnet** relates to a possible **incentivized** phase later.

**Status:** public **testnet** (chain **6913**) is live. **Mainnet is not live.** An **incentivized** rewards program is **not** running today.  
**This page does not set a launch date** and does not promise you mainnet tokens for trying the testnet.

See the [locked beta economics](BOING-INITIAL-TOKENOMICS.md) for the detailed parameters.
For the long design write-up: [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md).

---

## What BOING is for

BOING is the native token of Boing Network. On mainnet (when it ships) it would be used for:

- Paying small network fees
- Securing the chain (staking / validators)
- Funding treasury work (audits, tooling, ecosystem)
- Community programs (grants, quests, bug bounties) under transparent rules

On **today’s testnet**, BOING is only for trying things out. It has **no** real-world cash value.

---

## Testnet is not a mainnet claim

Please read this twice:

1. Using the faucet, completing quests, swapping on Finance, browsing Observer, or running a node **does not** mean you are owed mainnet BOING.
2. If we later run an **incentivized testnet**, rewards would only apply under a **published rules page**, with **caps**, and only while that program is marked **live**. Completing practice quests before that day does not create a claim unless those rules say so.

We want people on the testnet to learn the stack and help find bugs — not to treat every faucet drip as an airdrop ticket.

---

## Initial allocation and emissions

The locked beta genesis allocation totals **1 billion BOING**. Supply after genesis is uncapped. The annual emission schedule starts at 8% of that base, multiplies by 0.85 each year and has a 1% floor. Issuance depends on blocks produced. The proposer receives 70% of each block emission. Protocol gas goes to the treasury at launch.

| Allocation | Share | Use |
|---|---:|---|
| Staking reserve | 50% | 500 million for monthly uptime rewards |
| Treasury | 20% | 19% treasury plus 1% operations |
| Community | 15% | 6% quests, 3% bug bounty and 6% grants |
| Team | 15% | Equal split between founders, 12-month cliff followed by 36 months of vesting |

See [Initial tokenomics](BOING-INITIAL-TOKENOMICS.md) for the schedule. No token generation date has been announced.

## Community programs

[Builder Grants](https://boing.network/build/grants) applications are open. [Bug bounties](https://boing.network/bug-bounty) have separate rules. Quest rewards remain a draft. Testnet BOING has no cash value and participation creates no automatic mainnet claim.

The [bug bounty](https://boing.network/bug-bounty) is open. Report privately through [GitHub Security Advisories](https://github.com/Boing-Network/boing.network/security/advisories/new). Medium and Low awards approved before launch are credited at mainnet beta genesis if the address arrives in time. Later approvals pay when the fix ships. Critical and High awards vest over 36 months.

## Path toward an incentivized testnet

We want to reach mainnet carefully. The preferred path is:

1. **Public testnet** — try the wallet, DEX and explorer on chain 6913.
2. **Soak & feedback** — users, developers, and operators exercise Express, Finance, and Observer; report bugs; improve docs.
3. **Publish rules** — criteria, caps, start/end, and “what is not a claim.”
4. **Short incentivized phase** (design sketch: about **2–4 weeks**) — optional recognition from the Community pot.
5. **Mainnet when ready** — no invented calendar date here.

Announcements will land on official channels (website, Discord). Until then, the portal banner is correct: **incentivized testnet is not currently running.**

---

## How to join today (no rewards required)

| I want to… | Go here |
|------------|---------|
| Make a wallet | [Boing Express](https://boing.express) |
| Get testnet BOING | [Faucet](https://boing.network/faucet) |
| Swap / NFTs | [Boing Finance](https://boing.finance) |
| Explore the chain | [Boing Observer](https://boing.observer) |
| Open the Testnet Hub | [boing.network/testnet](https://boing.network/testnet) |
| Join as a role (user / developer / operator) | [Register](https://boing.network/testnet/register) |
| Run a node | [Join Testnet](https://boing.network/testnet/join) · [Validator guide](https://boing.network/testnet/operators/validator) |
| Read the detailed draft | [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md) |
| Read the whitepaper | [BOING-NETWORK-WHITEPAPER.md](BOING-NETWORK-WHITEPAPER.md) |

**Public RPC:** [https://testnet-rpc.boing.network/](https://testnet-rpc.boing.network/) · chain id **6913**.

---

## Honest limits (today)

- Public testnet only — **not** mainnet
- At finalized block **360,053**, [public RPC](https://testnet-rpc.boing.network/) reported **four validators**, locked two-phase BFT and commit-certificate finality. Check `boing_getNetworkInfo` for the latest count and height.
- Independent security audits are **not** finished
- Large media uploads have practical size limits even when the consensus cap is higher
- Testnet BOING is worthless as money
