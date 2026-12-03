---
title: Sign without the SDK
description: Build and sign Boing transactions from Godot, Unity, Unreal, Python or any language without JavaScript. Byte layout, signing digest and a test vector.
---

**Using C# (Unity, Godot, .NET)?** Use the [C# SDK](https://github.com/Boing-Network/boing.network/tree/main/boing-sdk-dotnet) instead of this page; it implements everything below and is tested against the same vectors.

For other languages, you have two options:

1. **Run a small Node service** next to your game server that uses the [TypeScript SDK](/developers/sdk/), and call it over HTTP. This is the least work.
2. **Sign natively** with any Ed25519 and BLAKE3 library, following this page. Reads are plain JSON-RPC in every language.

You need three things: **bincode** encoding (simple little-endian layout, below), **BLAKE3**, and **Ed25519**. Libraries exist for all common engines and languages.

## 1. Encode the transaction

A `Transaction` is four fields, back to back:

| Field | Encoding |
|-------|----------|
| `nonce` | `u64` little-endian (8 bytes) |
| `sender` | 32 raw bytes (the Ed25519 public key) |
| `payload` | `u32` LE variant index, then the variant's fields |
| `access_list` | `read` then `write`, each a `u64` LE count followed by 32-byte account ids |

The payloads a game usually needs:

| Index | Payload | Fields after the `u32` index |
|-------|---------|------------------------------|
| 0 | Transfer | `to` (32 B), `amount` `u128` LE (16 B, base units; 1 BOING = 10^18) |
| 1 | ContractCall | `contract` (32 B), `calldata` as `u64` LE length + bytes |
| 9 | Batch | up to 16 transfers or calls ([details](https://github.com/Boing-Network/boing.network/blob/main/docs/NATIVE-BATCH-TRANSACTIONS.md)) |

Byte vectors and strings are a `u64` LE length followed by the bytes. `Option` is `0x00` for none, or `0x01` followed by the value.

**Access list:** declare every account the transaction reads or writes. A transfer lists the sender in `read` and `write` and the recipient in `write`. A contract call lists the sender and the contract. If you are unsure, call `boing_simulateTransaction` with the unsigned transaction (a zero signature is fine) and use its `suggested_access_list`; `access_list_covers_suggestion` tells you whether yours is enough.

## 2. Hash and sign

Ed25519 signs a 32-byte BLAKE3 digest, not the encoded transaction:

```text
digest = BLAKE3( "BOING_TX_V2"              11 ASCII bytes
               ‖ chain_id   u64 LE          6913 testnet, 6914 mainnet
               ‖ nonce      u64 LE
               ‖ sender     32 bytes
               ‖ payload    bincode
               ‖ access_list bincode )
signature = Ed25519_sign(secret_seed, digest)
```

Read `chain_id` from `boing_getNetworkInfo` (or `boing_health.tx_signing.chain_id`) instead of hard-coding it, so the same build works on testnet and mainnet. A tx without the chain id (the legacy digest) is rejected on testnet from height 900 and on mainnet from genesis.

## 3. Build the signed bytes and submit

```text
signed = transaction_bytes ‖ u64 LE 64 ‖ 64 signature bytes
```

Send `0x` + hex of `signed` to `boing_submitTransaction`. Leave off the optional trailing tip and gas-limit fields unless you need them (see the full spec below).

## Test vector

Check your implementation against this before you touch the network. Ed25519 is deterministic, so you must match every byte.

| Input | Value |
|-------|-------|
| Secret seed | 32 bytes of `0x07` |
| Public key (sender) | `ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c` |
| Chain id | 6913 |
| Nonce | 3 |
| Payload | Transfer of **5** base units to 32 bytes of `0x09` |
| Access list | empty (fine for a hashing test; a real transfer needs one) |

Payload bincode:

```text
00000000 0909090909090909090909090909090909090909090909090909090909090909 05000000000000000000000000000000
```

Digest:

```text
d88a23702aa0c376d9e0f3b6a2c2948058fecda14b95d26843f5f902ece87899
```

Signed transaction:

```text
0300000000000000
ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c
00000000 0909090909090909090909090909090909090909090909090909090909090909 05000000000000000000000000000000
0000000000000000 0000000000000000
4000000000000000
32298408431b5d341b380d6677f6a42d8c359026411d62bf5f7bdf12858d4990a1a7add651ae8edad6456f557833beed5167eced1509afe9bfcd5aac830ac807
```

(Spaces and line breaks added for reading; the real bytes are one continuous string.)

More vectors, including access lists, tips and gas limits, are in [tx-signing-golden-vectors.json](https://github.com/Boing-Network/boing.network/blob/main/docs/fixtures/tx-signing-golden-vectors.json). The Rust and TypeScript implementations are tested against the same file.

## Verify wallet sign-in from any language

The sign-in flow in [Build a game](/developers/build-a-game/) works the same on a non-JS server. Boing Express's `boing_signMessage` signs `BLAKE3(utf8(message))` with Ed25519, so verify with `Ed25519_verify(public_key = address bytes, message = BLAKE3(utf8(message)), signature)`.

## Further reading

- Full encoding spec, every payload, tips and gas limits: [BOING-SIGNED-TRANSACTION-ENCODING.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-SIGNED-TRANSACTION-ENCODING.md)
- Contract calldata for the reference token, NFT and multi-token: [Tokens, NFTs & game items](/developers/tokens-and-items/)
