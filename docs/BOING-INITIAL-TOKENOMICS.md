# BOING — Initial tokenomics

> **27 December 2026 | Public testnet · chain 6913**
>
> Mainnet beta (6914) is postponed with no launch date. Independent audits remain incomplete.

**Status:** mainnet genesis economics **locked 2026-11-30 (BN-155)** — see § 0. Incentivized-testnet sections remain a planning draft.  
The allocation and emission rules below apply to planned beta genesis. Recognition for testnet activity remains under discussion.
**No TGE date** is asserted here. (The mainnet beta network is postponed with no date set; its date, once set, is a network date, not a TGE.)

**Audience:** founders, partners, operators writing rules pages. Everyday readers: [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md).

**Cross-links:** [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md) § Tokenomics · [BOING-NETWORK-WHITEPAPER.md](BOING-NETWORK-WHITEPAPER.md) · [TESTNET.md](TESTNET.md) Part 3 · crate [`boing-tokenomics`](../crates/boing-tokenomics/src/lib.rs).

---

## 0. Locked for mainnet beta genesis (2026-11-30)

| Item | Locked value | Where it lives |
|------|--------------|----------------|
| Genesis split | 50% staking reserve · 20% treasury (19% treasury + 1% operations) · 15% community · 15% team | `crates/boing-node/config/genesis.mainnet-6914.json` |
| Staking reserve | 500M in a keyless reward pool, paid by the chain monthly: up to 4,166,666 BOING a month, split by validator uptime (90% minimum, at most 1/10 of a month per validator, team validator excluded); unpaid amounts stay in the pool ([BOING-STAKING-REWARD-POOL.md](BOING-STAKING-REWARD-POOL.md)) | `boing-tokenomics::reward_pool`, genesis file |
| Operations | 1% (10M), carved from the treasury, held by Nico, spendable from launch for operating costs (infra, domains, services); not vested; every spend listed in [OPERATIONS-SPEND.md](OPERATIONS-SPEND.md). BOING has no market at launch, so it pays costs only once there is liquidity | same file + runbook §2 |
| Community sub-pots | 6% quests · 3% bug bounty · 6% grants | same file |
| Team | 15%, equal Nico / partner split, 12-month cliff then 36 months linear; three tranche accounts per person at genesis, each locked on chain right after launch with native vesting (12 monthly steps starting months 13 / 25 / 37, fully vested at month 48; [BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)). Schedule ids: _to be added after launch_ | same file + [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) §2 |
| Fee path | 100% of gas to the protocol treasury on day one | `NetworkFeePolicy::micro_fee_default()` in the mainnet preset |
| Emissions | 8% year-1 of the 1B base, 0.85 yearly decay, 1% floor, 70% to the proposer | `boing-tokenomics` constants |

Block emissions are paid per produced block and blocks are produced only when there are transactions, so realised issuance is below the headline rate until blocks fill.

---

## 1. Hard facts vs planning

| Topic | Status | Notes |
|-------|--------|--------|
| Public testnet chain id **6913** | **Fact** | Live; values are test-only |
| Mainnet chain id **6914** | **Planned** | Not live |
| Genesis / initial supply = **1,000,000,000** BOING (`INITIAL_SUPPLY`) | **Locked (BN-155)** | 1B at genesis only — schedule base for emissions; **not** a minting ceiling |
| Supply ceiling after genesis | **Locked (BN-155): uncapped** | Block emissions continue past 1B under the declining schedule + floor; no hard-cap clamp ([design plan](BOING-BLOCKCHAIN-DESIGN-PLAN.md#emissions-after-genesis)) |
| Historical hard-cap clamp (`MAX_SUPPLY` / audit #61 item 40) | **Superseded** | Clamp removed from producer/validation; `MAX_SUPPLY` remains an alias of `INITIAL_SUPPLY` only |
| Incentivized testnet rewards program | **Not running** | Public testnet is open for soak; rewards are **not** live and do **not** create a mainnet claim |
| TGE calendar date | **Undecided** | Do not invent one. The mainnet beta network date (postponed, not set) is separate |

### Testnet ≠ mainnet claim

- Completing quests, running a node, or registering in the Testnet Portal **does not** entitle anyone to mainnet BOING unless a **published incentivized-testnet rules page** says so and a rewards program is explicitly **live**.
- Testnet BOING has **no** cash value.
- Any future mainnet recognition for testnet work would be **capped**, paid from a reserved Community & Grants slice, and announced on official channels — never implied by faucet drips or leaderboard practice.

## 2. Allocation and programs

[Builder Grants](https://boing.network/build/grants) applications are open. [Bug bounties](https://boing.network/bug-bounty) have separate rules. Quest rewards remain a draft. Testnet BOING has no cash value and participation creates no automatic mainnet claim.

The [bug bounty](https://boing.network/bug-bounty) is open. Report privately through [GitHub Security Advisories](https://github.com/Boing-Network/boing.network/security/advisories/new). Medium and Low awards approved before launch are credited at mainnet beta genesis if the address arrives in time. Later approvals pay when the fix ships. Critical and High awards vest over 36 months.

## 3. Emissions

For year n, the schedule uses the greater of 1% and 8% × 0.85^(n−1) of the initial billion. Year two therefore uses 6.8%. Actual issuance varies with block production. This schedule is separate from distributions out of the staking reserve.

## 4. Fee split

| Model | Validators / proposer | Treasury | Burn | Status |
|-------|----------------------:|---------:|-----:|--------|
| **Design target (maturity)** | **80%** | **20%** | **0%** (optional 0–5%) | **Proposed** |
| **Current public testnet runtime** | Protocol gas **0%** (100% treasury); tips **100% proposer**; block emission to proposer | **100%** of protocol gas | **0%** | **Fact** |

See [OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md). Micro fee target (~0.00021 BOING/transfer at recommended BPS) is product preference, not a TGE claim.

**Undecided:** when (if ever) mainnet moves from treasury-default gas to the 80/20 design target; tip BPS bounds.

---

## 5. Incentivized testnet framing

| Item | Status |
|------|--------|
| Public testnet open for users / devs / operators | **Fact** (chain **6913**) |
| Rewards program live | **No** — not currently running |
| Path: soak → publish rules → short Phase 1 (2–4 weeks) → capped recognition from Community pot | **Proposed** process |
| Duration of first program | **Proposed** 2–4 weeks ([TESTNET.md](TESTNET.md) Part 3) |
| Start/end calendar dates | **Undecided** — fill only when announcing |
| Mainnet claim from testnet activity alone | **Rejected** — requires live rules + explicit eligibility |

### Role sketch (when a program is live)

| Role | Primary testnet activity | Optional mainnet link (capped) |
|------|--------------------------|--------------------------------|
| Users | Faucet, Express, Finance, Observer quests, feedback | From quest/airdrop sub-pot |
| Developers | Deploy, register dApp, bug reports | Grants / bounty eligibility |
| Operators | Run node, uptime, leaderboard practice | Small allocation or NFT for top N |

Full ops checklist: [TESTNET.md](TESTNET.md) Part 3. Portal: [boing.network/testnet](https://boing.network/testnet).

---

## 6. Honest network limits (today)

Do not contradict these in tokenomics marketing:
- The public validator set is small. Check the live consensus count before assessing redundancy.
- Single hosted public validator on one server we run ourselves; not multi-region HA
- Independent audits unfinished
- PutBlob consensus cap 256 MiB ≠ practical public-gateway body size
- Governance / some opcodes still height- or env-gated

---

## 7. Decisions still open

The team has yet to announce quest eligibility, caps, dates or a claim process. Any later change to the fee split would need a separate decision.


## 8. Document map

| Doc | Role |
|-----|------|
| This file | Locked economics and outstanding program decisions |
| [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md) | Plain-language companion (+ PDF) |
| [BOING-BLOCKCHAIN-DESIGN-PLAN.md](BOING-BLOCKCHAIN-DESIGN-PLAN.md) | Long-form design + sustainability |
| [BOING-NETWORK-WHITEPAPER.md](BOING-NETWORK-WHITEPAPER.md) | Protocol + product; no invented launch date |
| [TESTNET.md](TESTNET.md) Part 3 | Incentivized program ops design |
| `crates/boing-tokenomics` | Implemented emission / fee / `INITIAL_SUPPLY` constants (uncapped after genesis) |

---

*Draft only — update when decisions lock. No rewards offer is made by this document.*
