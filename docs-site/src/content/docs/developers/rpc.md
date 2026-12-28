---
title: JSON-RPC
description: The public Boing JSON-RPC endpoint, how to discover methods, and the main method groups.
---

## Endpoint

| | |
|--|--|
| URL | `https://testnet-rpc.boing.network/` |
| Transport | HTTPS JSON-RPC `POST /` |
| Gateway | Cloudflare proxy → the `workers/public-rpc-gateway` code running on our own server → the hosted validator |
| Batching | Supported (`jsonrpc_batch_max` reported on network info; commonly **32**) |
| WebSocket | `/ws` with `newHeads` subscribe handshake (see `developer.websocket`) |

### Public RPC rate limits

Per client IP: **600 reads / min**, **30 heavy reads / min** (`boing_getLogs`, `boing_simulateTransaction`, `boing_simulateContractCall`, `boing_getBlob`, `boing_listTokens`, `boing_qaCheck`), **30 submits / min** (`boing_submitTransaction`), **3 faucet requests / min**. Each call in a batch counts. There is no daily request cap. Over a limit you get HTTP 429 or JSON-RPC `-32016` with a retry hint, so set `maxRetries: 2–3` in the SDK client. Operator and governance methods aren't served on the public hostname. For more throughput, [run your own node](/nodes/run-a-node/).

### Daily backup window

The hosted node pauses for about a minute each day around **09:40 UTC** for a backup. Requests in that window can
fail; retry after a minute.

### Finality

Blocks are about **2 s** apart (`target_block_time_secs`). A block is final as soon as it is committed (BFT commit certificate), and the RPC only exposes committed blocks, so once `boing_getTransactionReceipt` returns a receipt, that transaction won't be rolled back. `finalized_height` in `boing_getSyncState` equals `head_height`.

Browser apps that call the RPC directly depend on the gateway's CORS settings. If a browser blocks your requests, route them through a same-origin proxy on your own site.

## Check the network before submitting

Verify chain ID **6913** and the current [activation heights](/protocol/network/). Since block 340,000, the sender must exist and each transaction must use the sender’s next nonce. Recheck the nonce after a failed submission. Before block 420,000, update nodes and replay tools and verify `execution_safety_activation_height` is `420000`.

## Discover what the node implements

Ask the node what it supports instead of hardcoding a method list:

| Method | Returns |
|--------|---------|
| `boing_rpcSupportedMethods` | Sorted string array of implemented `boing_*` names |
| `boing_getRpcMethodCatalog` | Embedded JSON Schema catalog for codegen/docs |
| `boing_getRpcOpenApi` | OpenAPI document |
| HTTP | `GET /openapi.json`, `GET /.well-known/boing-rpc` |

The node implements over 100 `boing_*` methods. [RPC-API-SPEC.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RPC-API-SPEC.md) documents every one of them with exact parameters and results; a test in the node fails if a method is missing from it.

## Method groups (orientation)

| Group | Examples |
|-------|----------|
| Health / tip | `boing_health`, `boing_getSyncState`, `boing_chainHeight`, `boing_getNetworkInfo` |
| Accounts / txs | `boing_getAccount`, `boing_getBalance`, `boing_submitTransaction`, `boing_getTransactionReceipt`, `boing_simulateTransaction` |
| Blocks / logs | `boing_getBlockByHeight`, `boing_getBlockByHash`, `boing_getLogs` |
| Contracts | `boing_getContractCode`, `boing_getContractStorage`, `boing_simulateContractCall` |
| DEX directory | `boing_listDexPools`, `boing_listDexTokens`, `boing_getDexToken` |
| Tokens | `boing_listTokens`, `boing_getTokenMetadata` |
| Media blobs | `boing_getMediaBlobParams`, `boing_getBlob`, `boing_getBlobMeta`, DAS/sample helpers |
| Quality Gate | `boing_qaCheck`, `boing_qaPoolConfig`, `boing_qaPoolList` |
| Governance | `boing_governance*` requires a suitably configured private endpoint |
| Multisig and bridge | `boing_getMultisig`, `boing_getBridgeStatus` |
| Names | `boing_resolveName`, `boing_getNameInfo`, … |
| Vesting | `boing_getVestingSchedule` |
| Staking reward pool | `boing_getStakingRewardPool`, `boing_getStakingRewardPoolSettlement` |
| Operator (auth) | `boing_operatorApplyFeePolicy`, `boing_operatorApplyQaPolicy`, … |

`boing_getNetworkInfo.rpc.not_available` lists capabilities the surface intentionally omits (e.g. `staking_apy`).

## Minimal client sketch

```js
const res = await fetch('https://testnet-rpc.boing.network/', {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({
    jsonrpc: '2.0',
    id: 1,
    method: 'boing_getBalance',
    params: ['0x' + '11'.repeat(32)],
  }),
});
const { result, error } = await res.json();
```

Prefer **`BoingClient`** from `@boing-network/boing-sdk` for retries, typing, and error mapping.

## Full specification

- Spec: [RPC-API-SPEC.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RPC-API-SPEC.md)
- PDF: [RPC-API-SPEC.pdf](https://boing.network/pdfs/RPC-API-SPEC.pdf)
- Tx encoding: [BOING-SIGNED-TRANSACTION-ENCODING.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-SIGNED-TRANSACTION-ENCODING.md)

## Game settlement fields

On nodes built with game support, `boing_getNetworkInfo` returns `instance_id` as decimal chain ID, a colon and the 0x-prefixed hash of block 1. It is null when unavailable. Older nodes may omit it.

For matching transactions in available blocks, `boing_getTransactionReceipt` adds `block_hash`, `block_timestamp`, `sender`, `nonce` (decimal string) and `finalized` (boolean). Contract calls can include `contract` and `attached_value` (decimal base units). These fields are optional. Embedded block receipts retain their existing shape. Check both success and finality, the expected instance, contract, buyer, price and settlement event before crediting a purchase.
