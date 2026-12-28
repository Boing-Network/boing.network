---
title: Tokens, NFTs & game items
description: Which reference contract to use for a currency, unique NFTs or stackable game items, how to deploy and use each one, and what isn't available yet.
---

Boing ships **reference contract templates**: audited, pinned bytecode that the SDK, CLI, wallet and explorer all understand. Most apps and games don't need a custom contract. Pick a template, deploy it once, and call it.

Every deploy passes the [Quality Gate](/protocol/quality-gate/). The templates declare their purpose for you (`token` for fungible tokens, `nft` for NFTs, multi-token and soulbound items) and pass it as-is. Your own contracts can declare any of the eight [purpose categories](/protocol/quality-gate/#purpose-categories): `dapp`, `token`, `nft`, `entertainment`, `community`, `meme`, `tooling` or `other`.

## Which template?

| You want | Template | Who can mint | Supply |
|----------|----------|--------------|--------|
| A fixed-supply coin (tradeable on the [native DEX](/protocol/native-dex/)) | **Reference fungible** | One mint only, at deploy | Fixed forever |
| Stackable items, or a coin your server keeps minting (gold, iron, potions, badges with a count) | **Reference multi-token** | Admin key, any time, any amount | Open-ended, per item id |
| Unique things (a house deed, a named sword, a character) | **Reference NFT v5** on testnet | Admin key, any time | One owner per token id |
| Things a player earns but can't sell or give away (achievements, badges, quest rewards, account-bound gear) | **Soulbound items** | Admin key, any time | Open-ended, per item id |

**Games:** the multi-token template is usually the right default. One contract holds every item type (`balance[item_id][player]`). Your server key is the admin and can mint as needed, and players transfer their own items. Minting 1,000 of an item costs the same as minting 1.

All amounts are whole numbers. The templates have **no decimals**, so pick your smallest unit (for example 1 = one copper coin).

## Deploying a template

There are two ways to deploy:

- **From a wallet** (no CLI needed). Connect Boing Express with the account that should own the contract and send the SDK's deploy object. The contract address is derived from the deployer and the deploy transaction's nonce:

  ```ts
  import {
    boingSendTransaction,
    buildReferenceMultiTokenDeployMetaTx,
    predictNonceDerivedContractAddress,
    waitForReceipt,
  } from '@boing-network/boing-sdk';

  const { nonce } = await client.getAccount(address); // nonce the deploy will use
  const txId = await boingSendTransaction(provider, buildReferenceMultiTokenDeployMetaTx({ name: 'My Game Items', symbol: 'MGI' }));
  await waitForReceipt(client, txId);
  const itemsId = predictNonceDerivedContractAddress(address, BigInt(nonce));
  ```

  The deploy also shows up on [Boing Observer](https://boing.observer) under the deployer's address. To let your server mint, call `transfer_admin` with the server's address.

- **From the `boing` CLI** with a dedicated testnet key in `BOING_SECRET_HEX`. The [testnet-v0.1.40 release](https://github.com/Boing-Network/boing.network/releases/tag/testnet-v0.1.40) includes both `boing token` and `boing items`. Run `boing items --help` for supported actions.

## Reference multi-token (items and mintable currencies)

ERC-1155-style: many item types in one contract, `u64` item ids, `u128` balances.

**Deploy** with `buildReferenceMultiTokenDeployMetaTx` (see [Deploying a template](#deploying-a-template)) or the CLI. The deployer becomes admin at deploy time, so nobody else can claim it:

```bash
export BOING_SECRET_HEX=<64-hex server key>
boing --rpc-url https://testnet-rpc.boing.network/ items deploy --name "My Game Items" --symbol MGI
```

**Methods** (SDK encoders in `referenceMultiToken.ts`):

| Call | Who | SDK |
|------|-----|-----|
| `mint(to, item_id, amount)` | admin | `encodeMultiTokenMintCalldata` |
| `mint_batch(to, entries[≤16])` | admin | `encodeMultiTokenMintBatchCalldata` |
| `transfer(to, item_id, amount)` | holder (own balance) | `encodeMultiTokenTransferCalldata` |
| `transfer_batch(...)` | holder | `encodeMultiTokenTransferBatchCalldata` |
| `set_item_metadata(item_id, hash)` | admin | `encodeMultiTokenSetItemMetadataCalldata` |
| `transfer_admin(new_admin)` | admin | `encodeMultiTokenTransferAdminCalldata` |
| balance / supply / metadata reads | anyone | `fetchMultiTokenBalance(s)`, `fetchMultiTokenItemInfo` |

Every rejected call (not admin, not enough balance, zero amount) **fails the transaction**, so a successful receipt means the change happened. Transfers and mints emit a log you can scan with `boing_getLogs` and decode with `decodeMultiTokenTransferLog`.

CLI equivalents: `boing items mint | mint-batch | transfer | balance | info | set-metadata | transfer-admin`.

Not in v1: burn and operator approvals (`setApprovalForAll`). To "burn", have players transfer items to an address you control.

Spec: [BOING-REFERENCE-MULTI-TOKEN.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-REFERENCE-MULTI-TOKEN.md).

## Soulbound items (non-transferable)

The same contract as the multi-token, except **nobody can transfer an item**, not even the admin. Use it for achievements, badges, quest rewards and gear that must stay with the player who earned it. Many games deploy both: a multi-token for tradeable items and a soulbound contract for everything else.

```bash
boing items deploy --soulbound --name "My Game Achievements" --symbol ACH
```

From a wallet, use `buildReferenceSoulboundItemsDeployMetaTx({ name, symbol })` the same way as the multi-token deploy above.

| Call | Who | SDK |
|------|-----|-----|
| `mint`, `mint_batch`, `set_item_metadata`, `transfer_admin` | admin | same encoders as the multi-token |
| `transfer`, `transfer_batch` | nobody | always fail |
| `burn(from, item_id, amount)` | the holder (discard) or the admin (revoke) | `encodeMultiTokenBurnCalldata` |
| `soulbound()` → `1` | anyone | `encodeMultiTokenSoulboundCalldata` |
| balance / supply / metadata reads | anyone | `fetchMultiTokenBalance(s)`, `fetchMultiTokenItemInfo` |

Burns emit the usual transfer log with `to` set to zero (`isBurn: true` from `decodeMultiTokenTransferLog`). Check for the template with `isReferenceSoulboundItemsBytecode((await client.getContractCode(id))?.bytecode ?? "")`. CLI: `boing items burn --contract … --from … --item … --amount …`.

Items are bound to an **address**, not a person. If a player loses their key, mint the items again to their new address and revoke the old ones with `burn`.

## Reference fungible (fixed-supply coin)

A single currency with a supply that is set once and never grows.

```bash
boing --rpc-url https://testnet-rpc.boing.network/ token deploy --version v5 --symbol GOLD --name "Gold" --initial-supply 1000000
```

With a positive initial supply, deployment sets the admin and mints the entire supply in **one transaction**. The deployer is the admin and the default recipient. Without an initial supply, the admin can call `mint_first` once. SDK helpers include `deployBoingToken`, `transferBoingToken`, `getBoingTokenBalance` and `approveBoingToken`.

| Selector | Call |
|----------|------|
| `0x01` | `transfer(to, amount)` returns `1` on success (v4 and v5) |
| `0x02` | `mint_first(to, amount)` can succeed only once, including any mint at deployment |
| `0x08` / `0x09` / `0x0a` | `approve`, `transfer_from`, `allowance` |

:::note[Choose the version for your network]
Use **v5** for new public testnet tokens. Its hashed balance and allowance keys require the Blake3 opcode, active since 260,000. The CLI defaults to v4, so pass `--version v5`. With the SDK, pass the result of `recommendedBoingTokenVersion(info.blake3_opcode_activation_height, info.head_height)` as `version`. Both v4 and v5 fail rejected calls. For legacy v1/v2 contracts, confirm the state change even when the receipt reports success. The [template guide](https://github.com/Boing-Network/boing.network/blob/main/docs/HASHED-STORAGE-KEY-TEMPLATES.md) explains compatibility.
:::

Spec: [BOING-REFERENCE-TOKEN.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-REFERENCE-TOKEN.md).

<a id="reference-nft-v4-unique-tokens"></a>

## Reference NFT v5 (unique tokens)

For new collections on chain 6913, use **v5**. Each 32-byte `token_id` has one owner and an optional metadata hash. The v5 runtime uses hashed storage keys and supports the [fixed-price marketplace](/developers/build-a-game/#marketplace-and-inventory). Legacy v4 collections use a different storage layout.

Deploy with `buildReferenceNftV5DeployMetaTx({ name: 'Deeds', symbol: 'DEED' })` from a connected wallet. The deployer becomes admin.

Then hand admin to your server key with `transfer_admin` (`encodeReferenceNftTransferAdminCalldata`) if the server should mint.

| Selector | Call | Who |
|----------|------|-----|
| `0x06` | `mint_batch(to, token_ids[], metadata_hashes[])`, up to 500 | admin |
| `0x04` | `transfer_nft(to, token_id)` | owner or approved |
| `0x03` | `owner_of(token_id)` | read |
| `0x05` | `set_metadata_hash(token_id, hash)` | admin |
| `0x07` / `0x08` | `approve`, `set_approval_for_all` | owner |
| `0x0c` | `transfer_admin(new_admin)` | admin |
| `0x0d` / `0x0e` | `freeze_metadata`, `freeze_all_metadata` | admin |

Use `encodeReferenceMintBatchCalldata` and `encodeReferenceTransferNftCalldata` to build calls. For v5 ownership and metadata reads, use `gameInventory(client, collection, ids)`. Pass layout 4 explicitly for an existing v4 collection.

See the [NFT reference](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-REFERENCE-NFT.md) and the [game integration guide](https://github.com/Boing-Network/boing.network/blob/main/docs/GAME-INTEGRATION.md).

## Metadata and media

Templates store a 32-byte **metadata hash** per item type or token, not the JSON or image itself. Host the JSON and media yourself, or store media on-chain as [media blobs](/protocol/media-blobs/) on testnet, and put the hash on-chain so anyone can verify it.

## Writing your own contracts

There is **no high-level contract language or compiler yet** (nothing like Solidity). Custom contracts are Boing VM bytecode, written with:

- `tools/boing-vm-assemble.mjs`: an assembler from mnemonics to bytecode
- `tools/boing-vm-transpile-ir.mjs`: a structured JSON IR with labels, for code generators ([BOING-MINI-IR.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-MINI-IR.md))
- The VM opcode and gas spec: [TECHNICAL-SPECIFICATION.md](https://github.com/Boing-Network/boing.network/blob/main/docs/TECHNICAL-SPECIFICATION.md) §7

Build calldata for your own selectors with `encodeBoingCallTyped` / `encodeBoingCall` from the SDK. Test with `boing_simulateContractCall` before deploying, and check deploy bytecode with `boing_qaCheck`. For most apps the templates above are a safer choice than hand-written bytecode.

## Support and limits

| Feature | Status |
|---------|--------|
| Sponsored / gasless transactions | Not live. Every sender pays its own fee in BOING. |
| High-level contract language | Not available (see above). |
| Burn and operator approvals on the tradeable multi-token | Not in v1. (The soulbound variant has `burn`.) |
| SDKs other than TypeScript | A [C# SDK](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk-dotnet) for Unity, Godot and .NET (NuGet `BoingNetwork.Sdk`: signing, RPC, sends, template deploys, item and token helpers). For other languages, use raw JSON-RPC plus [Sign without the SDK](/developers/sign-without-sdk/). |
| Media blobs on mainnet | Testnet only. Off in the mainnet beta; no date yet. |
| `.boing` names on mainnet | Testnet only. Not configured for the mainnet beta; no date yet. See [names](/developers/names/). |

## Selling an individual NFT

Use the [fixed-price listing flow](/developers/build-a-game/#marketplace-and-inventory) for the reference V5 NFT. This flow does not apply to multi-token, soulbound or arbitrary custom contracts.
