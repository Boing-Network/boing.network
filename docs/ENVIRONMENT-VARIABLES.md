# Environment variables (boing-node, boing-cli, deploy)

Single reference for the `BOING_*` environment variables read by the Rust workspace and the Fly.io image. CLI flags take precedence over the matching variable where both exist (`boing-node --help`). Defaults below are taken from the code; "unset" means the feature is off or the compiled default applies.

> Source of truth is the code. A variable that is added to `crates/` should be added here in the same change.

## Chain identity, signing and activation heights

| Variable | Default | Meaning |
|----------|---------|---------|
| `BOING_CHAIN_ID` | unset (local dev: legacy signatures only) | Chain id. Testnet **6913**, mainnet **6914**. Enables v2 chain-bound signature verification ([BOING-SIGNED-TRANSACTION-ENCODING.md](BOING-SIGNED-TRANSACTION-ENCODING.md)) and is advertised by `boing_getNetworkInfo` / `boing_health.tx_signing`. |
| `BOING_MAINNET_GENESIS_FILE` | unset (use the genesis compiled into the binary from `crates/boing-node/config/genesis.mainnet-6914.json`) | Chain **6914** only: path to a mainnet genesis JSON, for key-ceremony rehearsals. The node logs the file's BLAKE3 hash at startup; compare it with the hash published in the launch announcement. On 6914 the node refuses to start until the genesis has no `CEREMONY:` placeholders and allocates exactly 1B BOING, and it enforces the beta rails (one static validator, `BOING_SYNC_TRUSTED_PEERS` set, slashing / governance txs / Blake3 opcode / bridge / media blobs off, no override of pinned consensus gates). See [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md). |
| `BOING_CHAIN_NAME` | unset | Display name returned by `boing_getNetworkInfo`. |
| `BOING_NETWORK_PRESET` | auto (known chain id => preset) | `none` / `off` / `0` disables the built-in preset (e.g. a private chain that reuses chain id 6913). |
| `BOING_TX_V2_FROM` | testnet history (900) / 0 on new chains | First height at which legacy (domain-less) tx signatures are rejected. |
| `BOING_BLOCK_SIGS_FROM` | testnet history (920) / 0 on new chains | First height whose blocks must carry verified per-tx signatures. |
| `BOING_MICRO_FEES_ACTIVATION_HEIGHT` | none (testnet 6913: preset **1188**, together with a 100 bps execution-gas policy) | Height from which `execution_gas_fee_bps` from the fee policy applies ([OPTIONAL-PRIORITY-FEES.md](OPTIONAL-PRIORITY-FEES.md)). Consensus: needs the height and the policy on every node. |
| `BOING_EQUIVOCATION_SLASH_ACTIVATION_HEIGHT` | none (testnet 6913: preset **1600**; chains without a preset: from genesis) | Height from which consensus-ordered equivocation slashing (`ReportEquivocation`, #125) executes; below it such a tx fails, the mempool refuses it and nodes do not queue reports. Consensus: every node must agree. |
| `BOING_VM_JUMP_STRICT_ACTIVATION_HEIGHT` | none (testnet 6913: preset **1600**; chains without a preset: from genesis) | Height from which a taken `JUMPI` to an out-of-range destination faults and an oversized `NATIVE_TRANSFER` amount reports `NativeAmountExceedsU128` (#147); below it the testnet-v0.1.21 behaviour applies. Consensus: every node must agree. |
| `BOING_QA_CANONICAL_ACTIVATION_HEIGHT` | none (testnet 6913: preset **1700**; other chains: off) | Height from which block execution uses the committed on-chain QA policy (state, not `--qa-registry` / local `qa_pool_config`, which then only affect mempool admission), sends `Unsure` deploys to the on-chain public QA pool (default since testnet-v0.1.24; rejected only if a committed `qa_pool_config` turns public membership off), and caps in-contract `CREATE2` init code at the registry's `max_bytecode_size`. `off` disables. Consensus: every node must agree. |
| `BOING_VM_HARDENING_ACTIVATION_HEIGHT` | none (testnet 6913: preset **1500**; chains without a preset: from genesis) | Height from which the VM hardening rules apply: QA of the runtime bytecode returned by init code, memory-expansion gas, operand stack capped at 1024. CLI: `--vm-hardening-activation-height`. Consensus: every node must agree; below it execution is unchanged. |
| `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT` | unset = **never** | Consensus gate for live `Blake3` VM opcode (`0x20`) and fungible-v3 hashed allowance keys. Unset/`never` keeps the opcode absent. Published as `blake3_opcode_activation_height` (`null` = never) on `boing_health` / `boing_getNetworkInfo`. Product checklist: [BLAKE3-AND-GOVERNANCE-ACTIVATION.md](BLAKE3-AND-GOVERNANCE-ACTIVATION.md). See [AUDIT-61-PROTOCOL-SEMANTICS.md](AUDIT-61-PROTOCOL-SEMANTICS.md). |
| `BOING_NAME_REGISTRY_ACTIVATION_HEIGHT` | disabled | Enables the `.boing` name registry from this height. Testnet 6913 nodes (including fresh syncs) must set **640**. |
| `BOING_NAME_BLOCKS_PER_YEAR`, `BOING_NAME_GRACE_BLOCKS`, `BOING_NAME_COMMIT_MIN_AGE`, `BOING_NAME_COMMIT_MAX_AGE` | `NameRegistryParams::default()` | Name registry timing (blocks). Commit max age must be >= min age. |
| `BOING_P2P_MAX_GOSSIP_MESSAGE_BYTES` | `17825792` (17 MiB; clamped 64 KiB..256 MiB) | Largest gossipsub frame accepted/published. libp2p's default is 64 KiB, which cannot carry a full block (`max_txs_per_block` = 1000) or a typical inline media blob. Consensus may allow up to **256 MiB** (PHASE7); large Puts still need block-sync / sidecar paths — gossip alone is not enough. Peers still on 64 KiB drop larger frames, so roll the new build to all nodes before relying on big frames. |
| `BOING_P2P_BLOCK_SYNC_MAX_RESPONSE_BYTES` | `536870912` (512 MiB; clamped 10 MiB..2 GiB) | Largest block-sync response (one block, CBOR) this node accepts when it requests a block. libp2p's default of 10 MiB stalls a fresh testnet node at block 1312 (blocks 1313..1316 carry up to ~160 MiB of `PutBlob` data). Receive side only; not consensus. |
| `BOING_P2P_BLOCK_SYNC_MAX_REQUEST_BYTES` | `65536` (64 KiB; clamped 1 KiB..1 MiB) | Largest block-sync *request* this node accepts (hash/height enum is tiny; the cap stops a peer from forcing a large allocation on the request path). |
| `BOING_P2P_BLOCK_SYNC_TIMEOUT_SECS` | `120` (clamped 10..3600) | How long one block-sync request may take before it fails (libp2p's default is 10 s, too short for the large testnet blocks). Not consensus. |
| `BOING_SYNC_TRUSTED_PEERS` | unset (sync from any connected peer) | Comma-separated libp2p peer ids (base58). When set, block-sync (catch-up) requests go only to these peers and responses from anyone else are dropped; an invalid id aborts startup. **Set this on every mainnet node to the validator / bootnode peer ids:** below the consensus v2 height (`BOING_CONSENSUS_V2_FROM`) catch-up blocks carry no commit certificate and the header `proposer` is unsigned, so an untrusted peer can answer a sync request with a fabricated next block. From the v2 height a synced block needs a commit certificate that verifies against the node's validator set, so this becomes defense in depth. On chain id 6914 (mainnet beta) a P2P node **refuses to start** when it is unset. Not consensus. |
| `BOING_CONSENSUS_V2_FROM` | `0` on mainnet (6914) and on chains without a network history; unset (legacy consensus) on the public testnet | First block height decided by **consensus v2** (security review 2026-11): view-bound prepare / commit votes, a lock on the highest prepare certificate, signed proposals with timeout certificates, and a commit certificate stored with every block and served to syncing peers over `/boing/commit-cert/1`. From this height synced blocks import only with a valid commit certificate (no trust in the serving peer), legacy block gossip and `(round, hash)` votes are ignored, and `ReportEquivocationV2` (tx index 43) slashes v2 double votes. `off` disables it. **Consensus:** every validator must use the same value; on chain 6914 it is pinned and cannot be overridden. |
| *(file)* `<data-dir>/p2p_identity.key` | generated on first start | Not an env var: the node's libp2p keypair (protobuf, mode 0600 on Unix). Keeps the peer id stable across restarts. A corrupt file stops startup instead of being replaced; move it aside to get a new peer id. Nodes without `--data-dir` persistence still get a new peer id each start. |
| `BOING_P2P_GOSSIP_MAX_MSGS_PER_SEC_PER_PEER`, `BOING_P2P_GOSSIP_MAX_BYTES_PER_SEC_PER_PEER` | `500`, `67108864` (`0` = unlimited) | Per-peer token buckets (burst = 2 s) on gossip received from a forwarding peer; excess is dropped (`Ignore`, not relayed, log `gossip_peer_rate_limited`). |
| `BOING_P2P_PEER_SCORING` | on (`0`/`false`/`off` disables) | Gossipsub peer scoring + application-level validation: undecodable / badly signed gossip is `Reject`ed (not relayed) and lowers the sender's score (graylist at -80). Mesh-delivery and IP-colocation penalties are off. |
| `BOING_RECEIPT_RETENTION_BLOCKS` | `1000000` (`0` = keep all) | In-memory receipt window. Older receipts stay in the on-disk store but `boing_getTransactionReceipt` returns `null` for them; startup loads only the window. Pruned every 256 blocks. Published as `receipt_retention_blocks` (`null` = unbounded) in `boing_health` / `boing_getNetworkInfo`. |
| `BOING_MIN_WALLET_VERSION` | `0.1.18` | Advisory `client_hints.min_wallet_version` in `boing_health` / `boing_getNetworkInfo` (oldest Boing Express release that signs correctly and shows height-aware 18-decimal amounts). Never enforced. |
| `BOING_RECOMMENDED_WALLET_VERSION` | `0.1.26` | Advisory `client_hints.recommended_wallet_version`. |
| `BOING_RECOMMENDED_SDK_VERSION` | `0.5.41` | Advisory `client_hints.recommended_sdk` (`@boing-network/boing-sdk`). Update when a new SDK is published. |
| `BOING_DAS_CACHE_MAX_BYTES` | `67108864` (64 MiB; `0` disables) | Byte budget of the in-memory LRU of chunked blob bundles used by `boing_getBlobDasSample`, `boing_getBlobDasLightClientBatch` and `boing_verifyBlobDasSuccinctProof`. Blobs are content-addressed so entries never go stale; removed/expired blobs still return `null`. |
| `BOING_PERSIST_MAX_STATE_BYTES` | `34359738368` (32 GiB) | Refuse to load an `accounts.bin` larger than this (other local persistence files have fixed caps: 64 MiB per-height/meta, 256 MiB per block, 512 MiB registries). Decoding is byte-limited so a corrupt data dir fails fast instead of exhausting memory. |
| `BOING_STORAGE_TREE_V2_ACTIVATION_HEIGHT` (CLI `--storage-tree-v2-activation-height`) | unset = **off** (testnet 6913: preset **1500**) | Consensus gate: from this height per-contract storage trees route on all 256 key bits (closes the 64-bit-prefix collision). **All nodes must agree; set only in the future.** Published as `storage_tree_v2_activation_height` (`null` = not configured) in `boing_health` / `boing_getNetworkInfo`. See [STORAGE-TREE-V2-ACTIVATION.md](STORAGE-TREE-V2-ACTIVATION.md). |
| `BOING_ACCOUNT_TREE_V3_ACTIVATION_HEIGHT` (CLI `--account-tree-v3-activation-height`) | unset = **off** (testnet 6913: preset **1500**) | Consensus gate: from this height the global account tree routes on all 256 key bits (closes the 64-bit-prefix collision between account ids, audit #61 item 30). **All nodes must agree; set only in the future.** See [ACCOUNT-TREE-V3-ACTIVATION.md](ACCOUNT-TREE-V3-ACTIVATION.md). |
| `BOING_GOVERNANCE_CONSENSUS_TX_ACTIVATION_HEIGHT` | unset = **never** | Consensus gate for governance propose/vote/cooling **TransactionPayload** indices **37–39**. Unset/`never`/`off` keeps them rejected. Published as `governance_consensus_tx_activation_height` (`null` = never) on `boing_health` / `boing_getNetworkInfo`. See [GOVERNANCE-CONSENSUS-TX-ACTIVATION.md](GOVERNANCE-CONSENSUS-TX-ACTIVATION.md) and [BLAKE3-AND-GOVERNANCE-ACTIVATION.md](BLAKE3-AND-GOVERNANCE-ACTIVATION.md). |
| `BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT` | unset = **never** | Consensus gate for stake-mode liveness slash (`ReportLiveness`, index **40**). Unset/`never`/`off` keeps it rejected (safe default). Published as `liveness_slash_activation_height` (`null` = never). See [LIVENESS-SLASH-ACTIVATION.md](LIVENESS-SLASH-ACTIVATION.md). |
| `BOING_BRIDGE_ACTIVATION_HEIGHT` (CLI `--bridge-activation-height`) | unset = **never** | Consensus gate for inventory-free Boing ↔ Base bridge (`BridgeLockToBase` **41**, `BridgeClaimFromBase` **42**). Unset/`never`/`off` keeps them rejected. Needs the chain id (`BOING_CHAIN_ID`); each Boing chain bridges only with its paired Base chain (6914 ↔ 8453, others ↔ 84532). Published as `bridge_activation_height` (`null` = never). See [BOING-BASE-BRIDGE.md](BOING-BASE-BRIDGE.md). |
| `BOING_MEDIA_BLOBS_ACTIVATION_HEIGHT`, `BOING_MEDIA_BLOBS_PHASE7_CAP_ACTIVATION_HEIGHT`, `BOING_MEDIA_BLOBS_BLS_COMMITTEE_FLIP_HEIGHT`, `BOING_BLOBS_ROOT_HEADER_ACTIVATION_HEIGHT`, `BOING_BLOB_ACL_ACTIVATION_HEIGHT` | see [BOING-L1-MEDIA-BLOBS.md](BOING-L1-MEDIA-BLOBS.md) | Media-blob phase gates. Testnet 6913 presets: blobs **1200**, Phase 7 cap **1306** (consensus). `BOING_BLOB_ACL_ACTIVATION_HEIGHT` (live 1317) is not consensus (HTTP blob download privacy only) and is not in the preset. |

## Validators and consensus

| Variable | Default | Meaning |
|----------|---------|---------|
| `BOING_VALIDATOR_KEY` | unset | Node/validator Ed25519 secret (hex). Prefer a secret store; never commit it. (`--validator-key`.) |
| `BOING_VALIDATORS` | preset anchors on known networks | Comma-separated validator ids. |
| `BOING_VALIDATOR_SET` | `static` | `static`, `stake` or `open`. |
| `BOING_LEADER_ELECTION` | `round_robin` | `round_robin` or `vrf`. |
| `BOING_ALLOW_STUB_VRF` | unset → **deny** unless `BOING_RATE_PROFILE=dev` | Explicit `1`/`true` allows 32-byte BLAKE3 stub VRF proofs; `0`/`false` denies. When unset, stubs are allowed **only** under `BOING_RATE_PROFILE=dev`. Public / mainnet-profile nodes reject stubs so only ECVRF verifies (audit L3 / #61 item 36). |
| `BOING_STAKE_VALIDATOR_ACTIVATION_HEIGHT`, `BOING_STAKE_VALIDATOR_TOP_N` (21), `BOING_STAKE_VALIDATOR_EPOCH_LEN`, `BOING_STAKE_VALIDATOR_MIN_STAKE` | see `validator_config.rs` | Stake-weighted set parameters. |
| `BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT` | required for `open` mode | Height at which open registration starts. Testnet 6913 nodes (including fresh syncs) must set `BOING_VALIDATOR_SET=open` and **400**. |
| `BOING_OPEN_VALIDATOR_BOND`, `_DEREGISTER_DELAY`, `_EPOCH_LEN`, `_MAX`, `_LIVENESS_WINDOW`, `_MISS_THRESHOLD_BPS`, `_MIN_SAMPLES`, `_JAIL_COOLDOWN` | `OpenValidatorParams::default()` | Open-validator economics and liveness/jailing. |
| `BOING_OPEN_VALIDATOR_FALLBACK_MS` | `3000` | Fallback proposer timeout (ms). |

## RPC, mempool and abuse limits

| Variable | Default | Meaning |
|----------|---------|---------|
| `BOING_RATE_PROFILE` | `mainnet` | `dev` relaxes JSON-RPC and mempool limits (also `--dev-rate-limits`). Explicit `mainnet` wins over the flag. |
| `BOING_RPC_MAX_BODY_MB` | `8` (min 1) | Max JSON-RPC request body. |
| `BOING_RPC_MAX_BATCH` | `32` (hard cap 256) | Max requests in a JSON-RPC batch. |
| `BOING_RPC_WS_MAX_CONNECTIONS` | `512`; `0` = unlimited | Max concurrent `GET /ws` connections. |
| `BOING_RPC_READY_MIN_PEERS` | unset | `GET /ready` returns 503 below this many connected peers. |
| `BOING_RPC_CORS_EXTRA_ORIGINS` | unset | Extra comma-separated browser origins allowed by CORS. |
| `BOING_RPC_CORS_ALLOW_LOCALHOST` | unset (off) | `1`/`true`: include loopback origins (`localhost` / `127.0.0.1` common ports) in the node CORS allowlist. Also enabled automatically when **`BOING_RATE_PROFILE=dev`**. Public / mainnet-profile nodes omit localhost by default. |
| `BOING_RPC_TRUST_FORWARDED` | unset (off) | `1`/`true`: rate-limit buckets use the first `X-Forwarded-For` address instead of the TCP peer. Only enable behind a proxy you control that overwrites the header; otherwise clients can spoof their bucket. |
| `BOING_MEMPOOL_MAX_TXS` | `10000` | Global pending-tx cap (per-sender cap: 16 on the `mainnet` rate profile, 64 on `dev`; override with `--pending-txs-per-sender`; free-tx cap 4 per sender). |
| `BOING_OPERATOR_RPC_TOKEN` | unset | Shared secret for operator-only RPC methods (header `X-Boing-Operator`). **When unset, operator methods are rejected (fail-closed, `-32057`) and the node logs a startup warning - set it on any node where you need these methods.** **Mainnet (`BOING_CHAIN_ID=6914`): the node refuses to start without it.** Breaking change: earlier releases treated unset as open on testnet / devnet. Compared in constant time. Generate with `openssl rand -hex 32` and store it as a secret: `fly secrets set` on Fly, `.env` (mode 600) for `tools/*docker-compose.yml`, the systemd `EnvironmentFile`, or the `boing-node-operator` Secret in the Kubernetes example. |
| `BOING_ORIGIN_GATE_TOKEN` | unset | Companion HTTP gate for the validator origin. **When set**, every HTTP request except Fly health `GET\|HEAD /live` (`/live.json`) must send matching `X-Boing-Origin-Gate` or the node returns **401**. Leave unset to keep open `*.fly.dev` HTTP. The **public gateway** (`testnet-rpc`) sets the same Worker secret and attaches the header on its single-hop Fly upstream. Cloudflare Access on `origin-testnet.boing.network` is break-glass only (not the hot path). Compared in constant time. |
| `BOING_BLOB_GET_REQUIRE_AUTH` | auto | `1`/`true` forces on; `0`/`false` forces off. When **unset**, enables if `BOING_BLOB_DOWNLOAD_TOKENS` is non-empty **or** `BOING_BLOB_ACL_ACTIVATION_HEIGHT` is set (aligns `boing_getBlob` / `boing_getBlobDasSample` / `boing_getBlobDasLightClientBatch` with private HTTP downloads). |
| `BOING_BLOB_DOWNLOAD_TOKENS` | unset | Comma-separated shared secrets accepted by `GET /v1/media/blob`. |
| `BOING_FAUCET_MAX_PER_MINUTE` | `30` (`0` = unlimited) | Testnet faucet rate limit (faucet itself needs `--faucet-enable`; **never on mainnet** - the faucet key is public; with chain id 6914 `--faucet-enable` makes the node refuse to start). |
| `BOING_FAUCET_COOLDOWN_SECS` | `86400` (24 h; `0` = disabled) | Per-address faucet cooldown (`boing_faucetRequest`). |
| `BOING_FAUCET_MAX_PER_HOUR` | `120` (`0` = unlimited) | Node-wide faucet budget per rolling hour: bounds farming with many fresh addresses. |
| `BOING_DEX_TOKEN_METADATA_SCAN_BLOCKS`, `BOING_DEX_DISCOVERY_MAX_RECEIPT_SCANS` (`0` = unlimited), `BOING_DEX_TOKEN_DECIMALS_JSON`, `BOING_CANONICAL_NATIVE_CP_POOL`, `_DEX_FACTORY`, `_AMM_LP_VAULT`, `_LP_SHARE_TOKEN`, `_DEX_LEDGER_ROUTER_V2`, `_DEX_LEDGER_ROUTER_V3`, `_DEX_MULTIHOP_SWAP_ROUTER` (all `BOING_CANONICAL_NATIVE_*`; 32-byte hex AccountIds) | see `native_dex_discovery.rs` | Native DEX discovery RPC tuning / overrides. |
| `BOING_DEVELOPER_REPOSITORY_URL`, `BOING_DEVELOPER_RPC_SPEC_URL`, `BOING_DEVELOPER_DAPP_DOC_URL`, `BOING_EXPLORER_URL`, `BOING_FAUCET_URL`, `BOING_CHAIN_DISPLAY_NAME` | repo / boing.network defaults | Hints returned in `boing_getNetworkInfo.end_user` / `.developer`. |

## CLI and tooling

| Variable | Used by | Meaning |
|----------|---------|---------|
| `BOING_SECRET_HEX` | `boing-cli` | Signer secret when `--secret-hex` is not given. Prefer a file/secret manager over shell history. |
| `BOING_OPERATOR_RPC_TOKEN` | `boing-cli qa apply` | Same token as the node. |
| `BOING_WRITE_POOL_VECTORS` | `boing-cli` tests | Rewrite generated pool vector files. |
| `BOING_STRICT_CP_POOL_CREATE2` | example `verify_canonical_cp_pool_create2_drift` | `1` = exit non-zero on drift. |
| `BOING_REPLAY_BLOCKS` | `testnet_replay` test | Path to a block JSONL fixture. |
| `BOING_BENCH_ACCOUNTS`, `BOING_BENCH_ITERS`, `BOING_BENCH_TOUCH` | benches | See [PERFORMANCE.md](PERFORMANCE.md). |

## Fly.io image (`deploy/fly/entrypoint.sh`)

`BOING_DATA_DIR` (`/data`), `BOING_P2P_LISTEN` (`/ip4/0.0.0.0/tcp/4001`), `BOING_RPC_PORT` (`8545`), `BOING_VALIDATOR` (`0`/`1`), `BOING_FAUCET_ENABLE` (`1` enables `--faucet-enable`), `BOING_BOOTNODES` (secret) and `BOING_EXTRA_BOOTNODES`, `BOING_PENDING_TXS_PER_SENDER` (`--pending-txs-per-sender`). See [FLY-IO.md](FLY-IO.md).

## Default ports

JSON-RPC / WebSocket: **8545** (`--rpc-port`), libp2p: **4001/tcp** (Fly image; `--p2p-listen`). Liveness: `GET /live` (`/live.json`), readiness: `GET /ready` (`/ready.json`); JSON-RPC health: `boing_health`. Also `GET /openapi.json` and `GET /.well-known/boing-rpc`.
