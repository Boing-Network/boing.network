---
title: Media blobs
description: L1 PutBlob / announce path, PHASE7 256 MiB cap, and download ACL notes for public testnet.
---

Boing stores content-addressed **media blobs** on L1 (NFT media and related workloads). Admission and caps are height-gated; clients should call **`boing_getMediaBlobParams`** before large puts.

## Live snapshot (public testnet)

From a probe of `boing_getMediaBlobParams`:

| Field | Value |
|-------|-------|
| `activationHeight` | **1200** |
| `active` | `true` |
| `phase7CapActivationHeight` | **1306** |
| `phase7CapActiveAtTip` | `true` |
| `effectiveMaxBytesAtTip` | **268435456** (256 MiB) |
| `aclActivationHeight` | **1317** (downloads private by default) |
| `blobsRootHeaderActivationHeight` | **260000** (block header commits to the blob root) |
| `maxBytes` (baseline field) | Still reports the smaller baseline; **effective** tip cap is what matters for admission |

The 256 MiB consensus cap does not imply the public HTTP endpoint accepts that request size. The hosted gateway limits request bodies to 8 MiB, including JSON encoding.

Operators must keep **identical** activation / PHASE7 env across validators; partial rolls fork admission. The hosted public testnet coordinates admission at height **1200**; PHASE7 cap at **1306**.

## What a blob costs

:::caution[Not in the mainnet beta]
Media blobs are **off** in the mainnet beta (no launch date set). They work on public testnet today. There is **no date yet** for blobs on mainnet: they need their own review and will be turned on later by a node release at an announced activation height. A testnet reset deletes all blobs. For launch, keep item art and metadata on your own CDN or IPFS and store only the URI or hash on chain.
:::

Blob gas depends on size and retention:

```text
gas = (21,000 + 16 × ceil(bytes / 32)) × retention multiplier
```

| Retention | Multiplier | Meaning |
|-----------|-----------|---------|
| Prunable | ×1 | Kept for a TTL you choose, **1 to 1,000,000 blocks** (about 23 days at one block every two seconds, longer when idle). Nodes may drop it after that. Extend with `RenewMediaBlobPin` (up to 1,000,000 blocks per renew) |
| Forever | ×10 | Prepaid, best-effort permanent storage |

At the current micro-fee schedule (gas × 10^12 base units × 1%, so 10^-8 BOING per gas), rough costs are:

| Size | Prunable | Forever |
|------|----------|---------|
| 100 KiB | ~0.00072 BOING | ~0.0072 BOING |
| 1 MiB | ~0.0055 BOING | ~0.055 BOING |

These are estimates. Fee policy can change and operators may add pin fees, so read `boing_getNetworkFeePolicy` and `boing_getMediaBlobParams`, or simulate the transaction, before quoting a price to players. Inline `PutBlob` is preferred up to 1 MiB; above that, use `BlobAnnounce` plus P2P delivery.

From Boing Express, a dApp requests a blob with `boing_sendTransaction` type `put_blob` and `retention: "forever"` or `{ "kind": "prunable", "ttl_blocks": N }`.

## RPC surface (selection)

| Method | Use |
|--------|-----|
| `boing_getMediaBlobParams` | Caps, activation, gas / checklist knobs |
| `boing_getBlobMeta` / `boing_getBlob` | Metadata / bytes |
| `boing_getBlobAccess` | Access / ACL-related metadata |
| DAS / sample / serve-challenge methods | Availability sampling and challenges |

Wallet **publish sessions** for PutBlob (`boing_requestPutBlobSession`) are an **Express-side** flow, not a `boing-node` JSON-RPC method.

## Download gating

Phase **34** introduces deployer-owned download ACL behavior (wallet proof for publisher / grantee; operator token override paths on explorer). Details: [BOING-L1-MEDIA-BLOBS.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-L1-MEDIA-BLOBS.md) and [HANDOFF_BLOB_DOWNLOAD_ACL.md](https://github.com/Boing-Network/boing.network/blob/main/docs/HANDOFF_BLOB_DOWNLOAD_ACL.md). Observer streams bytes via its own `/api/blob/download` path when authorized.

## Honest limits

Several PHASE checklist items remain scaffolded (for example ReservedRealV1 verifier, optional BLS committee flip). Treat opaque DAS proofs as **not** full availability evidence until verify is implemented. Re-read `capActivationChecklist` on the live params object before ops changes.
