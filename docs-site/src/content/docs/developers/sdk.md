---
title: TypeScript SDK
description: Install and use @boing-network/boing-sdk against public testnet.
---

Use `@boing-network/boing-sdk` in browser games and Node.js game servers. For Unity, Godot 4 with C# or .NET servers, see the [C# SDK](/developers/sdk-dotnet/).

Install the scoped [npm package](https://www.npmjs.com/package/@boing-network/boing-sdk). The testnet client hints recommend `^0.8.0`.

```bash
npm install @boing-network/boing-sdk@^0.8.0
```

## Core client

Use a module with top-level await. A URL string alone disables retries. Set `baseUrl` and `maxRetries` to handle rate limits on the public gateway.

```ts
import {
  createClient, BoingRpcError, explainBoingRpcError,
  BOING_TESTNET_CHAIN_ID_DECIMAL,
} from '@boing-network/boing-sdk';

const client = createClient({
  baseUrl: 'https://testnet-rpc.boing.network/',
  maxRetries: 3,
});

const info = await client.getNetworkInfo();
console.log(info.chain_id, BOING_TESTNET_CHAIN_ID_DECIMAL);

try {
  await client.chainHeight();
} catch (e) {
  if (e instanceof BoingRpcError) {
    console.error(explainBoingRpcError(e));
  }
  throw e;
}
```

Check the connected network's `chain_id` against testnet **6913** (`0x1b01`). The client accepts `fetch` and `timeoutMs` options and honors `Retry-After` for HTTP 429. Use `isRetriableBoingRpcError` to distinguish temporary failures from other errors.

## Read a player's inventory

Pass the testnet address of your reference multi-token contract and the player's wallet address as 32-byte hex strings. This example uses the client above and treats item 7 as a sword.

```ts
import { fetchMultiTokenBalance } from '@boing-network/boing-sdk';

async function swordCount(itemsContract: string, player: string) {
  return fetchMultiTokenBalance(client, itemsContract, player, 7);
}
```

The result is a `bigint`. Display it with `.toString()`. A zero count means the player owns no swords. If the RPC request fails, show that inventory is unavailable and retry later. Verify ownership on the server before granting an in-game benefit.

## Selecting a deployment template

SDK 0.8.0 supports [fixed-price NFT sales and settlement checks](/developers/build-a-game/#marketplace-and-inventory). For new testnet deployments, use [v5 fungible and NFT templates](/developers/tokens-and-items/) with hashed storage keys. Secured fungible tokens with a transfer timelock require secured v3. Check the network activation settings before choosing a runtime.

## What else ships in the package

The [SDK source](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk) includes transaction and fee helpers, address conversions, DEX call builders, network defaults and reference contracts. See `src/index.ts` for exports. Run `npm run build` in `boing-sdk/` after editing the SDK.

## dApp integration

For a step-by-step walkthrough (wallet connect, sign-in, balances, player and server transactions), see [Build a game or web app](/developers/build-a-game/). For tokens, NFTs and items, see [Tokens, NFTs & game items](/developers/tokens-and-items/). Reference: [Wallet & dApps](/developers/wallet-dapps/) and [BOING-DAPP-INTEGRATION.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-DAPP-INTEGRATION.md).
