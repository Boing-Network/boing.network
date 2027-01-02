# Upgrade / restart public RPC node

The production testnet endpoint is `https://testnet-rpc.boing.network/`. Cloudflare Tunnel connects to our local gateway, which uses explicit `RPC_BACKENDS`. Keep the public hostname out of the backend list to avoid recursion.

### Before the change

1. **Note current height:** `npm run check-testnet-rpc` with **`BOING_RPC_URL`**, or `curl` **`boing_chainHeight`**.
2. **Build from the commit** you intend to ship: `cargo build --release -p boing-node` (or CI).
3. **Run tests** on that tree: `cargo test` (and `boing-sdk` **`npm test`** if RPC or SDK behavior changed).

### Upgrade the host

1. Retain the previous image or binary and configuration. Verify a recoverable data snapshot and confirm the chain ID, activation heights, origin gate and storage paths.
2. Test the new binary against an isolated non-signing node. Never run two signers with the same key.
3. Stop the old process cleanly. Start the replacement with the same persistent storage and approved configuration. Check the node’s `/live` endpoint and the gateway before accepting traffic.

### After the change (from the internet)

1. **`npm run preflight-rpc`** (or **`check-testnet-rpc`**) with **`BOING_RPC_URL=https://testnet-rpc.boing.network/`**.
2. **`boing_getNetworkInfo`** — confirm **`chain_id` 6913**.
3. Smoke methods you rely on ([RPC-API-SPEC.md](RPC-API-SPEC.md)).
4. HTTP **530** / **1033** → check DNS, tunnel connectivity and node `/live` ([RUNBOOK.md](RUNBOOK.md) §8.3).

### Rollback

Keep the previous binary / image tag; restore and restart; re-run after-change checks.

### Repo CI parity

`.github/workflows/boing-sdk-rpc-integration.yml` runs `check-testnet-rpc`, SDK verify, indexer tick, and related smokes against a local node on **8545**. Match that flow on staging when possible.
