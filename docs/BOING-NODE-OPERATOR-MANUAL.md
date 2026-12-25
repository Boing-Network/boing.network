# Boing Network — Node Operator Manual

A step-by-step manual for running a Boing node on the public testnet: install it, sync it, keep it healthy, and (optionally) register it as a testnet validator.

**Status (7 December 2026):** public **testnet** (chain 6913) is live. **Mainnet beta** (chain 6914) is **postponed** (no date set) and will start with a **single validator**, so outside validators are not open on mainnet yet.

### Do you need a node?

| You want to… | What you need |
|---|---|
| Hold BOING, send, swap, use apps | **Only the Boing Express wallet extension (version 0.1.27).** No node. |
| Build a dApp | The public RPC and the SDK `@boing-network/boing-sdk`. A local node is optional. |
| Help the network, test upgrades, serve your own RPC | A **peer node** (sections 3 and 4). |
| Take part in block production on testnet | A **validator** (section 5). Needs a synced peer node first. The **Boing Network Hub** desktop app can install, sync and register one for you (section 2, Option A). |

### How Boing reaches agreement

Boing is **proof of stake** with **HotStuff BFT** consensus. Validators bond BOING and take turns proposing blocks, and the others vote on them. There is no mining, and no hashing hardware is involved. Blocks are only produced when there are transactions, so a quiet chain that is not advancing is normal.

## 1. Before you start

### Network at a glance

| | Public testnet |
|---|---|
| Chain id | **6913** (`0x1b01`) |
| Public RPC | `https://testnet-rpc.boing.network/` |
| Bootnode | `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` (use the DNS form; the old `/ip4/169.155.48.188/tcp/4001` is retired) |
| Node release | **`testnet-v0.1.39`** (recommended; version 0.1.38 or later is **required before block 340,000**, when strict transaction nonces activate; nodes older than `testnet-v0.1.37` already stopped at 260,000). Always start it with **`--chain-id 6913`** (or `BOING_CHAIN_ID=6913`) |
| Explorer | [boing.observer](https://boing.observer) |
| Faucet | [boing.network/faucet](https://boing.network/faucet), 20 BOING per address every 24 hours (at most 3 claims per IP address per 24 hours) |
| Ports | **TCP 4001** P2P (open inbound) · **8545** JSON-RPC (keep local) |
| First sync | With **`testnet-v0.1.26`** or newer: about **20 to 30 minutes** from genesis near the US East bootnode, roughly **1 to 2 hours** on distant or slow links. Older releases take **5 to 24+ hours**. The daily snapshot (section 3, *Fast start from a snapshot*) is faster still: the node loads it in about 2 minutes on Windows and under a minute on Linux |


**Two things that trip people up.** Without `--chain-id 6913` (or `BOING_CHAIN_ID=6913`) a node connects to its peers but **stays at block 0**. And use `testnet-v0.1.39` (releases before v0.1.34 cannot follow the chain past block 225,000; v0.1.31 and v0.1.32 stay at block 209,999 unless `BOING_CONSENSUS_V2_FROM=off` is set, and older releases cannot follow the chain past block 260,000; `testnet-v0.1.37` cannot follow it past 340,000). If your node stalls or disagrees with the public RPC, check [boing.network/status](https://boing.network/status) and the Discord announcements for the current release.

> **Required upgrade: run `testnet-v0.1.38` before block 340,000.** `testnet-v0.1.38` adds a stricter transaction-nonce rule at block 340,000: from there a block is rejected unless every transaction carries its sender's next nonce, so `testnet-v0.1.37` and older stop following the chain at that height. It also carries everything below.

> **Earlier upgrade: `testnet-v0.1.37`, required before block 260,000.** It carries the December 2026 upgrade below (including how QA pool votes are charged from 260,000, so `testnet-v0.1.36` and older stop following the chain there), refuses slash-appeal tx 33 in execution from block **228,000**, switches the testnet to consensus v2 at block **280,000** ([CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md)) and activates native multisig and the hardened Base bridge at block **300,000**. **Remove `BOING_CONSENSUS_V2_FROM=off`** from your node's settings before upgrading: `testnet-v0.1.37` refuses to start with it. `testnet-v0.1.35` is superseded, do not run it.

> **Anchor rotation (done).** At block **225,000** (13 December 2026) the anchor validator changed from the keyless bootstrap account to a new key (`0x55bc…cce4`; see [TESTNET-ANCHOR-ROTATION.md](TESTNET-ANCHOR-ROTATION.md)). A node older than `testnet-v0.1.34` rejects the new anchor's blocks and stops at 224,999. Stop the node, replace `boing-node` and `boing`, and start it again with the same command and data folder.

> **Block 260,000** (`testnet-v0.1.37` required). At block **260,000** (around **24 December 2026** at about 4,000 blocks a day; blocks only come when transactions are pending, so watch [boing.network/status](https://boing.network/status)) the December 2026 upgrade activates: gas is reserved up front before a contract call runs, the Blake3 VM opcode and fungible template v3 turn on, block headers carry a `blobs_root`, and slash-appeal tx 33 is refused ([TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)). A node on an older release cannot follow the chain past that height. Stop the node, replace `boing-node` and `boing`, and start it again with the same command and data folder.

> **Stuck at block 209,999?** Consensus v2 was scheduled for block 210,000 in `testnet-v0.1.31` and `testnet-v0.1.32`, but the switch stalled the chain on 12 December 2026 and is unscheduled again: the testnet runs legacy consensus. Install `testnet-v0.1.39` (without `BOING_CONSENSUS_V2_FROM=off`: consensus v2 is scheduled again for block 280,000) and start the node again with the same command and data folder.

Testnet BOING has no cash value and the chain may be reset.

### Requirements

| | Minimum | Recommended |
|---|---|---|
| CPU | 2 vCPU (x86_64 or arm64) | 4 vCPU |
| Memory | 2 GB | 4 GB |
| Disk | 10 GB SSD | 50 GB SSD (chain data grows) |
| Network | Public IPv4, inbound TCP 4001 | Static IP, stable uptime |
| OS | Linux x86_64, macOS (Apple silicon), Windows x86_64 | Linux server or VM |

There is no node build for Intel Macs; build from source there (Option C). For the command line on Windows, WSL (Ubuntu) is the smoothest route; the commands below then work unchanged.

---

## 2. Install the node

### Option A: Boing Network Hub (easiest, for a desktop or laptop)

The Boing Network Hub desktop app (**version 0.1.33** or newer, from [boing.network/downloads](https://boing.network/downloads)) has a built-in validator dashboard. It downloads the official `testnet-v0.1.25` node from GitHub, checks it against the release checksums, runs it with the right network settings and shows its sync progress, uptime and blocks.

1. Open **Testnet → Validators**, then **Open Validator**.
2. Choose **Install node**, then **Start validator node**. The Hub creates a node key and keeps it in your system's credential store.
3. Wait until **Sync** shows **synced** (see section 3 for how long the first sync takes), fund the Hub wallet (section 5.2), then choose **Register this node**.

Closing the window keeps the Hub and the node running in the tray; **Quit** stops both. The Hub node runs on Linux x86_64, macOS (Apple silicon) and Windows x86_64. The Windows installer is not code-signed yet, so SmartScreen shows a warning: choose **More info → Run anyway**.

A computer that sleeps or loses its connection will miss turns and get jailed (section 5.5). For a validator that stays up, a Linux server with the steps below is the better choice.

### Option B: release binaries (recommended for servers)

Download from the release page: <https://github.com/Boing-Network/boing.network/releases/tag/testnet-v0.1.39>. Each zip holds two programs: `boing-node` (the node) and `boing` (the command-line tool). Rename them after unzipping.

```bash
curl -sSLO https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.39/release-linux-x86_64.zip
unzip release-linux-x86_64.zip
mv boing-node-linux-x86_64 boing-node
mv boing-linux-x86_64 boing
chmod +x boing-node boing
./boing-node --help
```

Other platforms: `release-macos-aarch64.zip` (Apple silicon) and `release-windows-x86_64.zip`. There is no Intel Mac build. There is no `--version` flag; the release tag is the version.

> Do not use releases older than `testnet-v0.1.19`: a fresh node on them stops at block 1188 with a "state root mismatch". `testnet-v0.1.20` is withdrawn.

### Option C: build from source

```bash
# Ubuntu / WSL prerequisites; Rust from https://rustup.rs
sudo apt install -y build-essential pkg-config libssl-dev clang git
git clone https://github.com/Boing-Network/boing.network && cd boing.network
cargo build --release -p boing-node -p boing-cli
cp target/release/boing-node target/release/boing .
```

### Option D: Docker

```bash
git clone https://github.com/Boing-Network/boing.network && cd boing.network
docker build -t boing-node .
```

---

## 3. Run a peer node

A peer node downloads and checks every block but does not produce blocks.

**Step 1. Set the network settings.** These values must match the public nodes; the node applies the rest of the testnet preset itself. The chain id is passed as `--chain-id 6913` in step 2 (setting `BOING_CHAIN_ID=6913` instead works the same).

```bash
export BOING_VALIDATOR_SET=open \
       BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
```

**Step 2. Start the node.** Do not add `--faucet-enable`: only the official faucet node uses it.

```bash
./boing-node --chain-id 6913 \
  --data-dir ./boing-data \
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  --rpc-port 8545
```

Docker equivalent:

```bash
docker run -d --name boing-node --restart unless-stopped \
  -p 4001:4001 -p 127.0.0.1:8545:8545 -v boing-data:/data \
  -e BOING_CHAIN_ID=6913 -e BOING_VALIDATOR_SET=open \
  -e BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 -e BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640 \
  -e BOING_BOOTNODES=/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  boing-node
```

**Step 3. Open the firewall.** Allow inbound **TCP 4001** so other nodes can reach you. Keep **8545** bound to localhost unless you deliberately serve public RPC (then put it behind a proxy with CORS and rate limits).

**Step 4. Confirm it is synced.**

```bash
curl -s -X POST http://127.0.0.1:8545 -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'
```

Compare `head_height` with the same call against `https://testnet-rpc.boing.network/`. When they match, you are synced. With **`testnet-v0.1.26`** or newer the first sync from genesis takes about **20 to 30 minutes** near the US East bootnode (measured: the full chain in under 20 minutes on Linux, about 160 blocks/s on Windows) and roughly **1 to 2 hours** on distant or slow links (estimated). It may pause for a couple of minutes at blocks 1311 to 1317, which hold very large media uploads, then carries on by itself. Older releases fetch one block at a time and take 5 to 24+ hours. `BOING_SYNC_PIPELINE_MAX` sets how many blocks are requested at once (default 32, up to 256; 1 restores the old behaviour). The disk still matters: use an SSD, exclude the data folder from antivirus real-time scanning (Windows Defender), keep the computer awake, and do not put the data folder in OneDrive or Dropbox. Progress is kept across restarts. With `testnet-v0.1.27` a restart reloads the saved chain in about 2 minutes on Windows from a cold disk (about 20 seconds when the files are cached) and 12 to 15 seconds on Linux, logging `Loading saved chain: blocks N of M (P%)` every 5 seconds; older releases took 15 to 20 minutes on Windows. If `head_height` is still **0** after a few minutes, see section 6.

### Fast start from a snapshot

A verified copy of the testnet chain is published daily (about 09:55 UTC) as the rolling pre-release [`snapshot-testnet`](https://github.com/Boing-Network/boing.network/releases/tag/snapshot-testnet). It is about 280 MB and holds chain data only: no keys, node identity or media blobs. Each day's copy is checked before upload (the released node loads it and reaches the tip with matching hashes). With `testnet-v0.1.27` or newer it is the fastest way to start: the node loads it in about 2 minutes on Windows (seconds when the files are cached) and about 15 seconds on Linux, then catches up the blocks since the snapshot. Older releases took about 20 minutes on Windows to load it.

**Trust:** using a snapshot means trusting the publisher for history up to its height. Every later block is verified by your own node, and you can compare `block_hash` and `state_root` in `SNAPSHOT.json` with any public node. Syncing from genesis still works if you prefer it.

Stop the node first, and unpack into a new, empty folder (the archive has no wrapper folder).

**Windows (PowerShell):**

```powershell
cd $HOME\Downloads
curl.exe -LO https://github.com/Boing-Network/boing.network/releases/download/snapshot-testnet/boing-testnet-snapshot.tar.gz
curl.exe -LO https://github.com/Boing-Network/boing.network/releases/download/snapshot-testnet/SNAPSHOT.json
# must print True:
(Get-FileHash .\boing-testnet-snapshot.tar.gz -Algorithm SHA256).Hash.ToLower() -eq (Get-Content .\SNAPSHOT.json | ConvertFrom-Json).sha256
mkdir C:\boing-data; tar -xzf .\boing-testnet-snapshot.tar.gz -C C:\boing-data
.\boing-node-windows-x86_64.exe --chain-id 6913 --data-dir C:\boing-data --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640
```

The first start logs `Loading saved chain: blocks N of M (P%)` every 5 seconds while it reads the snapshot (about 2 minutes on Windows with `testnet-v0.1.27`), then catches up the blocks since the snapshot.

**Linux** (macOS: use `shasum -a 256 -c SHA256SUMS --ignore-missing` and `boing-node-macos-aarch64`):

```bash
curl -LO https://github.com/Boing-Network/boing.network/releases/download/snapshot-testnet/boing-testnet-snapshot.tar.gz
curl -LO https://github.com/Boing-Network/boing.network/releases/download/snapshot-testnet/SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing
mkdir -p ~/boing-data && tar -xzf boing-testnet-snapshot.tar.gz -C ~/boing-data
./boing-node-linux-x86_64 --chain-id 6913 --data-dir ~/boing-data --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640
```

---

## 4. Keep it running

### Run under systemd (Linux)

Save as `/etc/systemd/system/boing-node.service`, adjusting the user and paths:

```ini
[Unit]
Description=Boing testnet node
After=network-online.target
Wants=network-online.target

[Service]
User=boing
WorkingDirectory=/opt/boing
Environment=BOING_CHAIN_ID=6913
Environment=BOING_VALIDATOR_SET=open
Environment=BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400
Environment=BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
Environment=RUST_LOG=info
ExecStart=/opt/boing/boing-node --chain-id 6913 --data-dir /opt/boing/boing-data \
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now boing-node
journalctl -u boing-node -f        # follow the logs
```

### Monitor

```bash
curl -fsS http://127.0.0.1:8545/live      # liveness: fails if the node is down
```

Check regularly that:

- `head_height` keeps pace with the public RPC,
- the node has at least one peer,
- the disk has free space,
- the process is not restarting in a loop.

Alert when `/live` fails. Set `RUST_LOG=debug` temporarily when you need more detail in the logs.

### Upgrade

1. Watch the release page and Discord for a new `testnet-v*` release. Consensus changes take effect at an announced block height, so upgrade **before** that height.
2. Stop the node, replace `boing-node` and `boing`, start it again. Keep the same `--data-dir`; the chain data carries over.
3. Confirm sync again with `boing_health`.

Current required upgrade: `testnet-v0.1.38` before block **340,000** (strict transaction nonces). It also carries the earlier heights: up-front VM gas, Blake3 / hashed-key templates and `blobs_root` at **260,000**, consensus v2 at **280,000**, multisig and the Base bridge at **300,000**. See section 1.

---

## 5. Become a testnet validator (optional)

Testnet validators join by **open registration**: run a synced node, then lock a **100 BOING bond**. No approval is needed. This applies to the testnet only; mainnet beta launches with a single validator and does not accept outside validators yet.

### 5.1 Keys

You need two keys. Keep them separate.

| Key | What it does | Where it lives |
|---|---|---|
| **Owner wallet** | Holds and pays the bond; signs register, deregister, unjail and claim | Boing Express (a dedicated account) |
| **Node key** (`BOING_VALIDATOR_KEY`, 32-byte hex) | Signs blocks and votes | A file only you can read (`chmod 600`) |

Create the node key with **Generate a new node key** in the Express **Validate** tab (it is generated locally and never sent anywhere). Never paste it into chat, a repository or shell history.

### 5.2 Fund the bond

You need **100 BOING** for the bond plus a small fee for the registration transaction (keep about 1 BOING extra per transaction). The faucet gives 20 BOING per address every 24 hours, and allows at most 3 claims per IP address per 24 hours, so either request over six days or ask for a top-up on Discord (operators channel) with your AccountId and node address (`/ip4/<public-ip>/tcp/4001`). The owner wallet must hold the BOING before you register; an unfunded wallet is rejected with `unknown_sender`.

### 5.3 Register

With the Hub (section 2, Option A), choose **Register this node** once the node is synced; it fills the registration form with the node key, and you confirm to pay the bond from the Hub wallet. Otherwise, in **Boing Express → Validate** with the owner wallet:

1. Unlock the wallet on Boing Testnet and open **Validate**.
2. Paste (or generate) the node key, check the node id, then choose **Register validator (100 BOING bond)**.
3. The validator shows as **pending** and joins at the next epoch (every 100 blocks).

Command-line alternative: `boing validator register --node-key-hex <node key>`.

### 5.4 Run in validator mode

Put the settings in an env file, not on the command line:

```bash
# validator.env  (chmod 600; never commit or share)
BOING_CHAIN_ID=6913
BOING_VALIDATOR_SET=open
BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400
BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
BOING_VALIDATOR_KEY=<32-byte node key hex>
```

```bash
set -a; . ./validator.env; set +a
./boing-node --validator --chain-id 6913 --data-dir ./boing-data \
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \
  --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA \
  --rpc-port 8545
```

With systemd, add `EnvironmentFile=/opt/boing/validator.env` and `--validator`. With Docker, add `--env-file validator.env -e BOING_VALIDATOR=1`. Have the node synced and running before your registration's epoch begins.

### 5.5 Stay online

- Miss more than **10%** of your scheduled proposals over the last 1,000 produced blocks and you are **jailed** at the next epoch. Idle periods do not count. Your bond is kept.
- To come back, fix the node, wait out the **500-block** cooldown, then unjail:

```bash
boing validator status --node <node id> --rpc-url https://testnet-rpc.boing.network/
boing validator unjail --dry-run --rpc-url https://testnet-rpc.boing.network/
boing validator unjail --rpc-url https://testnet-rpc.boing.network/
```

### 5.6 Leave

**Deregister** in the Validate tab (or `boing validator deregister`). The bond unlocks after about 100 blocks; then choose **Claim unbond**. Keep the node online until you have left the set.

### 5.7 Duties

- Keep the node online, in sync and reachable on TCP 4001.
- Upgrade before announced activation heights.
- Protect the node key and report a suspected compromise immediately.
- Also [register as an operator](https://boing.network/testnet/register/operator) so your node appears on the leaderboard.

---

## 6. Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| Has peers but height stays at 0 | No chain id set | Start with `--chain-id 6913` (or `BOING_CHAIN_ID=6913`) |
| Height stays at 0; logs show `ping protocol negotiation timed out` and `block_sync_request_failed` | Your network or ISP is filtering traffic to the bootnode | Run the node on a VPS elsewhere, or through a VPN |
| Zero peers, height stays at 0 | Bootnode not reachable, or firewall blocks 4001 | Check the `--bootnodes` value exactly (use the `bootnode.boing.network` DNS form); open outbound and inbound TCP 4001 |
| Stops at block 1188 with "state root mismatch" | Binary older than `testnet-v0.1.19` | Install `testnet-v0.1.39`, then resync |
| Forks or stalls near block 1600 or 1700 | Binary between v0.1.21 and v0.1.23 | Upgrade to `testnet-v0.1.39` |
| Stops at or after block 177,700; logs `block_import: Invalid receipts root: expected ..., computed ...` every 2 s | Release older than `testnet-v0.1.28` (native vesting activates at 177,700) | Install `testnet-v0.1.37` and restart. If it still does not advance, move the data folder away and start from the snapshot (section 3) |
| `Address already in use (os error 98)` | Port 8545 (or 4001) is taken, usually by a second copy of the node (for example the Hub's node and a manual one) | Stop the other copy, or change `--rpc-port` / `--p2p-listen` |
| `data directory ... is already in use by another boing-node process` | A second node was started on the same `--data-dir` (testnet-v0.1.27+ keeps a `LOCK` file there) | Stop the other copy. A Windows node and a Docker container sharing one bind-mounted Windows folder cannot see each other's lock, so never run both on one folder |
| `saved data in ... is inconsistent ...` at startup | The saved state does not match the saved chain tip, usually after two nodes wrote to the same folder or a crash | Stop every node process, move the data folder away, and start with an empty folder or from the snapshot (section 3). Keys are not affected |
| Height disagrees with the public RPC | Different network settings | Make sure `--chain-id 6913` and the three `BOING_*` settings in section 3 match; do not use `--faucet-enable` |
| `Method not found` from RPC | Typo, or params not an array | Method names are case-sensitive; send `"params": []` |
| Chain is not advancing | No transactions on the network | Normal. A faucet request produces a block |
| `unknown_sender` when registering a validator | The owner wallet has never received BOING | Fund it from the faucet first (section 5.2) |
| Windows SmartScreen warns about the Hub installer | The installer is not code-signed yet | Choose **More info → Run anyway** |
| Validator jailed | Node was offline or behind | Section 5.5 |

---

## 7. Quick reference

| Item | Value |
|---|---|
| Network settings | `--chain-id 6913` (or `BOING_CHAIN_ID=6913`) `BOING_VALIDATOR_SET=open` `BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400` `BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640` |
| Node release | `testnet-v0.1.39` · Hub 0.1.45 or newer |
| Bootnode | `/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA` |
| Health | `boing_health` on `http://127.0.0.1:8545` · `GET /live` |
| Validator bond | 100 BOING plus a small fee · epoch every 100 blocks · jail above 10% missed · 500-block cooldown |
| Faucet | 20 BOING per address per 24 h · at most 3 claims per IP per 24 h |
| Releases | <https://github.com/Boing-Network/boing.network/releases> |
| Status | <https://boing.network/status> |
| Help | Discord <https://discord.gg/K3w9nbUw4N> (operators channel) |

**Deeper reading:** [TESTNET-VALIDATOR-GUIDE.md](https://github.com/Boing-Network/boing.network/blob/main/docs/TESTNET-VALIDATOR-GUIDE.md) (full validator reference), [RUNBOOK.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RUNBOOK.md) (operations), [ENVIRONMENT-VARIABLES.md](https://github.com/Boing-Network/boing.network/blob/main/docs/ENVIRONMENT-VARIABLES.md) (every setting).
