# Boing SDK for C# (Unity, Godot, .NET)

A small C# SDK for the Boing Network, for game engines and .NET game servers. The TypeScript SDK
(`@boing-network/boing-sdk`) is still the most complete; this one covers what a game needs:

- **Keys:** Ed25519 keys whose public key is the Boing address; sign and verify wallet sign-in messages
  (same as Boing Express `boing_signMessage`).
- **Transactions:** bincode encoding and chain-bound signing for transfers, contract calls, calls with
  value and atomic batches (up to 16 steps), including priority tips and gas limits. Checked byte-for-byte
  against the Rust golden vectors in `docs/fixtures/tx-signing-golden-vectors.json`.
- **JSON-RPC client:** account, simulate, submit (duplicate-safe), receipts, contract storage, `.boing` names,
  plus `CallAsync` for any other method.
- **`BoingSender`:** send from one server key safely from many requests at once (ordered nonces, simulation
  first, mempool limits, crash-recovery hook).
- **Reference contracts:** deploy the fungible token, multi-token (game items), soulbound items and NFT v4
  templates, plus calldata and balance reads for them.

Target: `netstandard2.1` (Unity 2021.2+, Godot 4 with C#, .NET 6+). Dependencies: `BouncyCastle.Cryptography`
(Ed25519 and BLAKE3 in managed code, no native plugins) and `System.Text.Json`.

## Install

```bash
dotnet add package BoingNetwork.Sdk
```

- **Godot 4 (C#) and .NET servers:** the command above, from the folder with your game's `.csproj`.
- **Unity:** install [NuGetForUnity](https://github.com/GlitchEnzo/NuGetForUnity), then search for
  `BoingNetwork.Sdk`. It pulls in `BouncyCastle.Cryptography` and `System.Text.Json` for you.
- **From source:** `dotnet build -c Release src/Boing.Sdk` in this folder gives `Boing.Sdk.dll`.

The namespace is `Boing`.

## Read from the chain (client or server)

```csharp
using Boing;

var rpc = new BoingRpcClient(BoingRpcClient.TestnetUrl);
var account = await rpc.GetAccountAsync(playerAddress);         // Balance (base units), Nonce
var swords = await ReferenceItems.GetBalanceAsync(rpc, itemsContract, playerAddress, itemId: 7);
var name = await rpc.ReverseNameAsync(playerAddress);           // "alice" or null
```

## Verify a wallet sign-in (server)

The browser asks Boing Express to sign a message with `boing_signMessage`. Your server checks it:

```csharp
bool ok = BoingKey.VerifyMessage(address, message, signatureHex);
// Also check that the nonce inside `message` is one you issued, unused and unexpired.
```

## Pay players and mint items (server)

Keep the server key on the server. Never ship a secret key in a game client.

```csharp
var key = BoingKey.FromHex(Environment.GetEnvironmentVariable("BOING_SECRET_HEX")!);
var sender = new BoingSender(rpc, key)
{
    // Store the signed bytes before submit. After a crash, resubmit those bytes instead of paying again.
    OnSigned = t => db.SaveSignedAsync(t.Tag, t.TxId, t.SignedHex),
};

// Safe to call from many requests at once: sends are ordered and get consecutive nonces.
var r1 = await sender.SendTransferAsync(playerAddress, 5 * BigInteger.Pow(10, 18), tag: rewardId);
var r2 = await sender.SendContractCallAsync(itemsContract, ReferenceItems.Mint(Hex.Decode32(playerAddress), itemId: 7, amount: 1));
var receipt = await rpc.WaitForReceiptAsync(r2.TxId);          // about 2 s; final once included
if (!receipt.Success) throw new Exception(receipt.Error);

// Up to 16 payouts in one atomic transaction:
await sender.SendAsync(new BatchPayload(players.Select(p => (Payload)new TransferPayload(Hex.Decode32(p), amount))));
```

Soulbound items (achievements, account-bound gear) use the same `ReferenceItems.Mint`; revoke with
`ReferenceItems.Burn(player, itemId, amount)`. Transfers of soulbound items always fail.

## Deploy a template (server or tools)

```csharp
var sender = new BoingSender(rpc, key);
var (items, _) = await sender.DeployTemplateAsync(Template.MultiToken, "My Game Items", "MGI");
var (badges, _) = await sender.DeployTemplateAsync(Template.SoulboundItems, "My Game Achievements", "ACH");

// A fixed-supply coin: deploy, then mint the whole supply once.
var (gold, _) = await sender.DeployTemplateAsync(Template.FungibleV4, "Gold", "GLD");
await sender.SendContractCallAsync(gold, ReferenceToken.MintFirst(key.Address, 1_000_000));
```

The deploying key becomes the admin. Templates: `FungibleV4`, `MultiToken`, `SoulboundItems`, `NftV4`. The
bytecode is the same pinned bytecode the TypeScript SDK and `boing` CLI deploy, so wallets and explorers recognise it.

## Lower level

```csharp
var tx = new Transaction(nonce, key.Address, new TransferPayload(to, amount));   // default access list
var signedHex = TxSigning.SignHex(tx, key, await rpc.GetChainIdAsync());
var txId = await rpc.SubmitTransactionAsync(signedHex);
```

The byte layout is documented at [Sign without the SDK](https://docs.boing.network/developers/sign-without-sdk/)
and in [BOING-SIGNED-TRANSACTION-ENCODING.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-SIGNED-TRANSACTION-ENCODING.md).

## Not included yet

NFT v4 mint / transfer helpers, `.boing` name registration, media blobs and log decoding. `CallAsync` reaches any
RPC method in the meantime.

## Releasing (maintainers)

Bump `<Version>` in `src/Boing.Sdk/Boing.Sdk.csproj`, add a CHANGELOG entry, merge, then push a tag
`boing-sdk-dotnet/v<version>`. The `boing-sdk-dotnet-publish.yml` workflow tests, packs and pushes to nuget.org
through trusted publishing (no stored API key). It needs the repository variable `NUGET_USER` (the nuget.org
profile name) and a nuget.org trusted publishing policy for this repository and workflow file.

## Tests

```bash
cd boing-sdk-dotnet && dotnet test
```
