---
title: Build a game or web app
description: End-to-end guide for adding Boing to a web app or game. Covers wallet connect, sign-in, balances, player transactions, server payouts, finality and limits.
---

This page takes you from nothing to a working integration on the public testnet (chain id **6913**). It covers the jobs most apps and games need, in the order you usually build them:

1. [Pick an architecture](#1-pick-an-architecture)
2. [Connect the player's wallet](#2-connect-the-players-wallet)
3. [Sign in with Boing](#3-sign-in-with-boing-prove-wallet-ownership) (prove a player owns an address)
4. [Read balances and state](#4-read-balances-and-state)
5. [Let the player send a transaction](#5-let-the-player-send-a-transaction)
6. [Send transactions from your server](#6-send-transactions-from-your-server) (payouts, minting)
7. [Wait for confirmation](#7-wait-for-confirmation-and-finality)
8. [Plan for limits](#8-limits-to-plan-for)

For tokens, NFTs and in-game items, see [Tokens, NFTs & game items](/developers/tokens-and-items/).

:::caution[Testnet today, mainnet later (no date set)]
The core examples target the public testnet. Check node and SDK support before using the newer marketplace helpers. The testnet **may be reset**, which wipes balances, tokens and contracts, and nothing on it carries over to mainnet. Keep your deploy steps scripted so you can redeploy, and store contract addresses in config rather than code. The mainnet beta (chain id **6914**) is postponed, with no launch date set. Its RPC URL is not published yet, and some features (for example [media blobs](/protocol/media-blobs/)) are off in the beta.
:::

:::note[Boing is not EVM]
Accounts are **32-byte Ed25519 public keys** (`0x` + 64 hex characters), not 20-byte addresses. Contracts run on the Boing VM, and calldata is Boing-native, not Solidity ABI. MetaMask, ethers and viem signers don't work with Boing accounts. Use Boing Express and `@boing-network/boing-sdk`.
:::

## 1. Pick an architecture

| Piece | Where it runs | What it does | Tools |
|-------|---------------|--------------|-------|
| **Reads** (balances, items, receipts) | Anywhere that can make an HTTPS POST: browser, game client, game server | JSON-RPC over HTTPS | SDK `BoingClient`, or raw `fetch` / `HTTPRequest` / `UnityWebRequest` |
| **Player-signed actions** (pay, trade, deposit) | Browser or webview, with Boing Express | The player approves in their wallet. Your app never sees their key. | `window.boing` (extension) or the SDK web wallet popup |
| **Sign-in** | Browser signs, your server verifies | Proves the player owns an address | `boing_signMessage` + Ed25519 verify |
| **Server-signed actions** (payouts, minting items) | Your backend, never the game client | Your server holds a key and signs transactions | SDK in Node 18+ (`submit*WithSimulationRetry`) |

**Engines without JavaScript (Godot, Unity, Unreal):** for **Unity, Godot (C#) and .NET servers**, use the [C# SDK](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk-dotnet). Install it with `dotnet add package BoingNetwork.Sdk`. It covers reads, wallet sign-in verification, signing, a serialized sender for payouts, template deploys, and item and token helpers. For other engines, reads are plain JSON-RPC, and you can either run a small Node service with the TypeScript SDK next to your game server or sign natively by following [Sign without the SDK](/developers/sign-without-sdk/). Rust crates also exist (`boing-primitives`).

**Never ship a signing key in a game client.** Anything in the client can be extracted. Keep keys on the server and expose narrow endpoints such as `POST /payout`, with your own limits.

## 2. Connect the player's wallet

Install the SDK (ESM, Node 18+ or any modern bundler):

```bash
npm install @boing-network/boing-sdk@^0.8.0
```

Boing Express (the browser extension) injects `window.boing`. Browsers without the extension, such as mobile, Safari and Firefox, can use the **web wallet** at `boing.express` through a popup. The SDK gives both the same EIP-1193-style `request()` interface:

```ts
import {
  createBoingWebWalletProvider,
  connectInjectedBoingWallet,
  BOING_TESTNET_CHAIN_ID_HEX, // '0x1b01' (6913)
} from '@boing-network/boing-sdk';

// Prefer the extension; fall back to the boing.express web wallet (popup).
function getBoingProvider() {
  const injected = (globalThis as any).boing;
  if (injected?.request) return injected;
  return createBoingWebWalletProvider({ chainId: BOING_TESTNET_CHAIN_ID_HEX });
}

// Call from a click handler (the web wallet opens a popup).
async function connect() {
  const provider = getBoingProvider();
  const { accounts, chainIdHex } = await connectInjectedBoingWallet(provider);
  if (chainIdHex !== BOING_TESTNET_CHAIN_ID_HEX) {
    await provider.request({ method: 'boing_switchChain', params: [{ chainId: BOING_TESTNET_CHAIN_ID_HEX }] });
  }
  return { provider, address: accounts[0] }; // 0x + 64 hex
}
```

Listen for `accountsChanged` and `chainChanged` with `provider.on(...)` so you can update your UI when the player switches accounts.

Wallet methods: `boing_requestAccounts`, `boing_accounts`, `boing_chainId`, `boing_switchChain`, `boing_signMessage`, `boing_signTransaction`, `boing_sendTransaction`. The `eth_requestAccounts` and `personal_sign` aliases exist for older code. The full provider API is in [WALLET_CONNECTION_AND_API.md](https://github.com/Boing-Network/boing.express/blob/main/docs/WALLET_CONNECTION_AND_API.md).

## 3. Sign in with Boing (prove wallet ownership)

`boing_requestAccounts` tells you which address the player *says* they have. To link an address to a game account, have the player sign a one-time message, then verify the signature on your server.

**Signature format:** Boing Express signs **Ed25519 over BLAKE3(message bytes)**. The message is UTF-8 text, or raw bytes if you pass a `0x`-prefixed hex string. The account id *is* the Ed25519 public key, so no extra key lookup is needed. The signature comes back as `0x` + 128 hex characters.

Client:

```ts
// 1. Get a fresh nonce from your server (single use, short expiry).
const { nonce } = await fetch('/auth/nonce').then((r) => r.json());

// 2. Ask the wallet to sign a human-readable message that includes it.
const message = `Sign in to My Game\nAddress: ${address}\nNonce: ${nonce}`;
const signature = await provider.request({
  method: 'boing_signMessage',
  params: [message, address],
});

// 3. Send address + message + signature to your server.
await fetch('/auth/verify', {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ address, message, signature }),
});
```

Server (Node; `npm install @noble/ed25519 @noble/hashes`):

```ts
import * as ed from '@noble/ed25519';
import { blake3 } from '@noble/hashes/blake3.js';
import { hexToBytes } from '@boing-network/boing-sdk';

export async function verifyBoingSignIn(address: string, message: string, signatureHex: string) {
  const publicKey = hexToBytes(address);     // 32 bytes: the account id is the public key
  const signature = hexToBytes(signatureHex); // 64 bytes
  const digest = blake3(new TextEncoder().encode(message));
  return ed.verifyAsync(signature, digest, publicKey);
}
```

Before you accept, also check that the nonce in `message` is one you issued, hasn't been used, and hasn't expired. Then mark it used. The Boing website's own sign-in does exactly this (`website/functions/api/portal/auth/` in this repo).

The wallet refuses to sign a "message" that has the layout of a transaction, so sign-in messages can't be abused to authorize a transfer.

## 4. Read balances and state

```ts
import { createClient, formatBoing } from '@boing-network/boing-sdk';

// Public RPC: always set maxRetries (default 0) so HTTP 429s back off and retry.
const client = createClient({ baseUrl: 'https://testnet-rpc.boing.network/', maxRetries: 3 });

const { balance } = await client.getBalance(address); // base units, decimal string
console.log(`${formatBoing(BigInt(balance))} BOING`);  // 1 BOING = 10^18 base units

const { nonce } = await client.getAccount(address);   // also: stake
```

Token, NFT and item balances are reads too. See [Tokens, NFTs & game items](/developers/tokens-and-items/):

```ts
import { getBoingTokenBalance, fetchMultiTokenBalance } from '@boing-network/boing-sdk';

const coins = await getBoingTokenBalance(client, TOKEN_ID, address);           // bigint
const iron = await fetchMultiTokenBalance(client, ITEMS_ID, address, 1n);      // item id 1
```

Without the SDK, a read is one HTTPS POST:

```bash
curl -s https://testnet-rpc.boing.network/ -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_getBalance","params":["0x<64-hex address>"]}'
```

Other reads you'll want: `boing_getTransactionReceipt`, `boing_getLogs` (events, at most 128 blocks per query), `boing_getContractStorage`, `boing_resolveName` / `boing_reverseName` ([`.boing` names](/developers/names/)), and `boing_getNetworkInfo` (chain id, block time, limits). See [JSON-RPC](/developers/rpc/).

## 5. Let the player send a transaction

The player's wallet builds, signs, simulates and submits. You pass a small transaction object:

```ts
import { boingSendTransaction, parseBoing } from '@boing-network/boing-sdk';

// Native BOING transfer (amount in base units, decimal string).
const txId = await boingSendTransaction(provider, {
  type: 'transfer',
  to: TREASURY_ADDRESS,
  amount: parseBoing('2.5').toString(),
});
```

Contract call (for example sending game items to another player):

```ts
import { encodeMultiTokenTransferCalldata, bytesToHex } from '@boing-network/boing-sdk';

const txId = await boingSendTransaction(provider, {
  type: 'contract_call',
  contract: ITEMS_ID,
  calldata: bytesToHex(encodeMultiTokenTransferCalldata(friendAddress, 1n, 5n)),
  access_list: { read: [address, ITEMS_ID], write: [address, ITEMS_ID] },
});
```

The wallet simulates the call and widens the access list if the node suggests it. Other `type` values: `contract_deploy_meta`, `contract_deploy_purpose`, `batch`, `bond`, `unbond`. `boingSendTransaction` returns the **tx id** for `boing_getTransactionReceipt`.

**Detecting a deposit:** after the player sends, wait for the receipt (step 7), then credit the deposit. If you can't trust the client to report the tx id, scan contract logs with `boing_getLogs` on your server. For native BOING transfers, use `boing_getAccountTransactions` on your deposit address.

## 6. Send transactions from your server

Use this for payouts, withdrawals and minting items. Run it in Node and keep the key in a secret store or environment variable, never in the client.

```ts
import {
  createClient,
  hexToBytes,
  senderHexFromSecretKey,
  submitTransferWithSimulationRetry,
  submitContractCallWithSimulationRetry,
  encodeMultiTokenMintCalldata,
  parseBoing,
} from '@boing-network/boing-sdk';

const client = createClient({ baseUrl: process.env.BOING_RPC_URL!, maxRetries: 3 });
const secretKey32 = hexToBytes(process.env.GAME_SERVER_SECRET_HEX!); // 32-byte Ed25519 seed
const serverAddress = await senderHexFromSecretKey(secretKey32);

// Pay a player in native BOING.
const payout = await submitTransferWithSimulationRetry({
  client, secretKey32, senderHex: serverAddress,
  toHex: playerAddress,
  amount: parseBoing('5'),
});

// Mint 25 of item #1 to a player (server key must be the items contract admin).
const mint = await submitContractCallWithSimulationRetry({
  client, secretKey32, senderHex: serverAddress,
  contractHex: ITEMS_ID,
  calldata: encodeMultiTokenMintCalldata(playerAddress, 1n, 25n),
});

console.log(payout.tx_hash, mint.tx_hash); // tx ids for boing_getTransactionReceipt
```

Each helper fetches the nonce, signs, runs `boing_simulateTransaction`, widens the access list if needed, and then submits. Reference-fungible token helpers (`transferBoingToken`, `mintBoingToken`) work the same way.

To create a server key, generate 32 random bytes and derive its address:

```ts
import { bytesToHex, senderHexFromSecretKey } from '@boing-network/boing-sdk';

const seed = crypto.getRandomValues(new Uint8Array(32));
console.log('secret (store safely):', bytesToHex(seed));
console.log('address:', await senderHexFromSecretKey(seed));
```

Fund the address from the [faucet](https://boing.network/faucet) on testnet.

**Nonces and throughput.** Every transaction from one key needs the next nonce. If you fire sends in parallel from one key, they all fetch the same nonce and all but one fail. Use a **payout queue**, which hands out nonces in order and keeps the mempool limits:

```ts
import { createPayoutQueue } from '@boing-network/boing-sdk';

const payouts = createPayoutQueue({
  client,
  secretKey32: hotKey,
  // Persist the signed bytes before each submit, for crash recovery (below).
  onSigned: ({ id, nonce, tx_hash, signedHex }) => db.payouts.markSigned(id, { nonce, tx_hash, signedHex }),
});

// Safe to call concurrently from many request handlers.
const { tx_hash } = await payouts.transfer(playerAddress, 5n * 10n ** 18n, { id: rewardRowId });
await payouts.contractCall(ITEMS_ID, mintCalldata, { id: itemRowId });
const receipt = await payouts.waitForReceipt(tx_hash);
```

The queue runs jobs one at a time, simulates each one first, keeps at most `maxPending` (default **4**) txs waiting for inclusion, resyncs after a `stale nonce` error, and backs off on the node's pending limits. A failed job rejects only its own promise and does not use up a nonce. Use **one queue per key per process**; if several servers pay out, give each its own key. The public RPC allows 30 submits a minute per IP, so a busy game should run its own node or batch.

Other options:

- Combine up to **16** steps into one atomic transaction with `buildBatchTransaction` (native transfers and contract calls; check `nodeSupportsNativeBatch(await client.health())`). One batch pays 16 players for one nonce and one submit.
- Track the nonce yourself and pass it to the lower-level builders (`buildTransferTransaction`, `signTransactionInput`).
- The node keeps at most **16 pending transactions per sender**, and at most **4** without a priority tip.

**Crash safety.** Record each payout (player, amount, signed hex, tx id) *before* you submit; the queue's `onSigned` hook is the place. On restart, resubmit the same signed bytes rather than building a new transaction. A duplicate is rejected as `already_in_mempool` or lands once, so the player is never paid twice. `submitSignedTransactionIdempotent` treats the duplicate error as success. Then call `payouts.resync()` or start a fresh queue.

## 7. Wait for confirmation and finality

```ts
import { waitForReceipt } from '@boing-network/boing-sdk';

const receipt = await waitForReceipt(client, txId, { timeoutMs: 60_000 });
if (!receipt.success) throw new Error(receipt.error ?? 'transaction failed');
```

- **Block time** is about **2 seconds** (`target_block_time_secs` in `boing_getNetworkInfo`).
- **Finality is immediate on commit.** Boing uses BFT consensus with commit certificates, so a block that has a receipt is committed and isn't rolled back. `finalized_height` in `boing_getSyncState` equals `head_height`. One receipt is enough, and you don't need to wait several blocks as on proof-of-work chains.
- **A successful receipt doesn't always mean "it worked" on older templates.** Reference NFT v1–v3 and fungible v1/v2 *stop* rather than fail on a rejected call. Use reference v5 for new testnet tokens and NFTs. For older contracts, check state afterwards with `assertCallEffect` (see [Tokens, NFTs & game items](/developers/tokens-and-items/)).

## 8. Limits to plan for

**Public RPC** (`https://testnet-rpc.boing.network/`) applies these limits per client IP:

| Class | Methods | Limit |
|-------|---------|-------|
| read | balances, accounts, blocks, receipts, storage, names, network info | **600 / minute** |
| heavy read | `boing_getLogs`, `boing_simulateTransaction`, `boing_simulateContractCall`, `boing_getBlob`, `boing_listTokens`, `boing_qaCheck` | **30 / minute** |
| submit | `boing_submitTransaction` | **30 / minute** |
| faucet | `boing_faucetRequest` | **3 / minute** at the gateway. Regular claims are limited to one per address and three per IP in 24 hours. |
| JSON-RPC batch | calls per HTTP request | **32** (each call still counts) |

Over a limit you get HTTP 429 or JSON-RPC error `-32016` with a retry hint. `createClient({ maxRetries: 3 })` backs off automatically. Turn errors into player-facing text with `explainBoingRpcError(e)`.

The `*WithSimulationRetry` helpers make one simulate call (heavy read) and one submit per transaction, so one IP can send roughly **30 transactions a minute** through the public RPC. **A game server that needs more, or needs guaranteed capacity, should run its own node.** See [Run a full node](/nodes/run-a-node/). Your own node has no edge limits, only the node's mempool caps.

**Browser CORS:** if browser requests to the public RPC are blocked, send them through a same-origin proxy on your site.

**Fees:** every transaction pays a fee in BOING from the sender. On testnet the faucet covers it. See [Fees & denomination](/protocol/fees/). Players need a little BOING in their wallet to send anything, because sponsored (gasless) transactions are not available yet.

## Marketplace and inventory

These helpers require a build from the [SDK source](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk) containing the game changes. Check your installed exports. Older nodes and wallet builds can lack the new receipt fields and previews.

For fixed-price native BOING sales use the exact reference V5 NFT runtime. Create one immutable listing per sale. Each step below builds a separate unsigned transaction. Sign and submit it with the correct account and wait for successful finalization before advancing.

1. The seller calls `deployGameListing(order, nonce)`. The order includes collection, seller, tokenId, positive bigint price in base units and inclusive bigint lastHeight.
2. Obtain the deployed listing address. Use `approveGameListing(client, market, order, nonce)` with the seller's next nonce. Grant permission for that token alone.
3. The buyer supplies independently agreed terms to `buyGameListing(client, market, order, buyer, nonce)`. The builder checks the deployed code and approval. Compare the wallet preview with the order. Reject price mismatches or unexpected approvals. A preview decodes input and cannot authenticate a contract.
4. The purchase transfers ownership and pays the seller atomically. Failed transactions may still incur fees. Verify the finalized purchase with `verifyGameSettlement(client, instance, txId, market, order, buyer)` before granting rewards. It requires an upgraded node. Missing context must not be treated as success.

For known token IDs, `gameInventory(client, collection, ids)` batches up to eight owner and metadata pairs at a time. Pass layout 4 explicitly for reference V4. For discovery, call `gameInventoryPage(client, {indexer, owner, collection, cursor})` and follow nextCursor until null. The owner index can lag. Check ownership again before acting.

## Resume after a disconnect

Use `gameInstance(client)` to identify the chain and first block. Persist each finalized block cursor with your database updates, including empty blocks.

```ts
for await (const frame of gameFrames(client, savedCursor ?? firstHeight, { signal })) {
  await commitEffectsAndCursor(frame.receipts, frame.cursor)
}
```

Supply your own database handler. Process successful receipts idempotently, keyed by instance and transaction ID. Retry transport failures from the last committed cursor. Stop on missing history, a changed instance or a mismatched checkpoint. A reset that retains block 1 requires comparing the saved checkpoint hash. See the [complete integration guide](https://github.com/Boing-Network/boing.network/blob/main/docs/GAME-INTEGRATION.md).

## Next steps

- [Tokens, NFTs & game items](/developers/tokens-and-items/): choosing and deploying a currency, NFTs and items
- [SDK](/developers/sdk/) · [JSON-RPC](/developers/rpc/) · [Wallet & dApps](/developers/wallet-dapps/)
- Runnable examples: [examples/native-boing-tutorial](https://github.com/Boing-Network/boing.network/tree/main/examples/native-boing-tutorial), [examples/boing-dapp-starter](https://github.com/Boing-Network/boing.network/tree/main/examples/boing-dapp-starter)
- **Shipped something?** Register as a developer and add your contract on the [Developer Dashboard](https://boing.network/testnet/developers/dashboard) so it appears on the public [published dApps](https://boing.network/testnet/developers/community) list, and share it in the [Discord](https://discord.gg/K3w9nbUw4N).
