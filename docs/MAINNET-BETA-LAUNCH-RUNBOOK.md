# Mainnet beta launch runbook (chain 6914)

**Audience:** Nico + whoever holds the second key and the on-call pager.
**Status:** Prepared 2026-11-30. No launch date is set here. Gates and evidence: [MAINNET-READINESS.md](MAINNET-READINESS.md).
**Why a beta:** there is no external audit. The internal review (Nov 2026) found consensus issues that are only safe with one validator, so the network launches behind the rails below and each rail is lifted only when its fix ships.

> **Hosting plan changed (2026-12-06): mainnet will not run on Fly.io.** The Fly-specific parts of this runbook (`fly.mainnet-*.toml`, `fly` commands, `*.fly.dev` URLs, Fly volume snapshots, the restore drill against `boing-testnet-1`) and the Cloudflare Worker gateway's daily-budget notes are superseded. They stay below only as a record until the new mainnet hosting plan is written. The public testnet has run on our own server behind Cloudflare Tunnel since 2026-12-05 ([INFRASTRUCTURE-SETUP.md](INFRASTRUCTURE-SETUP.md)). The rails, keys, monitoring and halt policy are unaffected.

---

## 1. What the beta is

| Rail | Where it is enforced | Lifted when |
|------|----------------------|-------------|
| Exactly **one static validator** (the genesis validator); no open or stake-weighted set; round-robin leader | Node refuses to start otherwise (`crates/boing-node/src/mainnet_genesis.rs`) | Votes bound to the view (H1), locking rule (C2), signed proposals (H3) ship |
| Block sync only from **trusted peers** (`BOING_SYNC_TRUSTED_PEERS`) | Node refuses to start a P2P node without it | Blocks carry a verified commit certificate (C1) |
| **Equivocation and liveness slashing off** | Pinned in the mainnet preset; env overrides refused | Same as the first row |
| **Governance txs, media blobs, Base bridge off** | Node refuses to start with any activation height set | Each gets its own review and a release |
| **Blake3 opcode on from genesis** (height 0, pinned in the mainnet preset; the env var and CLI flag are refused). The fixed token templates need it: reference fungible **v5** and secured **v3** key storage by BLAKE3 (GHSA-rc7f-6m44-f4j9, GHSA-2774-c9f3-w5xh). With it off, only the XOR-keyed fungible v2/v4 and secured v1/v2 templates could deploy, and those let a holder overwrite other slots. Apps deploy v5 / secured v3 on the beta | `mainnet_preset().blake3_opcode_from`, `MAINNET_PINNED_GATE_ENVS` | Permanent |
| **DEX: pool v12 only.** v12 caps the swap fee on-chain at 100 bps (M2). v1–v11 pools and the v1 directory / create-and-seed factory are rejected by the QA registry committed at genesis. Canonical pools come only from the **v2 pool factory**, which embeds the v12 code, pins 30 bps, burns the fee admin and lets only the treasury create pools; the **v2 directory** accepts registrations only from that factory (H4). The blocklist matches exact code hashes, so a one-byte copy of an old template still deploys: apps read pools from the v2 directory or check the v12 hash | `crates/boing-node/config/qa_registry.mainnet-beta.json`, `crates/boing-execution/src/native_dex_v2.rs` | Stays |
| **No community QA review.** An Unsure deploy is rejected (public review would let any two funded accounts approve it) | `crates/boing-node/config/qa_pool_config.mainnet-beta.json` | Stake-gated or appointed reviewers |
| **VM work is paid up front.** Contract calls, batches and deploys need the fee for their max gas (0.1 BOING for a call), or only for their signed **declared gas limit** when they carry one (wallets estimate it from `boing_simulateTransaction`; a swap at ~350k gas needs ~0.0035 BOING); failed VM txs pay the gas they used; the builder caps VM work per block | `mainnet_history().vm_gas_upfront_from`, `MAX_BLOCK_VM_GAS` | Permanent |
| **10M gas per contract call** (testnet 40M). Heaviest DEX op ≈ 3.6M; NFT `mint_batch` ≈ 140 per call | `MAINNET_CONTRACT_CALL_GAS_LIMIT` | Stays; the declared per-tx gas limit (`SignedTransaction.gas_limit`) already lets wallets reserve less |
| Apps refuse any pool that is not v12 with the keyless fee admin and a 30 bps fee | SDK `assertMainnetBetaPool` (`MAINNET_BETA_POOL_V12_CODE_HASH`); Finance `mainnetBetaRails.js` (must move to the v12 hash) | Same as above |
| Per-token swap and pool caps, labelled "Mainnet beta: limits apply"; multihop off | Finance (`REACT_APP_MAINNET_BETA_CAPS_JSON`) | Bounty has run clean for a few weeks, then raise in steps |
| Base vault mint caps (`setMintCaps`), mint refused until set | `boing.finance/contracts/bridge` | Multi-validator attestation |

**DEX at launch: off.** The only native asset on day 0 is BOING, so there is no canonical pair to list. Do not deploy the factory or directory at genesis. Turn the DEX on later with section 8.

Lifting any rail is a code change and a new release. There is no env flag for it on purpose.

## 2. Key ceremony and genesis

Follow the Project store checklist `docs/mainnet-key-ceremony-checklist.md` (offline machine, two custodians, paper + encrypted backups, nothing in git). Generate these Ed25519 keys:

| Genesis label | Amount (BOING) | Custody |
|---------------|---------------:|---------|
| `validator` | 0 (earns block emission; excluded from the reward pool) | Fly secret on `boing-mainnet-1` + offline backup |
| `staking_reserve` | 500,000,000 | No key: `PROTOCOL:staking_reward_pool`, the keyless reward pool paid monthly by uptime ([BOING-STAKING-REWARD-POOL.md](BOING-STAKING-REWARD-POOL.md)) |
| `treasury` | 190,000,000 | Offline, two custodians (pays audits, bounty top-ups and anything the operations account cannot cover) |
| `operations` | 10,000,000 (1%, carved from the treasury) | Nico; spendable from launch for operating costs (hosting and other infra, domains, services). Every spend is listed in `docs/OPERATIONS-SPEND.md` |
| `community_quests` | 60,000,000 | Offline |
| `community_bug_bounty` | 30,000,000 less the `bounty_awards` paid at genesis (28,862,000 today) | Offline; pays bounty awards made after launch |
| `community_grants` | 60,000,000 | Offline |
| `team_nico_vest_m24` / `_m36` / `_m48` | 25,000,000 each | Nico, offline |
| `team_partner_vest_m24` / `_m36` / `_m48` | 25,000,000 each | Partner, offline |

Economics are the BN-155 lock of 2026-11-30 ([BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md)).

**Team vesting is locked on chain right after launch (decided 2026-12-01).** Genesis is unchanged: each team member's 75M sits in three tranche accounts (`_m24`, `_m36`, `_m48`, 25M each). In the first hour after genesis (§7, T0), each tranche key locks its whole balance into a native vesting schedule for itself ([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)), so the chain, not custody, enforces the agreed schedule (12-month cliff, then 36 monthly unlocks, fully vested at month 48). Until those six transactions are in, the tranches are custody-held as before.

Let `S` be the genesis block's timestamp (unix seconds) and `M = 2629746` (`VESTING_MONTH_SECS`). Each tranche gets 12 monthly steps, and together they make one continuous 36-step schedule:

| Tranche account | First unlock | Steps | Last unlock |
|-----------------|--------------|------:|-------------|
| `team_*_vest_m24` | `S + 13·M` (month 13) | 12 | month 24 |
| `team_*_vest_m36` | `S + 25·M` (month 25) | 12 | month 36 |
| `team_*_vest_m48` | `S + 37·M` (month 37) | 12 | month 48 |

Steps:

1. From the treasury, send each of the six tranche accounts **0.1 BOING** for fees, so the full 25,000,000 can be locked (one batch from the treasury is fine).
2. Each owner, from each of their three tranche keys: `boing vesting create --to <that tranche account> --amount 25000000 --first-unlock <S + n·M> --steps 12` with `BOING_CHAIN_ID=6914` (use `--dry-run` first and check the printed terms). The beneficiary is the tranche account itself, so the same key claims later with `boing vesting claim <id>`.
3. Check each schedule with `boing vesting show <id>` (or `boing_getVestingSchedule`): amount 25,000,000, 12 steps, the first unlock above, `claimed` 0. Each tranche account's balance is then only what is left of the 0.1 BOING fee top-up.
4. Publish the six schedule ids and tx ids in the launch post and in `docs/BOING-INITIAL-TOKENOMICS.md`.

Once a schedule exists nobody can cancel or speed it up, so check the first-unlock times before sending.

**Ceremony steps (both custodians present, about 2 hours):**

1. Build the tool on a connected machine from the release-candidate commit: `cargo build --release -p boing-node --example mainnet_ceremony_keygen`, and copy `target/release/examples/mainnet_ceremony_keygen` to a USB stick.
2. Take the offline machine (a spare laptop booted from a fresh Linux live USB, Wi-Fi off, never connected again). Run `mainnet_ceremony_keygen /media/usb/ceremony`.
3. It writes one secret file per label to `secrets/` (mode 600), a filled `genesis.mainnet-6914.json` (public keys only), and `PUBLIC-KEYS.txt`. Both custodians read the public keys aloud against the printed sheet and sign it.
4. Back up each secret twice: an encrypted USB (e.g. `age` with a passphrase each custodian knows half of, or VeraCrypt) and paper in a sealed envelope. Store the two copies in different places. The team tranche keys go to their owners only.
5. Copy only `genesis.mainnet-6914.json` and `PUBLIC-KEYS.txt` off the machine, then wipe the live USB.
6. The validator secret goes into Fly as `BOING_VALIDATOR_KEY` on launch day, typed from the backup, never pasted into chat or git.

Then:

1. Replace `crates/boing-node/config/genesis.mainnet-6914.json` with the generated file (it has no `CEREMONY:` values left).
2. `cargo test -p boing-node --lib mainnet_genesis` and `cargo test -p boing-node --test mainnet_beta_genesis`. The node also refuses to start if any placeholder is left, the total is not exactly 1B, an account repeats, or the validator holds an allocation.
3. Rehearse on a private machine: `BOING_CHAIN_ID=6914 BOING_MAINNET_GENESIS_FILE=… boing-node …` with throwaway keys. Check the startup log line `Mainnet beta: genesis file blake3=0x…`.
4. Merge, tag the release (`mainnet-beta-v0.1.0`), and publish the genesis file's BLAKE3 hash from the startup log in the launch post.

## 3. Freeze window

Seven days before genesis, freeze economics, consensus parameters, the genesis file and the QA registry. Allowed during the freeze: Critical/High security fixes, testnet-only ops, docs, CI. Full allow/deny list: Project store `docs/mainnet-freeze-window.md`. Thaw approver: Nico; backup: Nico's partner.

## 4. Infrastructure

> **Superseded (2026-12-06):** this table and the deploy order describe the former Fly.io plan. Mainnet will not run on Fly; the replacement hosting plan is not written yet.

| Piece | Config | Notes |
|-------|--------|-------|
| Validator | `fly.mainnet-1.toml` (`boing-mainnet-1`) | Secrets: `BOING_VALIDATOR_KEY`, `BOING_OPERATOR_RPC_TOKEN`, `BOING_ORIGIN_GATE_TOKEN`, `BOING_SYNC_TRUSTED_PEERS` (standby peer id) |
| Hot standby | `fly.mainnet-standby.toml` (`boing-mainnet-standby`) | `BOING_VALIDATOR=0`, no validator key. `BOING_SYNC_TRUSTED_PEERS` = validator peer id |
| Public RPC | `workers/public-rpc-gateway` `--env mainnet` → `https://rpc.boing.network/` | Same origin-gate secret as the Fly apps. Lock `*.fly.dev` with the origin gate as on testnet ([FLY-IO.md](FLY-IO.md)) |
| Probe | `.github/workflows/mainnet-beta-probe.yml` | Set repo variables `MAINNET_RPC_URL`, `MAINNET_PROBE_MIN_PEERS=1`, then `MAINNET_PROBE_MIN_HEIGHT` after launch |
| Canary | `.github/workflows/mainnet-beta-canary.yml` | Repo secret `MAINNET_CANARY_SECRET_HEX` (a dedicated, lightly funded key; §5) |
| Block archive | `.github/workflows/mainnet-block-archive.yml` | Repo variable `MAINNET_ARCHIVE_RPC_URL` = the standby's `https://boing-mainnet-standby.fly.dev/`, secret `MAINNET_ORIGIN_GATE_TOKEN` (§6) |

Order: create both Fly apps and volumes → set secrets → deploy the standby first so its peer id is known → put it in the validator's `BOING_SYNC_TRUSTED_PEERS` → deploy the validator → put the validator's peer id in the standby's list and restart it → deploy the gateway → add the DNS record → set `NEXT_PUBLIC_MAINNET_RPC` (Observer), the Express mainnet RPC and `/api/networks` only after the first block.

The Worker shares the Free plan's daily request budget with testnet. If the probe starts failing with a non-JSON response, it is the 1027 cliff. Moving to Workers Paid is Nico's call.

## 5. Monitoring and on-call

- **Alert:** the probe runs every 10 minutes. A failed run emails the GitHub account that last edited the workflow schedule. It checks gateway health, `boing_health` (ok, chain 6914, the standby connected), rail drift (slashing, bridge and governance must be off; Blake3 must be on from 0), and that the height never drops below the launch value.
- **Canary transaction:** blocks are produced only when there are transactions, so the probe cannot tell a quiet chain from a stalled one. `.github/workflows/mainnet-beta-canary.yml` sends one self-transfer of 1 base unit every 6 hours from a dedicated canary account and fails if it does not land within 2 minutes. Setup: generate a fresh key (`npm run generate-testnet-operator-key` works for any chain), fund its account from the treasury with about 1 BOING (enough for years of canary fees), and store the secret as the repository secret `MAINNET_CANARY_SECRET_HEX`. The run warns when the balance covers fewer than about 30 days. The canary key holds nothing else, so losing it costs only its float. Until it is set up, the on-call person sends one small self-transfer each morning in week 1 and checks it lands.
- **On-call (two-person team):** week 1, Nico is primary and the partner is backup; they swap each week after that. Split the day by waking hours so one of you is always reachable, and post the handover in the incident channel. Both turn on GitHub Actions failure emails for this repo (watch → custom → Actions), because a scheduled workflow's failure mail only goes to whoever last edited it. Response targets: Critical (chain halted, funds at risk) acknowledge in 30 min and halt first if in doubt; High in 4 h; anything else next working day.
- **Incident channel:** a private Discord channel `#mainnet-incidents` with both of you, opened the day before genesis (template: Project store `docs/mainnet-oncall-week1.md`). Severity levels and the first hour follow [RUNBOOK.md](RUNBOOK.md) §5–6 and §8.

## 6. Halt, resume, upgrade, standby cutover

**Who can halt:** Nico, and Nico's partner as backup halt owner. Either can halt alone; no second approval. Both need Fly deploy access to `boing-mainnet-1` and `boing-mainnet-standby`, and Cloudflare access to the gateway.

**Halt** (there is no in-protocol pause): `fly machine list -a boing-mainnet-1`, then `fly machine stop <id> -a boing-mainnet-1`. Blocks stop and state freezes. Post in the incident channel and on the site: add an entry to `website/src/data/status-incidents.json` (instructions in the file) and push to main. While it is open, a banner shows on every page and the incident leads [boing.network/status](https://boing.network/status). Say what is affected, that funds are not moved, and the next update time. Add an update to the entry each time you post one, and set it to `resolved` with the all-clear.

**Resume:** `fly machine start <id> -a boing-mainnet-1`, confirm with `boing_health` that the height continues from where it stopped, post the all-clear (and mark the status entry `resolved`).

**Upgrade:** new binary, new behaviour behind an activation height above the tip (the existing pattern). Pin the minimum Express, SDK and Observer versions before the height. Under the beta rails, consensus-gate env overrides are refused, so a gate change is always a release.

**Cutover to the standby** (validator host lost):

1. Make sure `boing-mainnet-1` is stopped and cannot restart (`fly machine stop <id>`, and `fly secrets unset BOING_VALIDATOR_KEY -a boing-mainnet-1` if the host is reachable). Two nodes with the validator key is equivocation.
2. Check the standby's height equals the last height the validator produced.
3. On the standby: `fly secrets set BOING_VALIDATOR_KEY=… -a boing-mainnet-standby`, set `BOING_VALIDATOR=1`, redeploy.
4. Point the gateway's `RPC_BACKENDS` at the standby first. Build a new standby before doing anything else.

**Backups (three copies of the chain):**

1. **The hot standby** holds a full, live copy and is the first thing to fail over to (above).
2. **Fly volume snapshots.** Fly takes a daily snapshot of each volume and keeps it for 5 days by default. Check they exist with `fly volumes list -a boing-mainnet-standby`, then `fly volumes snapshots list <volume id>`. Snapshot storage counts toward Fly's usage, so check the first invoice and keep the default retention unless it is free. Take an extra one by hand before any upgrade: `fly volumes snapshots create <volume id>`.
3. **Nightly block archive.** `.github/workflows/mainnet-block-archive.yml` dumps every block from the standby's origin (so it does not spend the Workers request budget), checks that the heights have no gaps, that every parent hash links up and that the tip matches the public RPC, and keeps the gzipped JSON Lines file as a 30-day workflow artifact. Download the newest one from the workflow's run page. The state can be rebuilt by replaying these blocks. When the file gets big (hundreds of MB), move the copy to Cloudflare R2's free 10 GB instead.

Never restore the validator's `/data/bft_*` or vote files onto a different machine while the old one can still run: two nodes signing with the validator key is equivocation (same rule as the cutover).

**Restore drill (do once before launch, on testnet, then once a quarter):**

1. Pick the newest snapshot of the testnet node's volume: `fly volumes snapshots list <volume id> -a boing-testnet-1`.
2. Create a new volume from it in a scratch app: `fly volumes create restore_drill --snapshot-id <snapshot id> -a <scratch app> -r iad`.
3. Start a non-validator node on that volume (`BOING_VALIDATOR=0`, the standby config pointed at testnet) and check that `boing_health` reports the snapshot's height, then that it syncs to the live tip.
4. Run the block archive against the testnet origin (`ARCHIVE_RPC_URL=https://boing-testnet-1.fly.dev/ ARCHIVE_ORIGIN_GATE_TOKEN=… node scripts/mainnet-block-archive/archive.mjs`), and check the archive replays: `BOING_REPLAY_FULL_CHAIN=mainnet-blocks.jsonl cargo test -p boing-node --test testnet_replay replay_full_live_chain_to_the_tip`.
5. Destroy the scratch app and volume, and note the date and how long each step took in the incident channel.

## 7. Launch day sequence

**Update 2026-12-14 (Nico):** the mid-January launch is **postponed**, with no new date, while the security fixes from the December audits settle. The key ceremony is held closer to the new launch. Public pages say "postponed, no date set".

**Update 2026-12-03 (Nico):** genesis moves to **mid-January 2027** instead of Dec 14. No exact day is set; public docs say "mid-January 2027" and that the testnet may be reset.

**Original proposed calendar (2026):** PRs merged and bounty amounts signed off by Wed Dec 2 → key ceremony Thu Dec 3 → genesis PR merged, `mainnet-beta-v0.1.0` tagged, infra deployed and stopped at height 0, bounty page live Fri Dec 4 → **freeze Mon Dec 7** → **genesis Mon Dec 14, morning** → week-1 on-call Dec 14–20, finished before the holidays. If the ceremony slips past Dec 7, move genesis to Tue Jan 12, 2027 rather than launching over the holidays with two people on call.

| When | Step |
|------|------|
| T−14d | Key ceremony; genesis finalized and merged; release tagged |
| T−7d | Freeze starts; bounty page and private intake live; on-call named |
| T−1d | Infra deployed and stopped at height 0; probe dry-run; launch post drafted with the genesis hash, the rails, the caps and the disclosures in §9 |
| T0 | Start the validator; first transaction from the treasury (fee top-up of the six team tranche accounts); the six team vesting locks (§2); probe variables set; Express / Observer / `/api/networks` switched on; repo variable `PUBLIC_MAINNET_RPC_URL` set and the website redeployed so the mainnet panel on /status goes live; canary and archive secrets set (§4) |
| T+1h (before the announcement) | Confirm all six team vesting schedules with `boing vesting show`; put their ids in the launch post |
| T+1h | Check probe, peers and the first blocks; post the launch announcement |
| T+1w | Review incidents, then decide whether to raise any cap |

## 8. Turning the DEX on later

When a second asset exists and the bounty has run clean for a few weeks:

1. Run `cargo run -p boing-execution --example native_dex_v2_deploy -- <treasury account id>` for the bytecodes, salts and ids. From the treasury key, deploy the **v2 pool factory** built for the treasury key (`native_dex_pool_factory_v2_bytecode_for(treasury)`, CREATE2 salt `NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT`), then the **v2 directory** built for that factory's address (`native_dex_directory_v2_bytecode(factory)`, salt `NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT`). Publish both ids. Do not deploy the no-argument `native_dex_pool_factory_v2_bytecode()`: it bakes in the keyless `PROTOCOL_TREASURY` (the gas-fee sink, not the genesis `treasury` key), so no transaction can ever call its `create_pool`. The tool refuses that creator. The whole sequence runs against the mainnet rails in `cargo test -p boing-node --test mainnet_beta_dex_v2`.
2. For each canonical pair, one batch: approve the predicted pool (`native_dex_v2_pool_address(factory, a, b)`) on both tokens, `create_pool(a, b, directory)` (selector `0xC1`), then the pool's `add_liquidity`. The factory sets the tokens, pins 30 bps, hands the fee admin to the keyless `0x4e4f46454541444d494e…01` and registers the pair. Only the treasury key can call `create_pool` (the factory bakes in its account id), because the pair salt and directory key are an XOR of the two tokens and other pairs could collide with them. Always pass the canonical directory.
3. Set Finance's `REACT_APP_BOING_NATIVE_POOL_FACTORY_V2`, `REACT_APP_BOING_NATIVE_DEX_DIRECTORY_V2` and `REACT_APP_BOING_NATIVE_POOL_FACTORY_V2_CREATOR` (the treasury account), and `REACT_APP_MAINNET_BETA_CAPS_JSON` for exactly those tokens, and publish the caps. Finance then tells every other account that new pools are created by the team instead of letting them sign a batch that can only fail.

## 9. Disclosures for the launch post

- No external audit yet; an internal review and a bug bounty instead. Limits apply and are published.
- One validator run by the team. It earns block emission (newly minted, not team tokens) and is never paid from the staking reward pool.
- Block rewards are paid per block, and blocks are produced only when there are transactions. Year-1 issuance is therefore below the 8% headline until activity fills blocks.
- Transfer ACL privacy is best-effort (M9): it is not part of the state commitment.
- A 1% operations account (10M BOING, carved from the treasury) is held by Nico and spendable from launch for operating costs. It is not vested; every spend is listed publicly in `docs/OPERATIONS-SPEND.md`.
- Team tokens are locked on chain with native vesting right after genesis (section 2): 12-month cliff, then 36 monthly unlocks. List the six schedule ids so anyone can check them. Between genesis and those six transactions (under an hour) the tranches were custody-held.

## 10. Bug bounty

- **Intake:** GitHub Security Advisories on `Boing-Network/boing.network` (private). Publish 90 days after the report, or earlier once the fix ships and the reporter agrees. A finding discovered on testnet can qualify if the same flaw affects an in-scope component used by mainnet beta. Issues confined to testnet are excluded.
- **Paid from:** the `community_bug_bounty` genesis account (3%). Pay only on valid, reproducible reports.
- **Mainnet beta genesis pays awards approved before launch.** They are listed under `bounty_awards` in `crates/boing-node/config/genesis.mainnet-6914.json`, carved out of the 3% (the `community_bug_bounty` allocation is reduced by the same total). At height 0 the node credits each Medium / Low award to the recipient and writes each High / Critical award as a 36-step vesting schedule (`creator` = `community_bug_bounty`, ids from 1). No key signs anything and nothing runs after launch. A recipient still written `PENDING:<who>` blocks launch like a `CEREMONY:` placeholder: before the release that launches mainnet, either fill in the account the reporter gave or move that award back into the `community_bug_bounty` allocation and pay it by hand later. After launch, update each ledger row with "genesis" as the payment and the schedule id.
- **Scope and tiers:** the table in the internal security review (Critical: consensus safety, VM non-determinism, v12 pool theft, signature bypass; High: single-peer liveness halts, honest-validator slashing; Medium: RPC/mempool DoS above limits, fee extraction, indexer spoofing). Out of scope: already-listed findings, v1–v11 pools, testnet-only issues, third-party sites.
- **Amounts per tier (approved by Nico 2026-11-30):** Critical up to **500,000 BOING**, High up to **100,000 BOING**, Medium up to **20,000 BOING**, Low or informational up to **2,000 BOING**. Pre-launch awards use the genesis allocation described above. After launch, rewards come from `community_bug_bounty` once the fix ships. Total awarded per quarter is capped at **3,000,000 BOING** (10% of the pot) unless Nico approves more. BOING has no market price at launch, so the bounty page quotes BOING, not dollars.
- **Vesting of large awards:** **Critical and High** awards vest in **36 equal monthly steps**, the first on the award date (no cliff), using native vesting ([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)). Once the fix ships and the award is final, the `community_bug_bounty` key sends one `VestingCreate` for the full award: `beneficiary` = the reporter's account, `first_unlock_time` = award date, `period_secs` = `VESTING_MONTH_SECS`, `period_count` = 36 (CLI: `boing vesting create --to <account> --amount <BOING> --first-unlock <YYYY-MM-DD> --steps 36`). The schedule cannot be cancelled, so create it only when the award is final. The reporter claims unlocked BOING with `VestingClaim` (`boing vesting claim <id>`). Record the award and its schedule id in the public ledger (`docs/BUG-BOUNTY-AWARDS.md`). After launch, pay Medium and Low awards in full by transfer when the fix ships and record the transaction ID.
- **Bounty page wording:** "Critical and High vesting schedules are created at mainnet beta launch for pre-launch awards and on the award date thereafter. One 36th unlocks on the award date and one more each month after that. Once the schedule exists, nobody can cancel or change it, including us. For awards approved before mainnet beta launches, we credit Medium and Low rewards in full at launch (genesis). For awards approved after launch, we pay these rewards in full when the fix ships. Rewards are paid in BOING."
