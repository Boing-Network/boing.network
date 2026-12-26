# Run a Boing testnet validator

Public testnet: chain **6913** (`0x1b01`), RPC `https://testnet-rpc.boing.network/`, explorer <https://boing.observer>.
Website version: <https://boing.network/testnet/operators/validator>.

> **How to become a validator today: open registration.** Anyone can join: run a synced node, then
> **register it with a 100 BOING bond** (Boing Express **Validate** tab, or `boing validator register`). You join
> the set at the next epoch (every 100 blocks) and must **stay online**: missing more than 10% of your scheduled
> proposals jails you (bond kept; unjail after a cooldown). No operator approval and no 10,000 BOING stake are
> needed. See [Open validator registration](#open-validator-registration).
>
> **Incentives:** Running a testnet node is currently not incentivized. The incentivized testnet is not currently running. Testnet activity ≠ mainnet claim. Framing: [BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md](BOING-TOKENOMICS-AND-INCENTIVIZED-TESTNET.md). Announcements will be posted on our official channels.

## 1. Hardware and network

| | Minimum | Recommended |
|---|---|---|
| CPU | 2 vCPU (x86_64 or arm64) | 4 vCPU |
| RAM | 2 GB | 4 GB |
| Disk | 10 GB SSD | 50 GB SSD (chain data grows) |
| Network | Public IPv4, inbound **TCP 4001** (P2P) open | Static IP, stable uptime |

RPC port **8545** only needs to be public if you want to serve RPC to others.

## 2. Get the node

> **A fresh node needs a build that includes the testnet network preset with micro fees and media blobs
> (heights 1188, 1200, 1306).** No release up to and including `testnet-v0.1.18` has it: those binaries
> sync normally up to block 1187 and then stop with `block 1188 ... state root mismatch` (a state-root
> mismatch from the fee rule, not a network problem). Use **`testnet-v0.1.19`** or newer, or build `main`
> from source (below). An already-synced node is unaffected by this. See "Older binaries" in section 5 for what a pre-fix source build needs.

**Release binaries:** `testnet-v0.1.19` is the first release that contains the preset (see the note above). Use
**`testnet-v0.1.24`** or newer: it carries the block-1500 activations (storage-tree v2, account-tree v3, VM hardening), the block-1600 activations (equivocation slashing, strict JUMPI / NATIVE_TRANSFER) and the block-1700 canonical QA policy with the public QA pool. v0.1.21 nodes fork at 1600; v0.1.22 and v0.1.23 nodes may fork at 1700 (v0.1.23 rejects `Unsure` deploys that v0.1.24 sends to review).
`testnet-v0.1.20` is withdrawn (fresh nodes drop the 1500 tree activations). Download v0.1.24 from
<https://github.com/Boing-Network/boing.network/releases/tag/testnet-v0.1.40> (all releases:
<https://github.com/Boing-Network/boing.network/releases>). The zip contains `boing-node-<platform>` and
`boing-<platform>`, so rename them after unzipping (there is no `--version` flag; use `./boing-node --help`):

```bash
# testnet-v0.1.40 (replace the tag when a newer testnet release is published):
curl -sSLO https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.40/release-linux-x86_64.zip
# Expected SHA-256: see SHA256SUMS on the release page
sha256sum release-linux-x86_64.zip
unzip release-linux-x86_64.zip && mv boing-node-linux-x86_64 boing-node && mv boing-linux-x86_64 boing && chmod +x boing-node boing
./boing validator --help
```

Other platforms: `release-macos-aarch64.zip`, `release-windows-x86_64.zip`.

> **Upgrade to `testnet-v0.1.40` before block 420,000.** Stop the node, replace the binaries and restart with the same data directory and chain ID 6913. Confirm that `boing_getNetworkInfo` returns `execution_safety_activation_height` equal to `420000`. Older versions may disagree on state after activation.

> **Earlier: `testnet-v0.1.37` before height 260,000** ([TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)): it changes how QA pool votes are charged from that height, so `testnet-v0.1.36` and older stop there. Remove `BOING_CONSENSUS_V2_FROM=off` first: v0.1.37 refuses to start with it. It also refuses tx 33 from 228,000 and fixes a catch-up sync stall. The anchor rotation at 225,000 is done ([TESTNET-ANCHOR-ROTATION.md](TESTNET-ANCHOR-ROTATION.md)); releases older than `testnet-v0.1.34` stopped there. The same release activates native multisig and the hardened Base bridge at block **300,000**. `testnet-v0.1.35` is superseded, do not run it.
> Consensus v2 is scheduled again for block **280,000** (`testnet-v0.1.37`, required before then). It first stalled at 210,000 on 2026-12-12 because the anchor had no key; the anchor rotation at 225,000 fixed that. A node on `testnet-v0.1.31` or `testnet-v0.1.32` stays at block 209,999: upgrade it to `testnet-v0.1.37` (without `BOING_CONSENSUS_V2_FROM=off`).
> Older releases cannot follow the chain past that height.

> **Upgrade to `testnet-v0.1.18` before height 1150.** From block **1150** contract calls can carry
> native BOING (a new `ContractCallWithValue` transaction variant and the `CALLVALUE`, `SELFBALANCE`,
> `BALANCE` and `NATIVE_TRANSFER` opcodes), which is what wBOING and native BOING swaps use. Older releases
> reject the first such transaction and stop following the chain. Nothing to configure: replace the binary
> and restart; your data directory is kept. Details: [NATIVE-VALUE-AND-WBOING.md](NATIVE-VALUE-AND-WBOING.md).

**`testnet-v0.1.17` or newer was required before height 1050.** At block **1050** native BOING switches to
**18 decimals** (1 BOING = 10^18 base units): every balance, stake, pending unbond and validator bond is
multiplied by 10^18 once, fees become `gas_used × 10^12` base units (a transfer costs 0.021 BOING) and the
bond, name rent and faucet amounts are charged in base units. Older releases compute a different state
root at 1050 and stop following the chain. Nothing to configure: replace the binary and restart; your data
directory is kept. Details: [NATIVE-DENOMINATION.md](NATIVE-DENOMINATION.md).

**`testnet-v0.1.16` or newer was required before height 1000.** Older releases cannot follow the chain: from height 900 transactions must be signed
with the chain id (v2) and failed transactions pay a fee; from height 920 blocks carry a signature per
transaction that every node verifies, and the validator registration proof is bound to the chain id
(security fixes #2, #3, #14, #16); from height **1000** name commitments are stored per sender, parallel
transfer batches that touch a fee account run sequentially, the open-validator registry is capped and a
jailed validator cannot deregister before its jail ends (fixes #6, #9, #10, #11). A node on an older
release computes a different state root from block 1000 and stops following the chain. Upgrade by
replacing the binary and restarting; your data directory is kept.

**Build from source (alternative):**

```bash
# Ubuntu / WSL: sudo apt install -y build-essential pkg-config libssl-dev clang git; install Rust via https://rustup.rs
git clone https://github.com/Boing-Network/boing.network && cd boing.network
cargo build --release -p boing-node -p boing-cli
cp target/release/boing-node target/release/boing .
```

**Docker (build from source):**

```bash
git clone https://github.com/Boing-Network/boing.network && cd boing.network
docker build -t boing-node .
```

The image entrypoint reads `BOING_DATA_DIR`, `BOING_P2P_LISTEN`, `BOING_RPC_PORT`, `BOING_VALIDATOR`, `BOING_BOOTNODES`;
the node itself reads `BOING_CHAIN_ID`, `BOING_VALIDATOR_KEY`, `BOING_VALIDATORS` and the other `BOING_*` settings.

## 3. Keys

Your validator identity is an Ed25519 key; its public key is your **AccountId** (64 hex).

1. Open [Boing Express](https://boing.express) and **Create wallet** (or import an existing key) on Boing Testnet.
2. Copy the **AccountId** (your validator address).
3. Use **Reveal private key** to get the 32-byte secret for the node (`BOING_VALIDATOR_KEY`).

Store the secret in a file only you can read (`chmod 600`), never in a shell history, repo or chat.
Use a dedicated key for the validator, not your everyday wallet.

## 4. Fund the bond

Registering locks a **100 BOING** bond; keep a few BOING extra for fees (about 1 BOING per transaction).
The faucet sends 20 BOING per request (once a minute), so a few requests cover the bond. Need help? Reach out with
your **AccountId** and node P2P multiaddr (`/ip4/<public-ip>/tcp/4001`):

- Email: [nico.builds@boing.network](mailto:nico.builds@boing.network?subject=Boing%20testnet%20validator%20stake%20request)
- Discord: ask in the Boing Network Discord: <https://discord.gg/K3w9nbUw4N>
- Also register your node on the [operator registration](https://boing.network/testnet/register/operator) page.

## 5. Sync from the testnet bootnodes

Official bootnode (also on <https://boing.network/bootnodes>):

```
/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA
```

Use the DNS form; the server's IP can change. The old `/ip4/169.155.48.188/tcp/4001` is retired.

**Binary:**

```bash
# These must match the public nodes or your node computes different roots:
export BOING_CHAIN_ID=6913 BOING_VALIDATOR_SET=open BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 \
       BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
# With BOING_CHAIN_ID=6913 a build that includes the preset (see section 2) applies it: genesis allocations,
# historical fee rules, the anchor validator, and the activation heights and fee policy below, so it replays
# from genesis to the tip with identical roots. No --faucet-enable, --network-fee-config or other
# BOING_* consensus settings are needed beyond the four above.
./boing-node \
  --data-dir ./boing-data \
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  --rpc-port 8545
```

**Docker:**

```bash
docker run -d --name boing-node --restart unless-stopped \
  -p 4001:4001 -p 127.0.0.1:8545:8545 \
  -v boing-data:/data \
  -e BOING_CHAIN_ID=6913 -e BOING_VALIDATOR_SET=open -e BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 \
  -e BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640 \
  -e BOING_BOOTNODES=/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  boing-node
```

**What the testnet preset sets (do not set these yourself on a current build).** They are consensus rules:
a node that disagrees on any of them computes different roots at the first affected block and stops syncing.

| Rule | Value | First block that needs it |
|---|---|---|
| Micro fees (`BOING_MICRO_FEES_ACTIVATION_HEIGHT`) | from **1188** | 1188 |
| Execution gas fee policy (`execution_gas_fee_bps`) | **100** bps from 1188 (the policy in `docs/config/network_fee_config.canonical.json`) | 1188 |
| L1 media blobs (`BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT`) | from **1200** | 1311 (first `PutBlob`) |
| Media-blob Phase 7 cap (`BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT`) | from **1306** | 1311 |
| VM hardening (`BOING_VM_HARDENING_ACTIVATION_HEIGHT`) | from **1500** (active) | 1500 |
| Storage-tree v2 (`BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT`) | from **1500** (active) | 1500 |
| Account-tree v3 (`BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT`) | from **1500** (active) | 1500 |
| Equivocation slashing (`BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT`) | from **1600** (testnet-v0.1.22+) | first `ReportEquivocation` at or after 1600 |
| Strict jumps (`BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT`) | from **1600** (testnet-v0.1.22+) | first block at or after 1600 that hits the rule |
| Canonical QA policy (`BOING_QA_CANONICAL_ACTIVATION_HEIGHT`) | from **1700** (testnet-v0.1.24+; public QA pool) | first deploy or QA vote at or after 1700 |

**Active from block 1500: VM hardening** (audit #61 items 3, 22, 23). From that height the VM QA-checks the
runtime bytecode that init code returns before storing it (direct deploys, QA-pool installs and in-contract
`CREATE2`), charges gas for memory expansion (`3*w + w*w/512` per frame for `w` 32-byte words, on top of the
existing 8 MiB per-frame cap) and fails a frame whose operand stack grows past **1024** items. Blocks below
1500 execute exactly as before. Every validator and RPC node must run a build with this rule (testnet-v0.1.21
or later); an older build computes different results for any block at or above 1500 that hits one of the new limits.

**From block 1600: equivocation slashing and strict jumps** (testnet-v0.1.22; #125, #147). From 1600 a
`ReportEquivocation` transaction verifies the two conflicting votes and burns part of the offender's active
stake (before 1600 it fails and nothing is slashed, and nodes neither admit nor queue it). From the same
height a taken `JUMPI` to an out-of-range destination faults like `JUMP` (before: it fell through), and an
oversized `NATIVE_TRANSFER` amount fails with `NativeAmountExceedsU128` (before: `InsufficientBalance`).
Blocks below 1600 execute exactly as testnet-v0.1.21. **Every validator and RPC node must run
testnet-v0.1.22 or later before the chain reaches 1600**; `boing_health` reports both heights as
`equivocation_slash_activation_height` / `vm_jump_strict_activation_height` (expect `1600`).

**From block 1700: canonical on-chain QA policy with a public QA pool** (testnet-v0.1.24; supersedes the
v0.1.23 rules for 1700, which rejected `Unsure` deploys). From 1700 block execution evaluates deploys against the
QA registry and pool config committed in chain state (defaults: built-in registry and the public pool below), not
the node's `--qa-registry` / local `qa_pool_config`. A deploy that QA rates `Unsure` is registered on chain for
public review: any funded account except the deployer votes with a `QaPoolVote` tx, 2 agreeing votes decide (Allow
installs the contract, Reject drops it), no voter rewards, at most 32 pending items (2 per deployer), and an item
still undecided 300 blocks after it entered is dropped. Details: [QUALITY-ASSURANCE-NETWORK.md § C.2.1](QUALITY-ASSURANCE-NETWORK.md#c21-canonical-on-chain-qa-policy).
In-contract `CREATE2` init code is capped at the registry's `max_bytecode_size`. Blocks below 1700 execute exactly
as testnet-v0.1.22. **Every validator and RPC node must run testnet-v0.1.24 or later before the chain reaches
1700** (v0.1.23 would reject `Unsure` deploys there and fork); `boing_health` reports
`qa_canonical_activation_height` (expect `1700`).
The proposal-timeout / view-change and orphan-anchor quorum changes (#129) are not gated: they never change
execution or state roots and only matter with more than one validator (see the release notes).

**Active from block 1500: storage-tree v2 and account-tree v3** (audit #61 item 30). From that height
per-contract storage trees and the global account tree route on all 256 key bits; the state root was rebuilt
once at 1500 for both. Testnet crossed successfully (public RPC tip past 1506 with both gates reporting
`1500`). Both heights are in the preset (testnet-v0.1.21+), so do not set the env vars; an older build, or a
node still carrying `BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT=4400`, forks at 1500. See
[STORAGE-TREE-V2-ACTIVATION.md](STORAGE-TREE-V2-ACTIVATION.md) and [ACCOUNT-TREE-V3-ACTIVATION.md](ACCOUNT-TREE-V3-ACTIVATION.md).

The micro-fee rule needs both the height and the 100 bps policy; either one alone fails at 1188. An
environment variable or flag you set still overrides the preset (a wrong value breaks sync), and a
`network_fee_config.json` already in your data directory (or `--network-fee-config`) is used instead of the
preset policy. `BOING_BLOB_ACL_ACTIVATION_HEIGHT` (live: 1317) only gates HTTP blob downloads for non-public
blobs on your own node. It is not consensus and does not affect sync, so leave it unset unless you serve blobs.

Blocks 1311 to 1317 are large (`PutBlob` payloads of up to about 80 MiB each, around 750 MB of JSON in
total; block 1316 alone is about 160 MiB on the wire). The block-sync protocol used to reject any response
above 10 MiB, which stalled a fresh node silently at block 1312 (it reports height 1312 and never advances,
with no error). Current builds accept responses up to **512 MiB** and wait up to **120 s** per block request
(`BOING_P2P_BLOCK_SYNC_MAX_RESPONSE_BYTES`, `BOING_P2P_BLOCK_SYNC_TIMEOUT_SECS`; receive side only, not
consensus). Expect the first sync to take a few minutes and to use a few hundred MB of extra memory while it
passes those blocks. Nodes that already serve the chain need no upgrade for this: the limit applies to the
node that requests the block.

**Fresh node stuck at height 0 (fixed on the serving side).** A node keeps only the most recent 100,000
blocks in memory. Before this fix, block-sync answered only from that window, so once the public chain passed
100,000 blocks the hosted bootnode replied "not found" for height 1 and a fresh node stayed at height 0 with
nothing in its log (gossip of new blocks is then rejected with `Block does not chain to our tip`, which is
expected while catching up). The serving node now falls back to its on-disk blocks; this fix has to be
deployed on the **bootnode**, not on the syncing node. Current builds also log `block_sync_not_found` /
`block_sync_request_failed` (at most every 30 s) instead of failing silently.

**Peer id.** The libp2p identity is stored in `<data-dir>/p2p_identity.key` (created on first start, mode
0600), so the peer id stays the same across restarts. Back it up with the data directory; delete it only if
you want a new peer id.

**Older binaries (a build without the preset).** A fresh node needs a current build. A source build of a
`main` commit from before the preset can reach block 1312 with these settings, on a fresh data directory (the
policy file is in this repository), but it still stalls at block 1312 because of the 10 MiB block-sync limit,
so there is no complete workaround without the fix:

```bash
export BOING_MICRO_FEES_ACTIVATION_HEIGHT=1188 \
       BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT=1200 \
       BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT=1306
./boing-node ... --network-fee-config docs/config/network_fee_config.canonical.json   # plus the flags above
```

Releases up to `testnet-v0.1.18` do not contain micro fees or media blobs at all and cannot sync past
block 1187. A node stuck at 1187 or 1312: stop it, replace the binary with `testnet-v0.1.19` or newer and start it
again on the same data directory (it continues from its stored height; if it does not, delete the data
directory and sync again).

Check it is syncing: `boing_getSyncState` / `boing_health` on your node should report the same `head_height`
as `https://testnet-rpc.boing.network/` within a few blocks. A fresh node syncs the whole chain from genesis
(about a minute for the first ~700 blocks). Don't set `--validators` / `BOING_VALIDATORS`; the preset supplies the anchors.

## 6. Register

From **Boing Express, Validate tab** with the owner wallet (or `boing validator register --node-key-hex <node key>`):

1. Unlock the owner wallet on Boing Testnet and open **Validate**.
2. Paste your node key (or generate one locally), check the node id, then **Register validator (100 BOING bond)**.
3. The validator shows as **pending** and joins at the next epoch; the tab shows status, uptime, missed blocks, bond and jail stats.

To leave: **Deregister**; the bond unlocks after about 100 blocks, then **Claim unbond**. Jailed? **Unjail** after the cooldown.

## 7. Run as a validator

Run with the validator flags and the open-mode settings used by the public nodes (keep the key in an env
file, not on the command line), synced before your registration's epoch boundary:

```bash
# validator.env (chmod 600)
BOING_CHAIN_ID=6913
BOING_VALIDATOR_SET=open
BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400
BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
BOING_VALIDATOR_KEY=<32-byte node key hex>

set -a; . ./validator.env; set +a
./boing-node --validator --data-dir ./boing-data \
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  --rpc-port 8545
```

Docker: add `--env-file validator.env -e BOING_VALIDATOR=1`.

**Fly.io:** copy `fly.testnet-1.toml` to your own `fly.toml`, change `app` and remove the public-RPC/CORS
extras. Keep the `[env]` consensus values above, add `BOING_VALIDATOR_SET=open`,
`BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400` and `BOING_BOOTNODES=...`, and put the key in a secret:
`fly secrets set BOING_VALIDATOR_KEY=...` (type it at the prompt or read it from a file; never commit it). Then run
`fly volumes create boing_data --size 10` and `fly deploy --remote-only`. The image entrypoint maps
`BOING_VALIDATOR=1` to the CLI flag.

**Unjail:** `boing validator status --node <id> --rpc-url https://testnet-rpc.boing.network` shows `jailed`
and the release height. After the 500-block cooldown run `BOING_SECRET_HEX=... boing validator unjail --rpc-url ...`
(add `--dry-run` first), and keep the node online: you rejoin at the next epoch boundary.

## 8. Monitoring

```bash
curl -fsS http://127.0.0.1:8545/live
curl -s -X POST http://127.0.0.1:8545 -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'
```

Watch: `head_height` keeps pace with the public RPC, peer count ≥ 1, disk space, process restarts.
Use a process supervisor (systemd `Restart=always`, or Docker `--restart unless-stopped`) and alert on `/live` failing.
The [operator dashboard and leaderboard](https://boing.network/testnet/operators) show your node once registered.

Resource limits (since `testnet-v0.1.16`, node-local, no consensus impact): the mempool holds at most
`BOING_MEMPOOL_MAX_TXS` transactions (default 10,000; when full, the newest txs of the sender with the most
pending txs make room), and `GET /ws` accepts `BOING_RPC_WS_MAX_CONNECTIONS` connections (default 512;
`0` = unlimited).

## Future: stake-based validator set (not active)

The node also implements a stake-weighted mode that may be enabled later at an announced **activation
height**. It is **not active**: today validators join through open registration (100 BOING bond). If enabled:

- **Joining.** At each epoch boundary (every **100** committed blocks, heights that are multiples of 100 at or
  after the activation height) every node recomputes the set from chain state: all accounts with at least
  **10,000 BOING** bonded, highest stake first (ties broken by AccountId), capped at the **top 21**. If your
  bonded stake qualifies, you become a validator at the next boundary. Your node must be running and synced
  with `BOING_VALIDATOR=1` *before* that boundary, otherwise the network is waiting on a signer that is offline.
- **Leaving.** Unbonding reduces your active stake immediately; if you drop below 10,000 BOING (or out of the
  top 21) you leave the set at the next boundary. Unbonded funds still unlock after the usual delay.
- **Determinism.** Every node computes the same set from the same committed state; the local node is never
  added just because it is running. The set is persisted in the data directory (`stake_validator_set.json`)
  and restored on restart.
- **Bootstrap fallback.** If no account qualifies at a boundary, the static bootstrap list is used, so the chain
  never ends up with an empty set. Before the activation height the static list is used unconditionally.
- **Operator flags** (all nodes must use identical values): `--validator-set stake`
  (`BOING_VALIDATOR_SET=stake`), `--stake-validator-activation-height <H>`
  (`BOING_STAKE_VALIDATOR_ACTIVATION_HEIGHT`), and optionally `BOING_STAKE_VALIDATOR_TOP_N`,
  `BOING_STAKE_VALIDATOR_EPOCH_LEN`, `BOING_STAKE_VALIDATOR_MIN_STAKE`. The activation will be announced with
  the required release and values; do not enable stake mode early on your own.

Planning to stop validating? Keep the node online until the boundary after your unbond has removed you.

## Open validator registration

> **Status: live on testnet since block 400.** The public testnet nodes run with `BOING_VALIDATOR_SET=open`
> and `BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400`; your node needs the **same** values (and the default
> knobs) or it will disagree on the state root. You can also register from the boing.express **Validate** tab.

Anyone can join without permission:

- **Register:** `boing validator register --node-key-hex <node seed>` (or `BOING_VALIDATOR_KEY`). The owner
  (`--secret-hex` / `BOING_SECRET_HEX`, defaulting to the node key) pays and locks a **100 BOING bond**
  (100 × 10^18 base units from height 1050).
  The node key signs a proof of possession binding it to the owner and to this chain (chain id 6913; required from
  height 920), so nobody can register a key they don't hold or replay a proof from another network. Use
  `testnet-v0.1.15` or newer (older CLIs sign the old proof, which is rejected).
  One validator per owner. From height 1000 the registry holds at most 80 records (4 x the open-validator
  cap; pending, active, jailed and exiting together); further registrations fail with "registry is full"
  until someone leaves.
- **Join:** you enter the set at the next **epoch boundary (every 100 blocks)**. The set is capped
  (default 20 open validators), ordered by registration height then id, identical on every node.
- **Liveness:** each produced block records the expected leader and the actual proposer. Missing more than
  **10%** of your scheduled proposals over the last **1,000 produced blocks** (at least 10 samples) gets you
  **jailed** at the next boundary. Only produced blocks count; idle time with no transactions never penalizes you.
  Jailing keeps your bond (no slashing on testnet). After the cooldown (500 blocks), run
  `boing validator unjail` to rejoin at the next boundary. From height 1000 a jailed validator cannot
  deregister before the cooldown ends either, so the bond stays locked for the whole jail period.
- **Leave:** `boing validator deregister`. You stay in the set until the next boundary; the bond unlocks after
  100 blocks and is claimed with `ClaimUnbond`.
- **Status:** `boing validator status [--node <id>]` (RPC `boing_getValidators`) shows each validator's status,
  uptime %, missed/scheduled proposals and bond.
- **Anchors:** the operator-run bootstrap validators are permanent and are never dropped. Commits need a quorum of
  the anchors; open validators propose and vote but can't stall the chain if they go offline (an anchor takes over
  a missed slot after ~3 s).

## 9. Duties

- Keep the node **online and in sync**; missed rounds hurt the network and your leaderboard standing.
- Upgrade promptly when a new `testnet-v*` release is announced. Consensus changes are coordinated: upgrade
  in the announced window.
- Protect the validator key; report a suspected compromise immediately (email/Discord above).
- Keep port 4001 reachable so other nodes can peer with you.
- This is a **testnet**: BOING has no monetary value and the chain may be reset.