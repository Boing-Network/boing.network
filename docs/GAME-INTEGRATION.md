# Game integration

Use @boing-network/boing-sdk 0.8.0 or a build from this checkout and a trusted test node. The contracts have VM tests but have not had an independent audit for production use. A faucet-funded purchase on testnet 6913 finalized at block 300763. Ownership, approval clearing, payment, the event and block inclusion were checked independently on a node without the new receipt fields. Never use an untrusted RPC response or a wallet preview as proof of settlement.

## Fixed-price sales

Use a fresh listing contract per sale, the exact reference V5 NFT runtime, and native BOING. This is a direct purchase, without auctions or an order book. Supply 32-byte hex account and token identifiers, a positive u128 price in base units and a positive u64 lastHeight (inclusive). Use bigint for prices, heights and nonces.

```ts
import { gameInstance, deployGameListing, approveGameListing,
  buyGameListing, verifyGameSettlement } from './boing-sdk/dist/index.js'

// Illustrative sequence. Each transaction must be signed and submitted separately.
// Wait for final success after each step and get the next nonce from the node.
const instance = await gameInstance(client)
const order = { collection, seller, tokenId, price, lastHeight }
const deploy = deployGameListing(order, sellerNonce)
// Obtain market from the confirmed deployment.
const approve = await approveGameListing(client, market, order, nextSellerNonce)
// The buyer should supply independently agreed terms and check the network.
const purchase = await buyGameListing(client, market, order, buyer, buyerNonce)
// After purchase finality, use the submitted transaction ID.
const receipt = await verifyGameSettlement(client, instance, txId, market, order, buyer)
```

These builders do not sign or broadcast. Check the instance before each signature. The approval and purchase helpers compare both deployed runtimes to expected bytecode and check availability. Use token-specific approval only. To revoke before a purchase, submit encodeReferenceNftApproveCalldata(zeroId, tokenId) to the NFT collection with a 32-byte zero address. A pending revocation can race a purchase. Once executed, a sale cannot be reversed by revocation.

The buy payload contains six 32-byte words in order, with unsigned numbers big-endian. The first is ASCII BOING_GAME_BUY_V1 padded on the right with zeros, followed by collection, seller, token ID, price and lastHeight. The contract checks terms, height, attached payment and ownership, marks the offer consumed, transfers the NFT, checks buyer ownership and pays the seller in one VM transaction. Failure rolls back asset changes. Transaction fees can still apply. The final LOG1 uses the tag as topic and carries collection, seller, buyer, token ID and price. Verify the outer transaction, finality, deployed code and matching block receipt before crediting any in-game effects. Deduplicate effects by instance and transaction ID. Ownership can change again after settlement.

## Inventory

gameInventory(client, collection, ids, 5) reads owner and metadata hash for known IDs in input order, up to eight pairs per RPC batch. Choose layout 4 for reference V4. Zero words return null. These are separate reads and can span blocks.

gameInventoryPage(client, {indexer, collection, owner, cursor}) uses the indexer base URL and /v1/nfts/by-owner. Follow nextCursor until null. The helper rechecks ownership on chain, but a lagging index can omit newer items. Check the returned indexer chain and height against the intended network. Reconfirm ownership for important actions.

## Resumable event consumption

```ts
import { gameFrames } from './boing-sdk/dist/index.js'

for await (const frame of gameFrames(client, savedCursor ?? firstHeight, {signal})) {
  await db.transaction(async tx => {
    for (const receipt of frame.receipts) {
      if (receipt.success) await applyOnce(tx, frame.cursor.instance, receipt)
    }
    await saveCursor(tx, frame.cursor)
  })
}
```

The game supplies the database and handlers. Polling follows finalized blocks, including empty blocks. A number starts at that height (minimum 1). A saved cursor resumes immediately after its height and checks its block hash. Use follow false for catch-up only. On transport failure, retry with backoff from the last committed cursor. On GameHistoryError, stop crediting players and check endpoint lag, missing history or a reset before resyncing. Never silently skip a gap. The instance is the chain ID and block 1 hash, also available via fallback on older nodes. A reset retaining block 1 needs the saved checkpoint hash to detect divergence.

## Node compatibility

boing_getNetworkInfo adds instance_id (decimal chain ID, colon, 0x-prefixed block 1 hash), null when unavailable. boing_getTransactionReceipt adds block_hash, block_timestamp, sender, decimal-string nonce and finalized for matching inclusions, with contract and decimal-string attached_value where applicable. These fields may be absent for older nodes, unavailable blocks or embedded receipts. Finality alone does not imply success. verifyGameSettlement requires the upgraded direct receipt endpoint.

### Sign a purchase in Express

Use `@boing-network/boing-sdk@0.8.0` or later. The seller deploys one listing per offer and approves it for a single reference V5 NFT. Use an independently confirmed order and market address. Check the connected account and wallet chain before requesting a signature. Prices are bigint base units.

```ts
import { buyGameListing, fetchNextNonce, boingSendTransaction,
  boingTxToExpressRequest, gameInstance, verifyGameSettlement } from '@boing-network/boing-sdk'

const instance = await gameInstance(client)
const purchase = await buyGameListing(client, market, order, buyer,
  await fetchNextNonce(client, buyer))
const txId = await boingSendTransaction(provider, boingTxToExpressRequest(purchase))
// On your backend, after finalization, use the original order and trusted node.
const receipt = await verifyGameSettlement(client, instance, txId, market, order, buyer)
```

The wallet chooses the signing account and nonce. A returned transaction ID alone does not establish payment. Store the expected instance, buyer and terms before submitting and credit each finalized transaction only once. The adapter handles approvals and purchases. Deployments use a separate contract deployment flow.
