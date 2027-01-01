# Boing SDK for C# (Unity, Godot, .NET)

Use this SDK from Unity, Godot 4 and .NET services. It targets the same node RPCs and native transaction variants as the TypeScript SDK.

- **Keys:** Ed25519 keys whose public key is the Boing address; sign and verify wallet sign-in messages
  (same as Boing Express `boing_signMessage`).
- **Transactions** — `NativePayloads` provides constructors for all 51 variants, including staking, validator registration, names, blob operations, governance, bridge, vesting and multisig.
- **JSON-RPC** — named methods for all 82 node RPCs. New endpoints return `JsonElement` to preserve the node’s fields and decimal strings. Complex filters accept anonymous objects with the wire field names.
- **`BoingSender`:** send from one server key safely from many requests at once (ordered nonces, simulation
  first, mempool limits, crash-recovery hook).
- **Reference contracts** — deploy tokens, items, soulbound badges and NFTs. Use `ReferenceNft` for v4/v5 calls and `HashedStorage` for the newer storage layouts.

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
var swords = await HashedStorage.GetItemBalanceAsync(rpc, itemsContract, playerAddress, itemId: 7);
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
var (items, _) = await sender.DeployTemplateAsync(Template.MultiTokenV2, "My Game Items", "MGI");
var (badges, _) = await sender.DeployTemplateAsync(Template.SoulboundItemsV2, "My Game Achievements", "ACH");

// A fixed-supply coin: deploy, then mint the whole supply once.
var (gold, _) = await sender.DeployTemplateAsync(Template.FungibleV5, "Gold", "GLD");
await sender.SendContractCallAsync(gold, ReferenceToken.MintFirst(key.Address, 1_000_000));
```

These examples use hashed storage and require the BLAKE3 opcode. Check the target network's
`blake3_opcode_activation_height` before deploying. Use `HashedStorage.GetTokenBalanceAsync` for
fungible v5 and `HashedStorage.GetItemBalanceAsync` for multi-token or soulbound v2. For older
contracts keep using `ReferenceToken.GetBalanceAsync` (v2/v4) or `ReferenceItems.GetBalanceAsync` (v1).
`Template.NftV5` and `Template.SecuredV3` are also available. Existing enum values are unchanged.

## Node discovery and native payloads

```csharp
var methods = await rpc.RpcSupportedMethodsAsync();
var network = await rpc.GetNetworkInfoAsync();
var proposals = await rpc.GovernanceListProposalsAsync();
var pools = await rpc.ListDexPoolsAsync(new { limit = 10, light = true });
var vote = NativePayloads.GovernanceVote(proposalId: 3, approve: true);
var bytes = vote.ToBincode(); // Encoding only. No submission.
```

RPC discovery lists methods implemented by the node. A gateway can restrict them, and a transaction
may require network activation. Check network info, simulate and inspect the receipt. For operator-only
methods use an authenticated HTTP client only on a trusted server. See the
[RPC specification](https://github.com/Boing-Network/boing.network/blob/main/docs/RPC-API-SPEC.md)
for filters, response fields and authorization.

## Lower level

```csharp
var tx = new Transaction(nonce, key.Address, new TransferPayload(to, amount));   // default access list
var signedHex = TxSigning.SignHex(tx, key, await rpc.GetChainIdAsync());
var txId = await rpc.SubmitTransactionAsync(signedHex);
```

The byte layout is documented at [Sign without the SDK](https://docs.boing.network/developers/sign-without-sdk/)
and in [BOING-SIGNED-TRANSACTION-ENCODING.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-SIGNED-TRANSACTION-ENCODING.md).

## Scope

Consensus reports and bridge claims take already encoded evidence. The SDK does not produce validator
certificates or bridge attestations. Higher-level TypeScript features such as route planning, marketplace
settlement checks and browser wallet integration do not all have C# equivalents.

## Releasing (maintainers)

Bump `<Version>` in `src/Boing.Sdk/Boing.Sdk.csproj`, add a CHANGELOG entry, merge, then push a tag
`boing-sdk-dotnet/v<version>`. The `boing-sdk-dotnet-publish.yml` workflow tests, packs and pushes to nuget.org
through trusted publishing (no stored API key). It needs the repository variable `NUGET_USER` (the nuget.org
profile name) and a nuget.org trusted publishing policy for this repository and workflow file.

## Tests

```bash
cd boing-sdk-dotnet && dotnet test
```
