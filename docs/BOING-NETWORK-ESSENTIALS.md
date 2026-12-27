# Boing Network — Essentials

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.

A plain-language snapshot of what Boing Network is today, what you can use, and what is still early.

**Status:** public **testnet** is live. **Mainnet is not live yet.**

---

## What is Boing Network?

Boing Network is its own **Layer 1** blockchain — a new chain built from the ground up, not a copy of another network.

Today you can:

- Create a wallet and hold testnet BOING
- Swap tokens and explore NFTs / media on-chain
- Look up blocks, accounts, and activity on the explorer
- Get free testnet BOING from the faucet
- Join the community on Discord

Everything below runs on the **public testnet**. Values and assets there are for trying things out, not for real-world money.

---

## Products

| Product | What it is | Link |
|---------|------------|------|
| **Boing Express** | The wallet — create an account, send and receive, approve app actions | [boing.express](https://boing.express) |
| **Boing Finance** | The app hub — swaps, pools, tokens, and NFTs on Boing (and related tools) | [boing.finance](https://boing.finance) |
| **Boing Observer** | The explorer — see blocks, accounts, tokens, QA decisions, and network activity | [boing.observer](https://boing.observer) |
| **Faucet** | Free testnet BOING so you can try the chain without buying anything | [boing.network/faucet](https://boing.network/faucet) |
| **Website** | Home base — docs, testnet portal, status, and community links | [boing.network](https://boing.network) |

---

## How apps talk to the chain

Apps do not “live inside” the chain. They ask a public gateway (the **RPC**) for balances, recent activity, and to submit the actions you approve in your wallet.

**Public testnet gateway:** [https://testnet-rpc.boing.network/](https://testnet-rpc.boing.network/)

In plain terms, that gateway lets apps:

- Check your balance and recent activity
- Look up blocks, tokens, and pools
- Send a transaction you already signed in Express
- Request faucet funds (via the faucet page)
- Work with on-chain media (with wallet help for larger files)

Deep method lists and integrator details: [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](BOING-NETWORK-TECHNICAL-ESSENTIALS.md) (technical companion) and [RPC-API-SPEC.md](RPC-API-SPEC.md) (full method catalog).

---

## What you can do today

- **Swap** — Trade tokens on Boing’s native DEX through Finance (wallet connected).
- **NFTs & media** — Create and view NFTs; larger media can live on the chain itself (PutBlob), with wallet-assisted upload paths.
- **Quality Gate (QA)** — Before a new token or contract lands on the ledger, Boing runs transparent checks. Clear cases are allowed or rejected automatically; odd edge cases can go to a community review pool. Goal: cut down malicious or deceptive junk while still allowing playful meme / community projects.
- **Fees & staking (high level)** — Everyday actions use a small network fee. Staking and validator rewards are part of how the chain is designed to stay secure over time; on today’s public testnet the setup is still early (see limits below).
- **Community** — Chat, feedback, and updates on [Discord](https://discord.gg/K3w9nbUw4N).

Deeper reading: [SIX-PILLARS.md](SIX-PILLARS.md) (why Boing prioritizes what it does) · [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md) (QA in more detail) · [TESTNET.md](TESTNET.md) (how to join and use testnet).

---

## Built-in extras, in plain English

Boing comes with a few things that other chains usually leave to outside services. Here is what each one does, and where its limits are.

### A ready-made exchange (the native DEX)

- **What it is:** a standard set of exchange contracts that ships with Boing. It runs on the chain like any other app; it is **not** part of the core protocol rules.
- **How prices work:** each pool holds two tokens, and the price comes from the ratio between them. Buy one token and its share of the pool shrinks, so its price goes up.
- **Who earns:** people who add tokens to a pool (liquidity providers) earn a cut of the trading fees.
- **Smart routing:** if there is no direct pool between two tokens, the router can chain **up to 6 pools** in a single swap to get you there.
- **One shared list:** Boing’s own RPC lists every pool and token, so the wallet (Express), the explorer (Observer) and Boing Finance all see the same list instead of each keeping its own.
- **Limits:** simple pools only. There is no concentrated liquidity (where providers pick a price range), and no built-in price feeds (oracles).

### File storage on the chain (blobs)

- **What it is:** you can store actual files, such as images, audio or video, on the chain itself.
- **How files are found:** each file is addressed by a fingerprint of its contents. Same file, same fingerprint; change one byte and the fingerprint changes, so nobody can quietly swap it.
- **How long it lasts:** you choose to keep (pin) a file for a set time, which you can extend later, or forever.
- **Privacy:** files can be private, so only the publisher and people they grant access to can download them.
- **NFTs:** a Boing NFT can keep the real file on the chain instead of a link to some other website that might disappear.
- **Limits:** about **8 MB per upload** through the public server today. The protocol rules allow up to **256 MB**, but bigger uploads need a more direct path than the public gateway.

### Doing many things at once (parallel execution)

- **What it is:** each transaction says up front which accounts it will read or change. Transactions that don’t touch the same accounts can run at the same time instead of waiting in one line.
- **Why it matters:** more work gets done per block, so the network keeps up when it gets busy. Solana uses a similar approach.
- **From block 420,000**, only blocks containing entirely independent transfers with complete account lists can run in parallel. The network processes mixed blocks in order.
- **Limit:** apps have to declare those accounts correctly. The wallet and SDK help with this, but an app that gets the list wrong can have its transactions fail.

### Simple, predictable fees

- **What it is:** gas has a fixed price, so a basic transfer costs about **0.00021 BOING**. You can optionally add a tip to the validator to ask for faster ordering.
- **Tradeoff:** because the price is fixed, fees don’t rise on their own to manage congestion the way some other chains do. Busy periods are handled by ordering (tips) and by running transactions in parallel instead.

Technical details: [BOING-NATIVE-DEX-CAPABILITY.md](BOING-NATIVE-DEX-CAPABILITY.md) (DEX) · [BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md) (blobs) · [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](BOING-NETWORK-TECHNICAL-ESSENTIALS.md) (parallel execution and fees).

---

## Honest limits (today)

Be clear with yourself and others:

- This is a **public testnet**, not mainnet.
- At finalized block **360,053**, [public RPC](https://testnet-rpc.boing.network/) reported **four validators**, locked two-phase BFT and commit-certificate finality. Check `boing_getNetworkInfo` for the latest count and height.
- Independent security audits are **not** finished.
- Features continue to ship and change; some Finance surfaces are still deepening (more pools, richer discovery, more staking UI).
- Testnet BOING has **no** real-world cash value.
[Builder Grants](https://boing.network/build/grants) applications are open. [Bug bounties](https://boing.network/bug-bounty) have separate rules. Quest rewards remain a draft. Testnet BOING has no cash value and participation creates no automatic mainnet claim.
When mainnet and a more decentralized validator set ship, this page will be updated.

---

## Quick links

| I want to… | Go here |
|------------|---------|
| Make a wallet | [boing.express](https://boing.express) |
| Get testnet BOING | [Faucet](https://boing.network/faucet) |
| Swap / NFTs | [boing.finance](https://boing.finance) |
| Look something up | [boing.observer](https://boing.observer) |
| Read the whitepaper | [BOING-NETWORK-WHITEPAPER](BOING-NETWORK-WHITEPAPER.md) · [PDF](../website/public/pdfs/BOING-NETWORK-WHITEPAPER.pdf) |
| Tokenomics (plain) | [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md) · [PDF](../website/public/pdfs/BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.pdf) — **BN-155:** 1B genesis, uncapped afterward; testnet ≠ mainnet claim |
| Tokenomics (locked allocation) | [BOING-INITIAL-TOKENOMICS](BOING-INITIAL-TOKENOMICS.md) · [PDF](../website/public/pdfs/BOING-INITIAL-TOKENOMICS.pdf) |
| Read the pillars | [SIX-PILLARS](SIX-PILLARS.md) · [PDF](../website/public/pdfs/SIX-PILLARS.pdf) |
| See what shipped when | [FEATURES.md](FEATURES.md) · [PDF](../website/public/pdfs/FEATURES.pdf) |
| Join Discord | [discord.gg/K3w9nbUw4N](https://discord.gg/K3w9nbUw4N) |
| Build or integrate | [Technical Essentials](BOING-NETWORK-TECHNICAL-ESSENTIALS.md) · [PDF](../website/public/pdfs/BOING-NETWORK-TECHNICAL-ESSENTIALS.pdf) · [docs index](README.md) · [dApp integration](BOING-DAPP-INTEGRATION.md) · [RPC spec](RPC-API-SPEC.md) |
| Run a node / ops | [TESTNET.md](TESTNET.md) · [RUNBOOK.md](RUNBOOK.md) |

---

*Boing Network — Quality, enforced by the protocol.*
