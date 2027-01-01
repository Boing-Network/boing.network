---
title: TypeScript SDK
description: Install and use @boing-network/boing-sdk against public testnet.
---

Use `@boing-network/boing-sdk` in browser games and Node.js game servers. For Unity, Godot 4 with C# or .NET servers, see the [C# SDK](/developers/sdk-dotnet/).

Install [TypeScript SDK 0.9.0 from npm](https://www.npmjs.com/package/@boing-network/boing-sdk/v/0.9.0). Use Node.js 18 or later for these examples.

```bash
npm install @boing-network/boing-sdk@^0.9.0
```

## Core client

Run this in an ES module with top-level await. Check the chain ID before using a contract address. The public testnet uses **6913**.

```ts
import { createClient } from '@boing-network/boing-sdk';

const client = createClient({
  baseUrl: 'https://testnet-rpc.boing.network/',
  maxRetries: 3,
});
const info = await client.getNetworkInfo();
if (info.chain_id !== 6913) throw new Error('Wrong network');
console.log(info.head_height, info.consensus.finality);
```

The client honors `Retry-After` for HTTP 429. A URL alone disables retries. Use `explainBoingRpcError` to display RPC errors.

## Discover network features

Version 0.9.0 covers the node’s 82 RPC methods and 51 native transaction variants. It adds governance, blob access lists, BLS registration and verification, and consensus v2 report encoding.

```ts
const methods = await client.rpcSupportedMethods();
if (methods.includes('boing_governanceListProposals')) {
  const { proposals } = await client.governanceListProposals();
  console.log(proposals.length);
}
```

A method can be listed before its feature activates. Check the relevant activation height and permissions before sending a transaction. Keep operator credentials on a trusted server.

## Read a player's inventory

Pass the testnet address of your **multi-token v2** contract and the player's wallet address as 32-byte hex strings. This example uses the client above and treats item 7 as a sword.

```ts
import {
  multiTokenV2BalanceStorageKeyHex,
  multiTokenAmountFromStorageWord,
} from '@boing-network/boing-sdk';

async function swordCount(itemsContract: string, player: string) {
  const key = multiTokenV2BalanceStorageKeyHex(player, 7n);
  const word = await client.getContractStorage(itemsContract, key);
  return multiTokenAmountFromStorageWord(word);
}
```

For a v1 contract, use `fetchMultiTokenBalance` instead. The result is a `bigint`. Display it with `.toString()`. A zero count means the player owns no swords. If the RPC request fails, show that inventory is unavailable and retry later. Verify ownership on the server before granting an in-game benefit.

## Selecting a deployment template

The SDK supports [fixed-price NFT sales and settlement checks](/developers/build-a-game/#marketplace-and-inventory). For new testnet deployments, use [v5 fungible and NFT templates](/developers/tokens-and-items/) with hashed storage keys. Secured fungible tokens with a transfer timelock require secured v3. Check the network activation settings before choosing a runtime.

## Sending transactions

Use `encodeTransactionPayload` for native payloads such as staking, vesting and multisig. For consensus reports and bridge claims, supply the encoded evidence. Simulate before sending, then check the receipt before crediting a player.

See [Build a game or web app](/developers/build-a-game/) for wallet sign-in and payouts, [Tokens and items](/developers/tokens-and-items/) for templates and the [SDK source](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk) for the full export list.
