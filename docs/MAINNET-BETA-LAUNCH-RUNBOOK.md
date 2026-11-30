# Mainnet beta launch runbook (chain 6914)

**Audience:** Nico + whoever holds the second key and the on-call pager.
**Status:** Prepared 2026-11-30. No launch date is set here. Gates and evidence: [MAINNET-READINESS.md](MAINNET-READINESS.md).
**Why a beta:** there is no external audit. The internal review (Nov 2026) found consensus issues that are only safe with one validator, so the network launches behind the rails below and each rail is lifted only when its fix ships.

---

## 1. What the beta is

| Rail | Where it is enforced | Lifted when |
|------|----------------------|-------------|
| Exactly **one static validator** (the genesis validator); no open or stake-weighted set; round-robin leader | Node refuses to start otherwise (`crates/boing-node/src/mainnet_genesis.rs`) | Votes bound to the view (H1), locking rule (C2), signed proposals (H3) ship |
| Block sync only from **trusted peers** (`BOING_SYNC_TRUSTED_PEERS`) | Node refuses to start a P2P node without it | Blocks carry a verified commit certificate (C1) |
| **Equivocation and liveness slashing off** | Pinned in the mainnet preset; env overrides refused | Same as the first row |
| **Governance txs, Blake3 opcode, media blobs, Base bridge off** | Node refuses to start with any activation height set | Each gets its own review and a release |
| **DEX: pool v11 only.** v1–v10 deploys are rejected by the QA registry committed at genesis | `crates/boing-node/config/qa_registry.mainnet-beta.json` | v12 with a fee cap or timelock (M2) |
| Apps refuse any pool that is not v11 with the keyless fee admin and a 30 bps fee | SDK `assertMainnetBetaPool`; Finance `mainnetBetaRails.js` | Same as above |
| Per-token swap and pool caps, labelled "Mainnet beta: limits apply"; multihop off | Finance (`REACT_APP_MAINNET_BETA_CAPS_JSON`) | Bounty has run clean for a few weeks, then raise in steps |
| Base vault mint caps (`setMintCaps`), mint refused until set | `boing.finance/contracts/bridge` | Multi-validator attestation |

**DEX at launch: off.** The only native asset on day 0 is BOING, so there is no canonical pair to list. Do not deploy the factory or directory at genesis. Turn the DEX on later with section 8.

Lifting any rail is a code change and a new release. There is no env flag for it on purpose.

## 2. Key ceremony and genesis

Follow the Project store checklist `docs/mainnet-key-ceremony-checklist.md` (offline machine, two custodians, paper + encrypted backups, nothing in git). Generate these Ed25519 keys:

| Genesis label | Amount (BOING) | Custody |
|---------------|---------------:|---------|
| `validator` | 0 (earns block rewards; publicly labelled staking reserve) | Fly secret on `boing-mainnet-1` + offline backup |
| `staking_reserve` | 500,000,000 | Offline, two custodians |
| `treasury` | 200,000,000 | Offline, two custodians (pays audits, infra, bounty top-ups) |
| `community_quests` | 60,000,000 | Offline |
| `community_bug_bounty` | 30,000,000 | Offline; pays bounty awards |
| `community_grants` | 60,000,000 | Offline |
| `team_nico_vest_m24` / `_m36` / `_m48` | 25,000,000 each | Nico, offline |
| `team_partner_vest_m24` / `_m36` / `_m48` | 25,000,000 each | Partner, offline |

Economics are the BN-155 lock of 2026-11-30 ([BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md)).

**Team vesting is enforced by custody, not by the chain.** The protocol has no vesting lock today. Each team member's 75M is split into three accounts that may be spent only after month 24, 36 and 48 respectively, which is never ahead of the agreed schedule (12-month cliff, then 36 months linear). The accounts are public, so anyone can check they stay untouched. Replace this with an on-chain vesting contract before month 12. Say this plainly in the launch post.

Then:

1. Put the public keys (32-byte hex) into `crates/boing-node/config/genesis.mainnet-6914.json` in place of every `CEREMONY:` value.
2. `cargo test -p boing-node --lib mainnet_genesis` and `cargo test -p boing-node --test mainnet_beta_genesis`. The node also refuses to start if any placeholder is left, the total is not exactly 1B, an account repeats, or the validator holds an allocation.
3. Rehearse on a private machine: `BOING_CHAIN_ID=6914 BOING_MAINNET_GENESIS_FILE=… boing-node …` with throwaway keys. Check the startup log line `Mainnet beta: genesis file blake3=0x…`.
4. Merge, tag the release (`mainnet-beta-v0.1.0`), and publish the genesis file's BLAKE3 hash from the startup log in the launch post.

## 3. Freeze window

Seven days before genesis, freeze economics, consensus parameters, the genesis file and the QA registry. Allowed during the freeze: Critical/High security fixes, testnet-only ops, docs, CI. Full allow/deny list: Project store `docs/mainnet-freeze-window.md`. Thaw approver: Nico, with the backup named before the freeze starts.

## 4. Infrastructure

| Piece | Config | Notes |
|-------|--------|-------|
| Validator | `fly.mainnet-1.toml` (`boing-mainnet-1`) | Secrets: `BOING_VALIDATOR_KEY`, `BOING_OPERATOR_RPC_TOKEN`, `BOING_ORIGIN_GATE_TOKEN`, `BOING_SYNC_TRUSTED_PEERS` (standby peer id) |
| Hot standby | `fly.mainnet-standby.toml` (`boing-mainnet-standby`) | `BOING_VALIDATOR=0`, no validator key. `BOING_SYNC_TRUSTED_PEERS` = validator peer id |
| Public RPC | `workers/public-rpc-gateway` `--env mainnet` → `https://rpc.boing.network/` | Same origin-gate secret as the Fly apps. Lock `*.fly.dev` with the origin gate as on testnet ([FLY-IO.md](FLY-IO.md)) |
| Probe | `.github/workflows/mainnet-beta-probe.yml` | Set repo variables `MAINNET_RPC_URL`, `MAINNET_PROBE_MIN_PEERS=1`, then `MAINNET_PROBE_MIN_HEIGHT` after launch |

Order: create both Fly apps and volumes → set secrets → deploy the standby first so its peer id is known → put it in the validator's `BOING_SYNC_TRUSTED_PEERS` → deploy the validator → put the validator's peer id in the standby's list and restart it → deploy the gateway → add the DNS record → set `NEXT_PUBLIC_MAINNET_RPC` (Observer), the Express mainnet RPC and `/api/networks` only after the first block.

The Worker shares the Free plan's daily request budget with testnet. If the probe starts failing with a non-JSON response, it is the 1027 cliff. Moving to Workers Paid is Nico's call.

## 5. Monitoring and on-call

- **Alert:** the probe runs every 10 minutes. A failed run emails the GitHub account that last edited the workflow schedule. It checks gateway health, `boing_health` (ok, chain 6914, the standby connected), rail drift (slashing, bridge, governance, Blake3 must be off), and that the height never drops below the launch value.
- **Not covered by the probe:** blocks are produced only when there are transactions, so a quiet chain looks the same as a stalled one. During week 1, the on-call person sends one small self-transfer each morning and checks it lands. A canary transaction in the probe is a follow-up.
- **On-call:** name a primary and a backup, and open the week-1 incident channel the day of genesis (template: Project store `docs/mainnet-oncall-week1.md`). Severity levels and the first hour follow [RUNBOOK.md](RUNBOOK.md) §5–6 and §8.

## 6. Halt, resume, upgrade, standby cutover

**Who can halt:** Nico, and the named backup. Halting needs no second approval.

**Halt** (there is no in-protocol pause): `fly machine list -a boing-mainnet-1`, then `fly machine stop <id> -a boing-mainnet-1`. Blocks stop and state freezes. Post in the incident channel and on the site banner: what is affected, that funds are not moved, the next update time.

**Resume:** `fly machine start <id> -a boing-mainnet-1`, confirm with `boing_health` that the height continues from where it stopped, post the all-clear.

**Upgrade:** new binary, new behaviour behind an activation height above the tip (the existing pattern). Pin the minimum Express, SDK and Observer versions before the height. Under the beta rails, consensus-gate env overrides are refused, so a gate change is always a release.

**Cutover to the standby** (validator host lost):

1. Make sure `boing-mainnet-1` is stopped and cannot restart (`fly machine stop <id>`, and `fly secrets unset BOING_VALIDATOR_KEY -a boing-mainnet-1` if the host is reachable). Two nodes with the validator key is equivocation.
2. Check the standby's height equals the last height the validator produced.
3. On the standby: `fly secrets set BOING_VALIDATOR_KEY=… -a boing-mainnet-standby`, set `BOING_VALIDATOR=1`, redeploy.
4. Point the gateway's `RPC_BACKENDS` at the standby first. Build a new standby before doing anything else.

## 7. Launch day sequence

| When | Step |
|------|------|
| T−14d | Key ceremony; genesis finalized and merged; release tagged |
| T−7d | Freeze starts; bounty page and private intake live; on-call named |
| T−1d | Infra deployed and stopped at height 0; probe dry-run; launch post drafted with the genesis hash, the rails, the caps and the disclosures in §9 |
| T0 | Start the validator; first transaction from the treasury; probe variables set; Express / Observer / `/api/networks` switched on |
| T+1h | Check probe, peers and the first blocks; post the launch announcement |
| T+1w | Review incidents, then decide whether to raise any cap |

## 8. Turning the DEX on later

When a second asset exists and the bounty has run clean for a few weeks:

1. Deploy the factory and directory from the treasury key.
2. For each canonical pair: deploy pool **v11**, `set_tokens`, then `set_fee_admin(0x4e4f46454541444d494e…01)` (the keyless `MAINNET_BETA_NO_FEE_ADMIN`) **before** the first `add_liquidity`, seed, then `register_pair`. Do it while the gateway allows only operator traffic, so nobody can squat the pair first. `scripts/deploy-native-value-dex.mjs` does the testnet v10 version of this and needs a v11 + fee-admin variant.
3. Set Finance's `REACT_APP_MAINNET_BETA_CAPS_JSON` for exactly those tokens and publish the caps.

## 9. Disclosures for the launch post

- No external audit yet; an internal review and a bug bounty instead. Limits apply and are published.
- One validator run by the team. Its block rewards count as staking reserve, not team tokens.
- Block rewards are paid per block, and blocks are produced only when there are transactions. Year-1 issuance is therefore below the 8% headline until activity fills blocks.
- Transfer ACL privacy is best-effort (M9): it is not part of the state commitment.
- Team tokens vest under custody (section 2), not an on-chain lock yet.

## 10. Bug bounty

- **Intake:** GitHub Security Advisories on `Boing-Network/boing.network` (private). 90-day disclosure window.
- **Paid from:** the `community_bug_bounty` genesis account (3%). Pay only on valid, reproducible reports.
- **Scope and tiers:** the table in the internal security review (Critical: consensus safety, VM non-determinism, v11 pool theft, signature bypass; High: single-peer liveness halts, honest-validator slashing; Medium: RPC/mempool DoS above limits, fee extraction, indexer spoofing). Out of scope: already-listed findings, v1–v10 pools, testnet-only issues, third-party sites.
- **Amounts per tier:** Nico to set before the bounty page goes live.
