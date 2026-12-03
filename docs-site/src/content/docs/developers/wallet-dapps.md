---
title: Wallet & dApps
description: Connect via window.boing, submit Boing-native transactions, and avoid EVM assumptions.
---

## Provider

**Boing Express** injects **`window.boing`**. It is a Boing-native provider (32-byte AccountIds, Ed25519). It does **not** execute EVM transactions; cross-chain EVM UX lives on Finance where applicable.

New to Boing? Start with the step-by-step [Build a game or web app](/developers/build-a-game/) guide. This page is the short reference.

No extension? Browsers without Boing Express (mobile, Safari, Firefox) can use the boing.express **web wallet** through a popup: `createBoingWebWalletProvider({ chainId: '0x1b01' })` from the SDK returns a provider with the same `request()` interface. Use it only when `window.boing` is missing.

Typical dApp flow:

1. Detect `window.boing`.
2. Request accounts with `boing_requestAccounts` (full provider API: [WALLET_CONNECTION_AND_API.md](https://github.com/Boing-Network/boing.express/blob/main/docs/WALLET_CONNECTION_AND_API.md)).
3. Build payload with `@boing-network/boing-sdk`.
4. Simulate with `boing_simulateTransaction` / `boing_simulateContractCall` when useful.
5. Submit via the wallet (`boing_sendTransaction` path) so the user signs locally.

## Wallet methods

| Method | Params | Returns |
|--------|--------|---------|
| `boing_requestAccounts` | `[]` | `[address]` (32-byte hex) after the user approves |
| `boing_chainId` / `boing_switchChain` | `[]` / `[{ chainId: '0x1b01' }]` | chain id hex / `null` |
| `boing_signMessage` | `[message, address]` | `0x` + 128 hex Ed25519 signature over **BLAKE3(message bytes)** |
| `boing_sendTransaction` | `[txObject]` | `{ tx_id, tx_hash }` (use `tx_id` for receipts) |
| `boing_signTransaction` | `[txObject]` | signed tx hex (you submit it) |

`txObject.type` is one of `transfer` (`to`, `amount` in base units), `contract_call` (`contract`, `calldata`, `access_list`), `contract_deploy_meta`, `contract_deploy_purpose`, `batch`, `bond` or `unbond`. Omit `nonce` and the wallet fills it in. Bare `contract_deploy` is rejected.

## Sign in with Boing

`boing_signMessage` proves a player owns an address. Include a single-use nonce from your server in the message, then verify on the server with Ed25519 over BLAKE3 of the message's UTF-8 bytes. The account id is the public key. Full client and server code: [Build a game or web app § Sign in](/developers/build-a-game/#3-sign-in-with-boing-prove-wallet-ownership).

## Chain binding

Signing is chain-id aware (v2 domain). Wrong chain id or stale wallet builds produce opaque failures — honor `client_hints.min_wallet_version` (**0.1.18**+).

## CORS

If the browser talks to `https://testnet-rpc.boing.network/` directly, preflight must succeed. Many Boing apps use same-origin proxies (Observer `/api/rpc`, website Functions) to avoid CORS friction.

## Mainnet guardrails

Express keeps mainnet **off** until a distinct mainnet RPC URL is configured. Nodes on the planned mainnet chain **6914** refuse to start without operator RPC auth and never enable the faucet.
