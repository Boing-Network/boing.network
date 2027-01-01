---
title: C# SDK
description: Use BoingNetwork.Sdk in Unity, Godot 4 and .NET to read inventory, verify wallet sign-in and grant game items on testnet.
---

Use `BoingNetwork.Sdk` for Unity, Godot 4 with C# and .NET game servers. Browser games and Node.js servers can use the [TypeScript SDK](/developers/sdk/). Both examples read item 7 from the same kind of multi-token contract.

## Install

**Godot 4 with C# or .NET 6 and later** — Run this command in the folder containing your game's or server's `.csproj` file.

```bash
dotnet add package BoingNetwork.Sdk
```

**Unity 2021.2 and later** — Install [NuGetForUnity](https://github.com/GlitchEnzo/NuGetForUnity), then search for and install `BoingNetwork.Sdk`. The package targets .NET Standard 2.1 and uses the `Boing` namespace.

## Read a player's inventory

Start on public testnet (chain ID 6913). Pass the address of your deployed reference multi-token contract and the player's wallet address as 32-byte hex strings. You can run this read in the game client without a key.

```csharp
using Boing;
using System.Numerics;
using System.Threading.Tasks;

public class Inventory
{
    private readonly BoingRpcClient rpc =
        new BoingRpcClient(BoingRpcClient.TestnetUrl);

    public Task<BigInteger> SwordCountAsync(
        string itemsContract, string playerAddress)
    {
        return ReferenceItems.GetBalanceAsync(
            rpc, itemsContract, playerAddress, itemId: 7);
    }
}
```

Display the returned count next to the sword. If the read fails, mark the last count as stale. A successful read of zero means the player owns no swords.

## Verify wallet sign-in on the server

Issue a short-lived, single-use challenge tied to the game, player address and session. Have the player sign the exact message in Boing Express with `boing_signMessage`. Verify it against the message stored on your server.

```csharp
bool valid = BoingKey.VerifyMessage(
    playerAddress, message, signatureHex);
```

Reject invalid signatures, expired challenges and mismatched sessions. Consume the challenge atomically before opening a session. A balance lookup alone cannot prove control of an address.

## Award a sword on the server

Use a funded testnet key authorized to mint on the items contract. Keep it on the server. Share one `BoingSender` per signing account to order transactions. In this example, `rpc` is the testnet client and `key` is the server's `BoingKey`.

```csharp
var sender = new BoingSender(rpc, key);
```

After verifying the player earned the reward, use the shared sender in your asynchronous reward handler.

```csharp
var mint = ReferenceItems.Mint(
    Hex.Decode32(playerAddress), itemId: 7, amount: 1);
var sent = await sender.SendContractCallAsync(itemsContract, mint);
var receipt = await rpc.WaitForReceiptAsync(sent.TxId);
if (!receipt.Success)
    throw new System.Exception(receipt.Error);
```

Refresh the inventory after success. For a repeatable test, record the count before the award and check that it increased by one. Testnet resets can clear deployed contracts and balances.

For production reward handling, assign a unique reward ID and store the signed transaction with it before submission using `BoingSender.OnSigned`. If a request times out, check the stored transaction ID before retrying. Reuse the signed bytes to avoid granting a second sword.

See the [C# SDK source and recovery example](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk-dotnet), [game integration guide](/developers/build-a-game/) and [token and item templates](/developers/tokens-and-items/).
