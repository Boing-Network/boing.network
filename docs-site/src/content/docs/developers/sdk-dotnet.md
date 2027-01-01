---
title: C# SDK
description: Use BoingNetwork.Sdk in Unity, Godot 4 and .NET to read inventory, verify wallet sign-in and grant game items on testnet.
---

Use [BoingNetwork.Sdk 0.2.0](https://www.nuget.org/packages/BoingNetwork.Sdk/0.2.0) for Unity, Godot 4 with C# and .NET game servers. Browser games and Node.js servers can use the [TypeScript SDK](/developers/sdk/). Both examples read item 7 from the same kind of multi-token contract.

## Install

**Godot 4 with C# or .NET 6 and later** — Run this command in the folder containing your game's or server's `.csproj` file.

```bash
dotnet add package BoingNetwork.Sdk --version 0.2.0
```

**Unity 2021.2 and later** — Install [NuGetForUnity](https://github.com/GlitchEnzo/NuGetForUnity), then search for and install `BoingNetwork.Sdk` 0.2.0. The package targets .NET Standard 2.1 and uses the `Boing` namespace.

## Read a player's inventory

Start on public testnet (chain ID 6913). Pass the address of your deployed **multi-token v2** contract and the player's wallet address as 32-byte hex strings. You can run this read in the game client without a key.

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
        return HashedStorage.GetItemBalanceAsync(
            rpc, itemsContract, playerAddress, itemId: 7);
    }
}
```

For v1 items use `ReferenceItems.GetBalanceAsync`. A failed read means the balance is unknown.

## Discover network features

Version 0.2.0 covers 82 RPC methods and 51 native transaction variants. In an async method, check the target network before using your game’s contract addresses.

```csharp
var rpc = new BoingRpcClient(BoingRpcClient.TestnetUrl);
if (await rpc.GetChainIdAsync() != 6913)
    throw new System.Exception("Wrong network");
var info = await rpc.GetNetworkInfoAsync();
var methods = await rpc.RpcSupportedMethodsAsync();
var pools = await rpc.ListDexPoolsAsync(new { limit = 10 });
```

New RPC methods return `JsonElement`. Use `NativePayloads` to construct staking, name, governance, bridge, vesting and multisig transactions. Consensus reports and bridge claims require encoded evidence from the caller. Check activation and permissions before submitting. Keep operator headers off player devices.

## Choose a template

For new deployments on networks with the BLAKE3 opcode, use `Template.MultiTokenV2`, `SoulboundItemsV2`, `FungibleV5`, `SecuredV3` or `NftV5`. Compare `blake3_opcode_activation_height` with `head_height` in network info. Use `ReferenceNft` to build v4 and v5 NFT calls.

New fungible v4 deployments now set the deployer as administrator during deployment. Their transaction IDs change. Existing contracts keep their storage layout. Read v5 token balances with `HashedStorage.GetTokenBalanceAsync` and v2/v4 balances with `ReferenceToken.GetBalanceAsync`.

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
