# Boing Network — Features timeline

> 👋 **Everyday users:** what works on public testnet today, what’s still gated, and what’s deferred.  
> 🛠️ **Developers / operators:** factual “when implemented” markers from **git tags**, **activation heights**, and **docs** — not guessed calendar months.

**Status vocabulary**

| Status | Meaning |
|--------|---------|
| **testnet live** | Usable on public chain **6913** at the snapshot tip (or crossed height). |
| **gated** | Code shipped; waiting on a **height** or **env** activation. |
| **deferred** | Explicitly out of scope / not wired / roadmap only. |

**Do not invent history.** Where evidence is thin, rows say **uncertain** or **approximate**. Prefer heights + release tags over month guesses.

Related: [BOING-NETWORK-FEATURES-OVERVIEW.md](BOING-NETWORK-FEATURES-OVERVIEW.md) (every feature in one place), [BOING-NETWORK-WHITEPAPER.md](BOING-NETWORK-WHITEPAPER.md) (protocol + product whitepaper), [BOING-NETWORK-ESSENTIALS.md](BOING-NETWORK-ESSENTIALS.md) (plain overview), [BOING-NETWORK-TECHNICAL-ESSENTIALS.md](BOING-NETWORK-TECHNICAL-ESSENTIALS.md) (technical companion), [BUILD-ROADMAP.md](BUILD-ROADMAP.md) (plan), [NEXT-STEPS-FUTURE-WORK.md](NEXT-STEPS-FUTURE-WORK.md) (backlog).

---

## Current testnet snapshot

*Probed `https://testnet-rpc.boing.network/` on **2026-12-06** (`boing_getSyncState` / `boing_getNetworkInfo` / `boing_getValidators`). Tip moves — re-check live fields before quoting numbers.*

| Fact | Value |
|------|--------|
| Public RPC | `https://testnet-rpc.boing.network/` (since **2026-12-05**: Cloudflare → RPC gateway on our own server → the hosted node; formerly Worker → Fly `boing-testnet-1`) |
| Chain | **6913** / Boing Testnet |
| Tip (probe) | **174963** |
| Validators | 1 active anchor (open mode, quorum 1); open registration live (100 BOING bond), 6 registered open validators all jailed at probe |
| Consensus | `single_round_quorum_commit` at probe; consensus v2 unscheduled on testnet (the 210,000 switch stalled the chain; see `CONSENSUS-V2-TESTNET-ACTIVATION.md`) |
| Bootnode | `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` (since **2026-12-06**; Fly `/ip4/169.155.48.188/tcp/4001` retired **2026-12-04**) |
| `boing-testnet-2` | **Retired 2026-10-24** |
| Recommended SDK | **`@boing-network/boing-sdk@^0.7.0`** (latest on npm; matches `client_hints.recommended_sdk` since 2026-12-06) |
| Recommended wallet | Boing Express **0.1.27** per `client_hints` (min advisory **0.1.18**) |
| Latest node tag | `testnet-v0.1.37` (**2026-12-14**; **required** before block **260,000**; consensus v2 at **280,000**; multisig and the Base bridge at **300,000**; `testnet-v0.1.35` superseded) |
| DEX discovery | `boing_listDexPools`, `boing_listDexTokens`, `boing_getDexToken` |
| Canonical CP pool | Published in `end_user` (ops freeze **2026-05-21**; verified live **2026-12-06**) — prefer live `end_user` |

### Activation heights (testnet 6913)

| Height | Feature | Status (2026-12-12) |
|-------:|---------|--------------------|
| 400 | Open validator set (ops env) | testnet live when set |
| 640 | `.boing` name registry (ops env) | testnet live when set |
| 1000 | Height-1000 protocol rules | crossed (`testnet-v0.1.16+`) |
| 1050 | 18-decimal native BOING | crossed (`testnet-v0.1.17`) |
| 1150 | Native value on contract calls + related opcodes | crossed (`testnet-v0.1.18`) |
| 1188 | Micro fees (`execution_gas_fee_bps=100`) | crossed (`testnet-v0.1.19+` preset) |
| 1200 | Media blob Put/Announce admission | live |
| 1306 | PHASE7 **256 MiB** consensus cap | live |
| 1317 | Phase 34 HTTP ACL private-by-default | **Live:** node env `BOING_BLOB_ACL_ACTIVATION_HEIGHT=1317`; exposed on `boing_getMediaBlobParams.aclActivationHeight` / `aclActiveAtTip` |
| **1500** | Storage-tree v2 + account-tree v3 + VM hardening | **crossed** (2026-10-30; tags `testnet-v0.1.20` / `0.1.21`) |
| **1600** | Equivocation slash + strict JUMPI / NATIVE_TRANSFER reporting | **crossed** |
| **1700** | Canonical on-chain QA policy (+ public Unsure pool semantics in `0.1.24`) | **crossed** |
| **177,700** | Native vesting (`VestingCreate` / `VestingClaim`) | crossed (`testnet-v0.1.28`) |
| **225,000** | Anchor rotation: the keyless bootstrap anchor `0x0101…01` is replaced by the keyed anchor `0x55bc…cce4` ([TESTNET-ANCHOR-ROTATION.md](TESTNET-ANCHOR-ROTATION.md)) | **crossed** 2026-12-13 (`testnet-v0.1.34`) |
| ~~210,000~~ | Consensus v2 (locked two-phase BFT, commit certificates) | unscheduled 2026-12-12 (stalled at 209,999: keyless anchor); legacy consensus continues |
| 280,000 | Consensus v2 (locked two-phase BFT, commit certificates) | scheduled in `testnet-v0.1.37` (2026-12-14); the anchor has a key since the 225,000 rotation |
| **260,000** | Up-front VM gas + Blake3 opcode `0x20` / fungible v3 + `blobs_root` header + tx 33 refused in execution ([TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)) | scheduled (`testnet-v0.1.32`; run `testnet-v0.1.37`) |
| 228,000 (testnet-v0.1.35+) | Tx 33 (BLS aggregate appeal resolve) fails in execution (audit H1; was 260,000) | pinned in the testnet preset; honest blocks never carry tx 33 (the mempool refuses it), so nodes that upgrade later only miss the protection, they do not fork |
| 300,000 (testnet-v0.1.36) | Native multisig (approvals commit to the action hash) and the Base bridge (tx 41/42/50: claim quorum = consensus validator set, registered attestor keys, per-claim and per-day claim caps). Was 260,000 in v0.1.35 | pinned in the testnet preset; **every node must run v0.1.37 before 260,000** |
| 340,000 (testnet-v0.1.38) | Strict tx nonces: a block is invalid unless every tx carries its sender's next nonce (contiguous per sender) and the sender exists; mainnet from genesis | pinned in the testnet preset; **every node must run v0.1.38 before 340,000** |
| unset | QA v2 (validator-only reviewers, 10-epoch wait); liveness slashing on v2 (5 missed views: 1% + 1,000-block jail; leaders always propose); governance consensus txs 37–39 (33.34% turnout floor, 3-day voting period, gas per account counted) | **gated off**; gap fixes merged 2026-12-12, heights not chosen |
| never (for now) | BLS committee flip (tx 33 refused by nodes, and in execution from 260,000, until an on-chain BLS key registry exists) | **gated off** |

---

## 1. Protocol / VM

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Sparse Merkle state; code/storage in account leaf | testnet live | [TECHNICAL-SPECIFICATION.md](TECHNICAL-SPECIFICATION.md); NEXT-STEPS “Done” | high |
| Storage-tree v2 (256-bit key routing) | testnet live | H=**1500**; [STORAGE-TREE-V2-ACTIVATION.md](STORAGE-TREE-V2-ACTIVATION.md); `testnet-v0.1.21` **2026-10-30** | high |
| Account-tree v3 (256-bit account routing) | testnet live | H=**1500**; [ACCOUNT-TREE-V3-ACTIVATION.md](ACCOUNT-TREE-V3-ACTIVATION.md) | high |
| VM hardening (init-code QA, mem gas, stack 1024) | testnet live | H=**1500**; live `vm_hardening_activation_height` | high |
| Strict JUMPI + oversized NATIVE_TRANSFER reporting | testnet live | H=**1600** (crossed); live `vm_jump_strict_activation_height` | high |
| Native 18-decimal denomination | testnet live | H=**1050**; `testnet-v0.1.17` **2026-10-17**; [NATIVE-DENOMINATION.md](NATIVE-DENOMINATION.md) | high |
| Native value calls + opcodes `0x31`/`0x34`/`0x47`/`0xf2` | testnet live | H=**1150**; `testnet-v0.1.18`; [NATIVE-VALUE-AND-WBOING.md](NATIVE-VALUE-AND-WBOING.md) | high |
| wBOING + custody pools | testnet live | with native value era | high |
| Micro fee market + optional priority tips | testnet live | H=**1188**; [OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md) | high |
| Blake3 VM opcode `0x20` + hashed-key templates (fungible v5 etc.; fungible v3 retired, see [HASHED-STORAGE-KEY-TEMPLATES.md](HASHED-STORAGE-KEY-TEMPLATES.md)) | scheduled (testnet **260,000**) | testnet preset pins **260,000** ([TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)); env `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT` overrides; PR #157 **2026-10-31** | high |
| Pool v11 first-mint √(A·B) | shipped | new CREATE2 only; no height gate; PR #154 | high |
| Pool v12 (100 bps fee cap), v2 pool factory + factory-only directory, reference fungible v4 (strict) | shipped | PR #202 (merged 2026-11); new templates only; mainnet beta genesis registry allows only v12; security review 2026-11 M2, H4, M3 | high |
| Reference multi-token v1 (shared item types, ERC-1155-style) | shipped (template; no protocol change) | **2026-11-09**; [BOING-REFERENCE-MULTI-TOKEN.md](BOING-REFERENCE-MULTI-TOKEN.md); SDK 0.5.41 (published 2026-11-09); `boing items` CLI | high |
| L1 media blobs Phases 1–33 | testnet live | admission H=**1200**; [BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md) | high |
| PHASE7 256 MiB consensus cap | testnet live | H=**1306** | high |
| Phase 34 Grant/Revoke blob download ACL | code live; private-by-default **uncertain** | SDK `boing-sdk/v0.5.38` **2026-10-25**; [HANDOFF_BLOB_DOWNLOAD_ACL.md](HANDOFF_BLOB_DOWNLOAD_ACL.md); verify ACL activation on RPC | medium |
| Phase 34.1 download-proof nonce consume | **partial** (process-local single-use cache) | [HANDOFF_BLOB_DOWNLOAD_ACL.md](HANDOFF_BLOB_DOWNLOAD_ACL.md); capability tickets / epoch bind still deferred | high |
| ReservedRealV1 DAS verify (IPA/KZG/SNARK) | deferred / NotWired | media Phase 33 notes | high |
| BLS committee flip (tx 32→33 multi-pin) | gated | env unset; mempool refuses tx 33 until resolver BLS keys are bound on chain ([PENDING-FEATURE-GAPS.md](PENDING-FEATURE-GAPS.md)) | high |
| Name registry `.boing` | testnet live | H=**640** when ops set env | high |
| Height-1000 protocol rules | crossed | `testnet-v0.1.16+` | high |

---

## 2. Consensus / governance

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Single-round quorum-commit multi-validator MVP (HotStuff-style) | testnet live (ops often single-validator) | NEXT-STEPS; RUNBOOK multi-validator section | high |
| Stake-derived validator epochs + unbonding | opt-in done | RUNBOOK §8.1; NEXT-STEPS | high |
| Open validator registration | testnet live | H=**400** when set; [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md) | high |
| VRF leader election (ECVRF + gossip) | opt-in done | NEXT-STEPS | high |
| Equivocation slash (+ appeals) | testnet live (H=**1600** crossed); unbond bucket slashable | H=**1600**; ENVIRONMENT-VARIABLES | high |
| Stake-mode liveness slash | **shipped gated** (`ReportLiveness` #40; unset = never) | [LIVENESS-SLASH-ACTIVATION.md](LIVENESS-SLASH-ACTIVATION.md); H2 closed 2026-11-12 | high |
| Operator governance RPC (propose / vote / cooling / execute) | testnet live | node-local `governance.json`; RPC-API-SPEC | high |
| Stake-weighted quorum (`strict_quorum`) | shipped | PRs #153 / #149; [GOVERNANCE-CONSENSUS-TX-ACTIVATION.md](GOVERNANCE-CONSENSUS-TX-ACTIVATION.md) | high |
| Governance consensus txs 37–39 + StateStore registry | gated | wire shipped; admission off until height set; PR #156 **2026-10-31** | high |
| AdvanceExecution / Execute as consensus wire; BLS ballots | deferred | GOVERNANCE “Out of scope” | high |
| Mainnet governance / Blake3 activation | **deferred past genesis** (null until Nico height) | [BLAKE3-AND-GOVERNANCE-ACTIVATION.md](BLAKE3-AND-GOVERNANCE-ACTIVATION.md); M6 closed 2026-11-12 | high |
| Second hosted validator / HA | dual-proposer soak path (H10); **not BFT HA** until `n ≥ 4` | [SECOND-VALIDATOR-RUNBOOK.md](SECOND-VALIDATOR-RUNBOOK.md) | high |

---

## 3. QA

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Protocol QA Allow / Reject / Unsure + `boing_qaCheck` | testnet live | [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md), [QA-GATE-RULES.md](QA-GATE-RULES.md) | high |
| Live registry lists on public RPC | often empty / size cap only until policy applied | re-query `boing_getQaRegistry`; intended EN blocklist via apply script | medium (drifts) |
| Canonical on-chain QA policy | testnet live | H=**1700** (crossed); tags `testnet-v0.1.23` / `0.1.24` | high |
| Public QA pool for Unsure (review instead of reject) | testnet live | from **1700** with `testnet-v0.1.24` semantics | high |
| CREATE2 uses registry `max_bytecode_size` from canonical height | testnet live | with QA canonical gate (1700) | high |
| Governance of QA rule lists via time-lock | partial / roadmap | BUILD-ROADMAP Phase QA | medium |

---

## 4. RPC

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Core JSON-RPC + method catalog (doc-enforced) | testnet live | [RPC-API-SPEC.md](RPC-API-SPEC.md); `cargo test -p boing-node` coverage | high |
| `boing_getNetworkInfo` / `boing_health` activation fields | testnet live | live probe 2026-12-06 | high |
| `client_hints` recommended SDK / wallet | testnet defaults | node defaults 0.6.0 / 0.1.26; the live testnet node sets them via env `BOING_RECOMMENDED_SDK_VERSION` / `BOING_RECOMMENDED_WALLET_VERSION` (0.7.0 / 0.1.27 since 2026-12-06) | high |
| DEX discovery triple | testnet live | tag `testnet-v0.1.9` **2026-04-13** | high |
| `boing_getTokenMetadata` / `boing_listTokens` | testnet live | commits ~**2026-10-28** | high |
| Media blob RPC suite + `boing_getBlobAccess` | testnet live (with media activation) | RPC-API-SPEC; Phase 34 | high |
| Operator-token fail-closed for operator methods | shipped | ~2026-10-24+ security/ops commits | high |
| Public gateway 6 MiB JSON caps; slim blocks `include_code: false` | ops live | gateway + explorer practice | high |
| Transaction simulation tip+1 rules | live | `testnet-v0.1.18` era; RPC-API-SPEC | high |
| `/api/networks` public listing | website live | [NETWORKS-API.md](NETWORKS-API.md) | high |

---

## 5. Wallets (Express)

*Express has no git tags in this workspace; versions from `extension/manifest.json` + commits.*

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Boing Express **0.1.24** (clearer approve/swap intent) | testnet live / recommended | manifest + `client_hints`; docs PR #33 **2026-11-01** | high |
| PutBlob publish sessions (`boing_requestPutBlobSession`) | Express-side UX | not node RPC; Express docs ~0.1.22 | high |
| Chain-bound v2 signing + 18-decimal awareness | from **0.1.18** (min_wallet) | live `client_hints`; Express **2026-10-17** | high |
| Native value call UX | **0.1.19** | Express **2026-10-17** | high |
| Priority tip UX | **0.1.21** | Express **2026-10-21** | high |
| `.boing` names in popup | **0.1.13** | Express **2026-10-16** | high |
| BIP-39 / SLIP-0010 recovery | shipped | pre-0.1.24 history | medium (first version approximate) |
| Incentivized testnet UX | not running | Express 0.1.23 wording; BUILD-ROADMAP | high |

---

## 6. DEX / Finance

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Native CP AMM (swap / add / remove, 30 bps, Log2) | testnet live | NEXT-STEPS NAMM; [NATIVE-AMM-CALLDATA.md](NATIVE-AMM-CALLDATA.md) | high |
| Adjustable-fee / fee-on-input pool versions | shipped in VM templates | NEXT-STEPS | high |
| Native DEX factory (`register_pair`, Log3) | testnet live (when deployed/published) | [NATIVE-DEX-FACTORY.md](NATIVE-DEX-FACTORY.md); live `end_user` factory | high |
| Create-and-seed factory (CREATE2 + bind + register) | shipped (bytecode); deploy + publish AccountId for one-approval Finance create | [NATIVE-DEX-CREATE-AND-SEED.md](NATIVE-DEX-CREATE-AND-SEED.md) | high |
| Ledger / swap2 / multihop routers | in-repo + testnet when published | NATIVE-DEX-* docs; live end_user ids | high |
| L1 discovery RPCs | testnet live | since `testnet-v0.1.9` **2026-04-13** | high |
| Native-dex-indexer Worker + D1 directory | in-repo worker | [HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md](HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md) | high |
| Canonical testnet pool publish | testnet live | ops **2026-05-21**; Fly `end_user` verified **2026-11-01** | high |
| Finance Swap → default CP; Pools + Smart route | product live pattern | finance `native-dex.md` | high |
| SDK `@boing-network/boing-sdk@^0.5.41` | published | tag **2026-11-09** (multi-token helpers); CHANGELOG | high |
| Planet-scale DEX subgraph / OBS-1 history | deferred / partial | NEXT-STEPS indexer | high |

Capability overview: [BOING-NATIVE-DEX-CAPABILITY.md](BOING-NATIVE-DEX-CAPABILITY.md). Ops publish hub: [OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md](OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md).

---

## 7. Observer

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Explorer on public testnet RPC | live | default `https://testnet-rpc.boing.network/` | high |
| Same-origin `/api/rpc` proxy + 6 MiB caps | live | observer ops docs | high |
| Phase 34 blob download via `/api/blob/download` | shipped | wallet proof primary; HANDOFF ACL | high |
| Token naming from node + LP vault decode | shipped | observer commits **2026-10-28** | high |
| Readable tx summaries (approve/swap/transfer/LP) | shipped | **2026-10-28** | high |
| Storage-tree v2 status vs head on home | shipped | **2026-10-26** | high |
| Hosted durable observer (OBS-1) at product scale | deferred / partial | [OBSERVER-HOSTED-SERVICE.md](OBSERVER-HOSTED-SERVICE.md); NEXT-STEPS | high |
| Universal contract deploy indexer worker | in-repo stepping stone | HANDOFF_Universal_Contract_Deploy_Indexer | medium |

---

## 8. Ops / infra

| Feature | Status | When / evidence | Confidence |
|---------|--------|-----------------|------------|
| Hosted node on our own server (validator, faucet, RPC) | live | since **2026-12-05**; Fly `boing-testnet-1` stopped, kept for rollback ([FLY-IO.md](FLY-IO.md)) | high |
| Public testnet bootnode | live | dedicated non-validator bootnode at `bootnode.boing.network` since **2026-12-06** | high |
| `boing-testnet-2` retirement | done | **2026-10-24** | high |
| Public RPC gateway | live | `workers/public-rpc-gateway` code, run on our own server since **2026-12-05** (no Workers daily request cap); edge policy enforce since **2026-10-28** | high |
| Boing Bot Discord slash commands (`/passport`, `/leaderboard`, `/network`, `/link`) | live | #263, **2026-12-05** | high |
| Fresh-node genesis→tip sync presets | shipped | `testnet-v0.1.19` **2026-10-28** (micro 1188, blobs 1200, PHASE7 1306, …) | high |
| P2P signed-tx gossip + per-IP caps | done | NEXT-STEPS; RUNBOOK | high |
| Desktop Network Hub | latest tag `desktop-hub/v0.1.39` **2026-12-12** (runs node `testnet-v0.1.33`; checks for updates every few hours; the Validator app from `v0.1.33` adds one-click testnet node, dashboard, charts) (Windows installers not code-signed yet; SmartScreen warns) | tags; Authenticode still docs/readiness | high |
| DHT / WebRTC / incentivized relays | deferred | BUILD-ROADMAP unchecked | high |
| Light clients / bridges / cross-chain | deferred | BUILD-ROADMAP | high |
| Mainnet launch | deferred | BUILD-ROADMAP | high |
| Incentivized testnet program | not currently running | TESTNET Part 3 planning only | high |

Operator hub: [TESTNET-RPC-INFRA.md](TESTNET-RPC-INFRA.md). Day-to-day: [RUNBOOK.md](RUNBOOK.md).

---

## Release tags (selected)

| Date | Tag | Notable (from tag message / docs) |
|------|-----|-----------------------------------|
| 2026-11-01 | `testnet-v0.1.24` | Public QA pool semantics from block **1700** |
| 2026-12-06 | `testnet-v0.1.25` | `--chain-id` flag (loads the testnet preset without `BOING_CHAIN_ID`); same consensus rules |
| 2026-12-07 | `testnet-v0.1.26` | Pipelined catch-up sync (`BOING_SYNC_PIPELINE_MAX`, default 32); `boing_faucetValidatorGrant` RPC; same consensus rules |
| 2026-12-07 | `testnet-v0.1.27` | Fast multi-threaded startup load with progress lines; one node process per data dir (`LOCK`); refuses to start on inconsistent saved data; same consensus rules |
| 2026-12-14 | `testnet-v0.1.37` | **Consensus change:** QA pool votes reserve and pay for the deploy init work they can trigger under the up-front gas rule from **260,000** (v0.1.36 and older stop there); consensus v2 scheduled at **280,000** (refuses to start with `BOING_CONSENSUS_V2_FROM=off`); v2 fails closed when its safety state can't be saved or read; bounded VRF proof window. Required before **260,000** |
| 2026-12-14 | `testnet-v0.1.36` | **Superseded by v0.1.37.** **Consensus change:** native multisig (approvals commit to the action hash) and the hardened Base bridge (registered attestor keys, tx 50, claim caps) activate at block **300,000**. Includes everything in v0.1.35. Required before **260,000** |
| 2026-12-14 | `testnet-v0.1.35` | **Superseded by v0.1.36, do not run.** Tx 33 refused in execution from **228,000**; v5 fungible template deploys with an init payload (no lazy admin); catch-up sync accepts the proposer of any view. Pinned multisig and bridge at 260,000 |
| 2026-12-12 | `testnet-v0.1.34` | **Consensus change:** anchor rotation at block **225,000** to the keyed anchor `0x55bc…cce4` (open validator mode: consensus set, leader schedule, anchor-only quorum); `boing_getValidators.open.anchor_rotation` ([TESTNET-ANCHOR-ROTATION.md](TESTNET-ANCHOR-ROTATION.md)) |
| 2026-12-12 | `testnet-v0.1.33` | **Consensus change:** consensus v2 unscheduled on testnet (`BOING_TESTNET_CONSENSUS_V2_FROM = None`): the 210,000 switch stalled the chain at 209,999 because the only anchor has no signing key. Startup error for a keyless validator that counts toward v2 quorums ([CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md)) |
| 2026-12-12 | `testnet-v0.1.32` | **Consensus change:** block **260,000** turns on up-front VM gas reservation, Blake3 opcode `0x20` + fungible template v3, the `blobs_root` header field, and refuses tx 33 in execution ([TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)). Also ships gated (no height yet) gap fixes for multisig, QA v2, liveness slashing v2 and governance consensus txs. Required upgrade |
| 2026-12-11 | `testnet-v0.1.31` | **Consensus change:** consensus v2 (locked two-phase BFT with commit certificates, anchor-only quorum) activates at block **210,000** (`BOING_TESTNET_CONSENSUS_V2_FROM`); synced blocks need a certificate signed by the anchor. Required upgrade |
| 2026-12-10 | `testnet-v0.1.30` | Security fixes (GHSA-rvrw-jpg8-jgx7, GHSA-95j2-c2vw-3m83, GHSA-6fpx-vjfx-7h9j, GHSA-5rjf-qg28-h7rf): bounded BFT future-message buffer (validators only, 64 MiB cap), mempool byte limits and access-list cap, historical receipts loaded once per block, gateway oversize-memo key covers all params; same consensus rules, recommended upgrade |
| 2026-12-08 | `testnet-v0.1.29` | Security fixes (GHSA-hv5c-q788-hxqp, GHSA-xhjc-wwj3-r63g, GHSA-73r8-xw46-r75r, GHSA-mpxf-5383-2j7r): cheaper DEX discovery, declared gas limits must cover fixed gas and blocks are capped under the gossip frame, treasury-only v2 pool factory; same consensus rules, recommended upgrade |
| 2026-12-07 | `testnet-v0.1.28` | **Consensus change:** native vesting activates at block **177,700** (`BOING_TESTNET_VESTING_FROM`). Required upgrade |
| 2026-10-31 | `testnet-v0.1.23` | Canonical on-chain QA policy from **1700** |
| 2026-10-31 | `testnet-v0.1.22` | Jump-strict / equivocation gate era (**1600**) |
| 2026-10-30 | `testnet-v0.1.21` / `0.1.20` | Storage/account/VM hardening at **1500** |
| 2026-10-28 | `testnet-v0.1.19` | Fresh-node sync; micro **1188**, blobs **1200**, PHASE7 **1306** |
| 2026-10-25 | `boing-sdk/v0.5.38` | Phase 34 blob ACL |
| 2026-10-17 | `testnet-v0.1.18` … `0.1.16` | Native value **1150**, 18-dec **1050**, height-1000 rules |
| 2026-04-13 | `testnet-v0.1.9` | DEX discovery RPC |
| 2026-03-26 | `testnet-v0.1.0` | Early public testnet node line |

Full tag list: `git tag --list 'testnet-*' 'boing-sdk/*' 'desktop-hub/*'`.

---

## Explicitly not yet / deferred

- Env-gated forever until set: Blake3 opcode, governance consensus txs 37–39, BLS committee flip, mainnet tree activations.
- Phase 34.1 capability tickets; real ReservedRealV1 DAS verification; practical non-inline multi-hundred-MiB Put plane.
- OBS-1 durable explorer at planet scale; DHT/WebRTC; bridges; light clients; mainnet.
- Incentivized testnet rewards program (not running).
- Many vision items in [DEVELOPMENT-AND-ENHANCEMENTS.md](DEVELOPMENT-AND-ENHANCEMENTS.md) / BUILD-ROADMAP unchecked rows — **not** claimed shipped here.

---

*Boing Network — Quality, enforced by the protocol.*
*Last factual refresh: 2026-12-12.*
