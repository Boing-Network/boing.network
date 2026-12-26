# Boing Network — Features Overview

> 👋 **Everyone:** one place that lists everything Boing Network offers today: the chain, the apps, the programs, and the tools.
> 🛠️ **Developers / operators:** every feature that switches on at a block height lists the **exact height and network**. Section 2 has the full table.

**As of:** 2026-12-21 (node release `testnet-v0.1.38`, required before testnet block 340,000). Status words used below:

| Status | Meaning |
|--------|---------|
| **Live** | Usable on the public testnet (chain **6913**) today. |
| **Scheduled** | Shipped in a release; switches on at a block height the chain has not reached yet. |
| **Off** | Code shipped, but no network has an activation height for it yet. |
| **Planned** | Roadmap only, or waiting on mainnet beta. |

Mainnet (chain **6914**) has not launched. The mainnet beta is postponed with no date set, and will start with one validator. Where this document says "mainnet", it describes the rules pinned in the code for that launch.

Related: [FEATURES.md](FEATURES.md) (timeline with release tags), [BOING-NETWORK-ESSENTIALS.md](BOING-NETWORK-ESSENTIALS.md), [BOING-NODE-OPERATOR-MANUAL.md](BOING-NODE-OPERATOR-MANUAL.md), [RPC-API-SPEC.md](RPC-API-SPEC.md).

---

## 1. Boing at a glance

| | Public testnet | Mainnet (beta, not launched) |
|---|---|---|
| Chain id | **6913** (Boing Testnet) | **6914** |
| Native coin | BOING, 18 decimals | BOING, 18 decimals from genesis |
| Block time target | 2 s (blocks are produced when there are transactions) | 2 s |
| Consensus | Single-round quorum commit until block 280,000, then consensus v2 (`testnet-v0.1.37`) | Locked two-phase BFT from genesis, one validator in the beta |
| Validators | 1 anchor + open registration (100 BOING bond, up to 20 open validators) | Exactly one validator (the genesis validator) in the beta |
| Public RPC | `https://testnet-rpc.boing.network/` | Not published until the first mainnet block |
| Explorer | [boing.observer](https://boing.observer) | — |
| Wallet | [Boing Express](https://boing.express) (browser extension) | — |
| DEX | [boing.finance](https://boing.finance) | Off at launch (no canonical pair on day 0) |
| Faucet | [boing.network/faucet](https://boing.network/faucet), 20 BOING per claim, once a day | None |

The protocol's promise is **quality, enforced by the protocol**: every contract deploy passes an on-chain QA gate before it lands, and the rules the chain runs on are set by activation heights that every node agrees on.

---

## 2. Every block activation height

A node switches a rule on at the first block at or above its activation height. Heights below are the values pinned in the node code (`crates/boing-node/src/network_preset.rs` for the testnet, `crates/boing-node/src/mainnet_genesis.rs` for mainnet) unless the row says the height comes from the node's settings. Once the chain passes a consensus height it can never be moved.

### 2.1 Public testnet (chain 6913)

| Height | Feature | Release | Status (2026-12-12) |
|-------:|---------|---------|---------------------|
| **27** | Fees go 100% to the protocol treasury (blocks 1–26 used the old 70/20/10 proposer/treasury/burn split) | early testnet | Passed |
| **400** | Open validator set: anyone can register a validator with a 100 BOING bond (node setting `BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400`) | early testnet | Passed |
| **640** | `.boing` name registry (node setting `BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640`) | early testnet | Passed |
| **900** | Security fixes v2: chain-bound (v2) transaction signatures required; failed transactions pay the failed-tx fee | early testnet | Passed |
| **920** | Security fixes v3: blocks carry transaction signatures and importers verify them; chain-bound validator registration proof | early testnet | Passed |
| **1,000** | Security fixes v4 (2026-10-17 review): sender-keyed name commitments, parallel-batch fee safety, open-validator registry cap, jailed validators cannot exit early | `testnet-v0.1.16` | Passed |
| **1,050** | 18-decimal native BOING: every balance, stake and bond multiplied by 10^18 once | `testnet-v0.1.17` | Passed |
| **1,150** | Native value on contract calls (`ContractCallWithValue`, batch value steps) and VM opcodes `CALLVALUE`, `SELFBALANCE`, `BALANCE`, `NATIVE_TRANSFER` | `testnet-v0.1.18` | Passed |
| **1,188** | Micro fees: execution gas charged at 100 bps (1%) of the full schedule | `testnet-v0.1.19` | Passed |
| **1,200** | L1 media blobs (`PutBlob` / `BlobAnnounce`) admitted | `testnet-v0.1.19` | Passed |
| **1,306** | Media blobs Phase 7: consensus size cap raised to 256 MiB | `testnet-v0.1.19` | Passed |
| **1,317** | Media blob download ACL: blobs private by default over HTTP (node setting `BOING_BLOB_ACL_ACTIVATION_HEIGHT=1317`) | `boing-sdk/v0.5.38` era | Passed |
| **1,500** | Storage tree v2 + account tree v3 (256-bit key routing) and VM hardening (init-code QA, memory-expansion gas, 1,024 stack cap) | `testnet-v0.1.20` / `0.1.21` | Passed |
| **1,600** | Equivocation slashing (consensus-ordered) and strict VM jumps (`JUMPI` out of range faults; oversized `NATIVE_TRANSFER` reported) | `testnet-v0.1.22` | Passed |
| **1,700** | Canonical on-chain QA policy; Unsure deploys go to the public QA review pool; `CREATE2` uses the registry's bytecode size cap | `testnet-v0.1.23` / `0.1.24` | Passed |
| **177,700** | Native vesting (`VestingCreate` / `VestingClaim`) | `testnet-v0.1.28` (required upgrade) | Passed |
| **225,000** | Anchor rotation: the keyless bootstrap anchor is replaced by a keyed anchor (needed before consensus v2 can return) | `testnet-v0.1.34` (required upgrade) | **Done** (13 Dec 2026) |
| ~~210,000~~ | Consensus v2: locked two-phase BFT with commit certificates | `testnet-v0.1.31`; unscheduled in `testnet-v0.1.33` (the switch stalled at 209,999: the anchor had no signing key) | Replaced by 280,000 |
| 280,000 | Consensus v2: locked two-phase BFT with commit certificates (keyed anchor since 225,000) | `testnet-v0.1.37` | Scheduled |
| **260,000** | 2026-12 upgrade: up-front VM gas reservation, Blake3 VM opcode `0x20` + fungible template v3, and `blobs_root` in the block header; BLS aggregate appeal resolve (tx 33) refused in execution | `testnet-v0.1.32`; run `testnet-v0.1.33` or later (required) | **Scheduled** |
| 340,000 | Strict transaction nonces: a block is invalid unless each transaction carries its sender's next nonce (mainnet: from genesis) | `testnet-v0.1.38` (required upgrade) | Scheduled |

**Shipped but off on the testnet** (no height set yet; the 2026-12-12 changes listed here are merged and wait for a later height):

| Feature | What is still needed before a height |
|---------|---------------------------------------|
| Native multisig (M-of-N accounts) | `boing_getMultisig` RPC and SDK builders are done; wallet and explorer support and its own review are still open (`BOING_MULTISIG_ACTIVATION_HEIGHT`) |
| QA v2 rules (blocklist prefix match, scam patterns, stricter default review pool) | Testnet reviewer stake set to 100 BOING; only active validators can review, after a 10-epoch waiting period; height not chosen (`BOING_QA_V2_ACTIVATION_HEIGHT`) |
| Liveness slashing on consensus v2 | Reports built from timeout certificates: 5 missed views in 1,000 blocks cost 1% of stake plus a 1,000-block jail; leaders always propose (empty blocks on an idle chain) so a missed view is a real fault; reports pay gas per signature; height not chosen (`BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT`) |
| Governance consensus transactions (payloads 37–39) | 33.34% stake turnout floor and a 3-day minimum voting period added; gas grows with the number of accounts counted; waits on the testnet anchor holding stake (`BOING_GOVERNANCE_CONSENSUS_TX_ACTIVATION_HEIGHT`) |
| BLS committee flip for slash appeals | Transaction 33 is refused by nodes now and in execution from block 260,000, until an on-chain BLS key registry binds keys to validators; not scheduled |
| Boing ↔ Base bridge | Base vault and relayer must be deployed first (`BOING_BRIDGE_ACTIVATION_HEIGHT`) |

### 2.2 Mainnet (chain 6914)

Mainnet has no history to replay, so almost every rule is on **from genesis (height 0)**. The node refuses to start chain 6914 if any of these heights is overridden.

| Height | Feature |
|-------:|---------|
| **0** | v2 signatures, block signatures, 18-decimal BOING, native value, micro fees, VM hardening, strict jumps, storage tree v2, account tree v3 |
| **0** | Consensus v2 (locked two-phase BFT); the node refuses to start mainnet without it |
| **0** | Canonical on-chain QA, with a v12-only DEX pool registry and the review pool off (an Unsure deploy is rejected) |
| **0** | Up-front VM gas, contract call gas limit 10,000,000 |
| **0** | Native vesting |
| **0** | Staking reward pool (500M BOING, paid monthly by uptime) |
| never (beta) | Equivocation slashing (waits for votes bound to the view) |
| off (beta) | Native multisig, QA v2, liveness slashing, governance consensus txs, Blake3 opcode, Base bridge, media blobs, open or stake-weighted validator sets, VRF leader election |

---

## 3. The chain

### 3.1 Consensus and validators — Live

- **Validator set.** The testnet runs one anchor validator plus an **open validator set** (since block 400): register with a 100 BOING bond; up to 20 open validators; 100-block epochs; validators that miss more than 10% of their scheduled proposals in the 1,000-block liveness window are jailed for 500 blocks, then can unjail.
- **Consensus v2** (mainnet genesis; on testnet unscheduled again after the 210,000 switch stalled): prepare and commit votes, timeouts and view changes; a block is final only with a **commit certificate**. Nodes store certificates and serve them to peers, so a syncing node can prove the anchor approved every block it imports.
- **Liveness slashing on consensus v2** (merged, no height yet): five timeout certificates naming a validator as leader within 1,000 blocks cost it 1% of stake and a 1,000-block jail. Leaders always propose once it is on, so an idle chain makes empty blocks.
- **Equivocation slashing** (testnet block **1,600**): a validator that signs two blocks at one height loses bond; slashes can be appealed.
- **Stake-weighted validator epochs, unbonding and VRF leader election** are implemented and opt-in for private networks.

### 3.2 Transactions and fees — Live

- **Chain-bound signatures** (Ed25519, signing domain includes the chain id) since block **900**, so a testnet signature can't be replayed on mainnet.
- **Batch transactions:** up to 16 transfers and contract calls in one signed transaction, applied atomically.
- **Native value calls** (block **1,150**): send BOING along with a contract call; wBOING wraps BOING for contracts that want a token.
- **Micro fees** (block **1,188**): execution gas at 1% of the full schedule; 100% of fees go to the protocol treasury.
- **Optional priority tips** go to the block proposer.

### 3.3 Boing VM and contracts — Live

- A Boing-native VM with its own bytecode and opcodes (no EVM dependency), plus an assembler and a mini-IR transpiler in `tools/`.
- **Reference templates:** fungible tokens (v2, v4 strict), NFTs, a multi-token (shared item types, ERC-1155-style), wBOING, LP share tokens and LP vaults.
- **On-chain registries:** linked NFT collection ↔ token registry, builder attestation registry ("Builder attested" in apps), interface registry (published contract interfaces for explorers).
- **Testnet block 260,000** (scheduled in `testnet-v0.1.32`; run `testnet-v0.1.38`): gas is reserved up front before a call runs, the **Blake3 opcode `0x20`** and **fungible template v3** turn on, and block headers carry a `blobs_root`.
- **`CREATE2`** deterministic deploys; canonical deploy artifacts published for every reference contract.

### 3.4 Protocol QA — Live

- Every deploy is checked: **Allow**, **Reject**, or **Unsure**. `boing_qaCheck` runs the same check before you send.
- Since block **1,700** the chain uses one **canonical on-chain QA policy** (protocol default plus executed governance), not each node's local file.
- **Unsure** deploys go to the **public QA review pool** (open voting, 2-vote quorum, 300-block expiry) instead of being rejected outright.
- Rule lists (bytecode hash lists, byte patterns, name/symbol content rules) are governed with a time lock.

### 3.5 State — Live

- Sparse Merkle state with code and storage in the account leaf.
- **Storage tree v2 + account tree v3** (block **1,500**): 256-bit key routing for deep storage and account commitments.

### 3.6 Native vesting — Live (testnet block 177,700; mainnet genesis)

Lock BOING on chain for one beneficiary on a fixed schedule. Nobody, the creator included, can cancel or shorten it. `VestingCreate` (payload 44) sets amount, first unlock time, period and number of steps (1 to 1,200); `VestingClaim` (payload 45) pays everything unlocked so far. Look up any schedule with `boing_getVestingSchedule` or `boing vesting show <id>`, and claim at **boing.finance/vesting**. Mainnet uses it for team tranches, bug bounty awards, grants and quest rewards.

### 3.7 Native multisig — Off

M-of-N accounts (1 to 16 owners) with propose / approve, 90-day proposal expiry and owner rotation that voids open proposals. Implemented and tested, with `boing_getMultisig` RPC and SDK builders. Off on every network until wallet and explorer support land and a release sets a height after its own review.

### 3.8 `.boing` names — Live (block 640)

Human-readable names with a commit-reveal flow, rent and a grace period. Boing Express shows names in the popup.

### 3.9 L1 media blobs — Live (block 1,200; 256 MiB cap from block 1,306)

Store and announce media directly on L1: `PutBlob`, `BlobAnnounce`, pin renewal, `boing://blob/` URIs, data-availability sampling (Reed-Solomon chunks, light-client batches), sample offers and serve challenges with bonds and penalties, slash appeals, and a **download ACL** (Grant/Revoke; private by default since block **1,317**). Publish sessions run in Boing Express. Off on mainnet beta.

### 3.10 Governance — Live (operator RPC)

Propose, vote, cooling period and execute through operator RPC, with stake-weighted strict quorum. Governance as consensus transactions (37–39) is shipped and off; it now needs 33.34% of stake to vote and a 3-day voting period before a proposal can advance.

### 3.11 Staking reward pool — Mainnet genesis

The 500M BOING staking reserve sits in a keyless pool account. Each month the chain itself pays validators by uptime: up to 4,166,666 BOING a month (500M over 120 months), nothing below 90% uptime, at most 1/10 of the month's budget per validator. The team-run genesis validator is excluded.

### 3.12 Boing ↔ Base bridge — Off

Inventory-free bridge: lock BOING on Boing (0.5% fee to the treasury, plus the Base vault's own 0.5% when it mints, so about 1% each way to Base and 0.5% back), validators attest with ⌈2/3⌉ of bonded stake, and bBOING is minted on Base; burns on Base unlock escrowed BOING. Base Sepolia contracts and protocol transactions (41, 42) are shipped; not active on any network.

---

## 4. RPC, SDK and developer tools — Live

- **JSON-RPC** at `https://testnet-rpc.boing.network/` with a self-describing method catalog (`boing_getRpcMethodCatalog`, OpenAPI at `/openapi.json`), batch requests, WebSocket `newHeads`, health and readiness endpoints, and transaction simulation.
- **`boing_getNetworkInfo`** reports chain facts, every activation height, fee policy, canonical DEX contracts and client hints (recommended SDK and wallet versions).
- **DEX discovery:** `boing_listDexPools`, `boing_listDexTokens`, `boing_getDexToken`; token metadata: `boing_getTokenMetadata`, `boing_listTokens`.
- **TypeScript SDK:** `@boing-network/boing-sdk` on npm (0.7.0); a .NET SDK in `boing-sdk-dotnet`.
- **`boing` CLI:** accounts, transfers, deploys, tokens, NFTs, multi-token items, interfaces, vesting.
- **Tutorials:** `examples/native-boing-tutorial` with full DEX bootstrap scripts.
- **Indexers:** native DEX directory, NFT owner index, deploy registry and credibility indexers (Cloudflare Worker code, run alongside the node).
- **Developer quickstart** on the website and dApp registration in the testnet portal.

---

## 5. Apps

### 5.1 Boing Express wallet — Live

Browser-extension wallet at [boing.express](https://boing.express): BIP-39 / SLIP-0010 recovery, chain-bound v2 signing, 18-decimal amounts, `.boing` names, native value calls, priority tips, clear approve and swap intents, and blob publish sessions. A wallet must know payloads 44/45 to sign vesting transactions; boing.finance warns when the wallet is too old.

### 5.2 boing.finance — Live

The DEX for Boing: native constant-product pools (swap, add, remove liquidity), a pool factory with a factory-only directory, create-and-seed in one approval, ledger / swap2 / multihop routers and smart routing, LP vaults and share tokens, and the **vesting page** to create, look up and claim schedules.

### 5.3 boing.observer explorer — Live

Blocks, transactions, accounts and contracts with readable transaction summaries (approve, swap, transfer, LP), token names from the node, LP vault decoding, QA views, blob downloads, and storage-tree status.

### 5.4 Boing Network Hub (desktop app) — Live

Windows, macOS and Linux app (latest `desktop-hub/v0.1.46`, which runs node `testnet-v0.1.40`) with signed auto-updates:

- **Wallet** with OS credential storage and auto-lock.
- **Validator app:** install the official node, fast start from a checksummed snapshot, start/stop, register with one click, faucet funding, dashboard with uptime, sync and reward-pool charts, plain-language problem detection with one-click fixes, and keep-awake while the node runs.
- **Testnet portal:** network status, faucet, Passport quests and badges, validator leaderboard with uptime bars, developer quickstart and dApp registration.

---

## 6. Website and community programs

| Feature | Status | Where |
|---------|--------|-------|
| **Testnet Passport** — quests across Users, Builders and Validators tracks, badges, tiers, weekly snapshots, public leaderboard | Live (since 2026-11-03) | boing.network/testnet |
| **Builder Grants** — Small (≤25k), Medium (≤100k), Large (≤250k BOING) from the 60M community grants pot, paid by milestone with vesting after mainnet beta | Live, applications open (2026-12-10) | boing.network/build/grants |
| **Quest Rewards** — mainnet BOING for Passport holders from the 60M community quests pot | Draft, not live | boing.network/testnet/passport/rewards |
| **Bug bounty** — tiered awards; Critical and High vested over 36 months on chain | Live | boing.network/bug-bounty |
| **Faucet** — 20 BOING per claim, once a day | Live | boing.network/faucet |
| **Status page** — incidents, live RPC checks, automated mainnet probes (health every 10 min, canary tx every 6 h, nightly block archive) | Live | boing.network/status |
| **Boing Bot (Discord)** — `/passport`, `/leaderboard`, `/network`, `/link`, `/rewards` | Live | Discord |
| **Bootnodes page and networks API** (`GET /api/networks`) | Live | boing.network/bootnodes |
| **Downloads** — node binaries, Hub installers, wallet | Live | boing.network/downloads |
| **Library** — every PDF, including this one | Live | boing.network/library |
| **docs.boing.network** — developer documentation | Live | docs.boing.network |

---

## 7. Running a node — Live

- Official `boing-node` binaries for Linux x86-64, macOS Apple silicon and Windows x86-64; Docker, systemd and Kubernetes examples in `tools/`.
- `--chain-id 6913` loads the full testnet preset, so a fresh node replays from genesis with the right rules at every height in section 2.1.
- Official bootnode: `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA`.
- Pipelined catch-up sync, fast multi-threaded startup, one node per data folder, and daily snapshots.
- Full guide: [BOING-NODE-OPERATOR-MANUAL.md](BOING-NODE-OPERATOR-MANUAL.md). **Every testnet node must run `testnet-v0.1.38` before block 340,000** (strict transaction nonces). The same release switches to consensus v2 at 280,000 and activates multisig and the Base bridge at 300,000.

---

## 8. Tokenomics in brief

1,000,000,000 BOING at mainnet genesis (BN-155, locked 2026-11-30): a 500M staking reward pool, the protocol treasury, community pots (60M grants, 60M quests, bug bounty), operations, and team tranches locked with native vesting (12-month cliff, fully vested at month 48). Details: [BOING-INITIAL-TOKENOMICS.md](BOING-INITIAL-TOKENOMICS.md).

---

## 9. Planned

- **Mainnet beta** (chain 6914), postponed (no date set), one validator; external validators later. Independent audits are still required before full mainnet.
- Lifting beta rails one by one as fixes ship: multi-validator mainnet, equivocation slashing, DEX on mainnet.
- Native multisig, QA v2, Base bridge, governance consensus transactions on a scheduled height.
- DHT / WebRTC networking, light clients, durable explorer at scale.

---

*Boing Network — Quality, enforced by the protocol.*
*Heights verified against `crates/boing-node/src/network_preset.rs` and `crates/boing-node/src/mainnet_genesis.rs` on `main` after the block 260,000 upgrade merged (2026-12-12).*
