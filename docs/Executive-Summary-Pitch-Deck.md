# Boing Network — Executive Summary

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.

**Quality, enforced by the protocol.**

Boing is an independent Layer 1. Its Quality Gate checks token and contract deployments before inclusion. Automated rules reject clear violations and route uncertain cases to community review on testnet.

## What a partner can verify

1. Connect [Boing Express](https://boing.express) and request test BOING from the [faucet](https://boing.network/faucet).
2. Send a transfer or try a swap on [Boing Finance](https://boing.finance). Inspect the transaction and its block in [Boing Observer](https://boing.observer).
3. Build a test integration with `@boing-network/boing-sdk@^0.8.0`. Boing uses its own VM, 32-byte accounts and chain-bound signatures. Start with the [developer guide](https://docs.boing.network/).

## What the test demonstrates

At finalized block **360,053**, [public RPC](https://testnet-rpc.boing.network/) reported **four validators**, locked two-phase BFT and commit-certificate finality. Check `boing_getNetworkInfo` for the latest count and height.

The validator set is small. The count alone cannot establish how many independent operators control it. Quality checks reduce some deployment risks, but applications still need their own review.

## What comes next

Use `testnet-v0.1.40` before block **420,000**. Verify that `boing_getNetworkInfo` reports `execution_safety_activation_height: 420000`. After activation, only blocks made entirely of independent transfers with fully declared access lists qualify for parallel execution. Mixed blocks execute in transaction order.

The planned beta starts with one validator and restricted features. Testnet availability does not establish beta readiness. Follow the [roadmap](https://boing.network/#roadmap) for launch decisions.

## Participation and funding

[Builder Grants](https://boing.network/build/grants) applications are open. [Bug bounties](https://boing.network/bug-bounty) have separate rules. Quest rewards remain a draft. Testnet BOING has no cash value and participation creates no automatic mainnet claim.

The locked beta genesis allocation totals **1 billion BOING**. Supply after genesis is uncapped. The annual emission schedule starts at 8% of that base, multiplies by 0.85 each year and has a 1% floor. Issuance depends on blocks produced. The proposer receives 70% of each block emission. Protocol gas goes to the treasury at launch.

| Allocation | Share | Use |
|---|---:|---|
| Staking reserve | 50% | 500 million for monthly uptime rewards |
| Treasury | 20% | 19% treasury plus 1% operations |
| Community | 15% | 6% quests, 3% bug bounty and 6% grants |
| Team | 15% | Equal split between founders, 12-month cliff followed by 36 months of vesting |

See [Initial tokenomics](BOING-INITIAL-TOKENOMICS.md) for the schedule. No token generation date has been announced.
