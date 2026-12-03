# Deploy registry indexer (Cloudflare Worker)

Materializes **every contract deploy** (`ContractDeploy*`) seen on a Boing chain into **D1**, using
`boing-sdk` helpers that match node address rules (nonce-derived + CREATE2 + init-code).

**Canonical spec (API, D1 keys, migrations, ops):** [../../docs/HANDOFF_Universal_Contract_Deploy_Indexer.md](../../docs/HANDOFF_Universal_Contract_Deploy_Indexer.md).

**D1 migrations:** `migrations/0001_contract_deployments.sql` (tables + base indexes), `migrations/0002_indexes_and_telemetry.sql` (indexes on `tx_id_hex`, `sender_hex`; `last_sync` telemetry is written by the Worker, not SQL).

## Endpoints

| Method | Path | Description |
|--------|------|-------------|
| GET | `/health` | Liveness JSON. Optional **`?deep=1`** runs a trivial D1 query (`db: true` / `503`). |
| GET | `/v1/status` | Ingest cursor, chain tip, **blocks pending**, effective config, and **`lastSync`** (last cron/sync duration, rows inserted, error if any). |
| GET | `/v1/deployments?limit=&cursor=` | Paginate rows (`cursor` = last `id` from previous page; default `0`). |
| GET | `/v1/deployments/by-tx/{0x…64}?limit=` | All indexed deploy rows for a transaction id (CREATE2 edge cases can return **2** rows). |
| GET | `/v1/deployments/by-block/{height}?limit=` | Deploy rows in a block (ordered by `tx_index`). |
| GET | `/v1/deployments/by-sender/{0x…64}?limit=&cursor=` | Paginate by `sender_hex` (cursor = last `id`). |
| GET | `/v1/deployments/stream?since_id=` | **SSE** stream of new rows + `ping` when idle (~2.5s); **~100ms** between polls when rows are flowing. |
| GET | `/v1/contract/{0x…64}` | Lookup one deployment row by predicted contract account id. |
| POST | `/v1/sync` | Run **one bounded** ingest pass (same limits as cron). Requires `DEPLOY_REGISTRY_SYNC_SECRET` and header `Authorization: Bearer <secret>`. Configure with `npm run secret:sync`. |

## Sync model

- **Cron** (default: every minute) advances **`next_height`** in D1 and ingests up to **`DEPLOY_REGISTRY_MAX_BLOCKS_PER_TICK`** blocks per tick.
- **Oversize blocks:** if the RPC gateway rejects a block as over its response cap (Upstream RPC response too large / exceeded gateway limit), that height is **skipped and recorded** (D1 ingest_state.skipped_blocks, newest 500, shown in /v1/status as skippedBlocks) so the cursor does not stall. Transient failures (5xx, timeouts, truncated responses) never skip: the cursor holds at that height and the next tick retries. The cursor row is written only when it changes.
- **Reorgs:** the hashes of the newest 128 indexed heights are kept in `ingest_state.recent_hashes`. Each tick first re-reads the newest one; if the chain now has a different block there, the worker walks back (up to 16 probes per tick, continuing next tick) to the last matching height, **deletes `contract_deployments` rows from the first stale height up**, and moves `next_height` there so the new branch is indexed. A fetched block whose `parent_hash` contradicts the indexed block below it stops the tick at that height. Rewinds show up as `reorg` in `last_sync` (`/v1/status`). Deleted rows free their `id`s, so clients paging by `id` or following the SSE stream should treat the registry as eventually consistent near the tip. Reorgs deeper than the 128 remembered heights need a manual reset of `next_height`.
- Each tick fetches blocks in JSON-RPC batches of up to **`DEPLOY_REGISTRY_PARALLEL_FETCHES`** **`boing_getBlockByHeight`** calls (one gateway request per batch; it falls back to one call per height if a batch fails), then **batches D1 inserts** (up to 100 statements per `batch()` round-trip) for all deploy rows in those blocks.
- **Push-style clients** should open **`/v1/deployments/stream`** or subscribe to the node's WebSocket **`newHeads`** stream (`GET /ws`) and refetch **`/v1/deployments`** after each head.
- **Catch-up:** tune **`DEPLOY_REGISTRY_MAX_BLOCKS_PER_TICK`** / **`DEPLOY_REGISTRY_PARALLEL_FETCHES`**, or call **`POST /v1/sync`** in a loop (with auth) to drain backlog faster than cron alone.

## Setup

1. `npm install`
2. Create D1: `npx wrangler d1 create boing-deploy-registry`
3. Put `database_id` into `wrangler.toml`
4. `npx wrangler d1 migrations apply boing-deploy-registry --local` (and **`--remote`** before/after `wrangler deploy` for production)
5. Optional: `npm run secret:sync` — sets **`DEPLOY_REGISTRY_SYNC_SECRET`** for **`POST /v1/sync`**
6. `npm run dev` — set `DEPLOY_REGISTRY_RPC_URL` if not using `[vars]` in `wrangler.toml`

## Environment (summary)

| Name | Role |
|------|------|
| `DEPLOY_REGISTRY_RPC_URL` | Boing JSON-RPC base URL |
| `DEPLOY_REGISTRY_FROM_HEIGHT` | First block height (inclusive) |
| `DEPLOY_REGISTRY_MAX_BLOCKS_PER_TICK` | Max blocks per cron / sync (≤256) |
| `DEPLOY_REGISTRY_PARALLEL_FETCHES` | `getBlockByHeight` calls per JSON-RPC batch (1–16) |
| `DEPLOY_REGISTRY_SYNC_SECRET` | **Secret** — bearer token for **`POST /v1/sync`** |

## Trust / scope

This index is **existence-only** (contracts whose deploy txs appear in blocks you successfully fetched). It is **not** a token safety or spam filter.
