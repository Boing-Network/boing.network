---
title: Quality Gate
description: Protocol-level deploy screening — automated gates plus on-chain Unsure pool semantics after QA canonical height.
---

## What it is

The **Boing Quality Gate** screens contract deployments against transparent rules before acceptance on the ledger. Automated checks handle clear Allow / Reject cases; unclear cases can go to a community **Unsure** review path.

The Quality Gate reduces risk; it does not guarantee that every deployed contract is safe.

## Live knobs

From height **`qa_canonical_activation_height`** (**1700** on public testnet 6913 as reported by the node):

- Block execution uses the **committed on-chain QA policy** (node-local config mainly gates mempool admission).
- **Unsure** deploys follow the on-chain public pool configuration.
- Related RPCs: `boing_getQaRegistry`, `boing_qaCheck`, `boing_qaPoolConfig`, `boing_qaPoolList`, `boing_qaPoolVote`, plus operator apply helpers when authenticated.

The public testnet reported `source: "canonical"` on 27 December 2026. Its pool allows public participation, requires at least two counted votes and uses a 300-block review window. Unresolved submissions expire as rejections. Read `boing_qaPoolConfig` for current thresholds and limits.

**QA v2 has no testnet activation height.** Validator-only voting and the ten-epoch wait for open validators belong to that later ruleset. The planned mainnet beta disables the review pool and rejects uncertain deployments.

## Purpose categories

Every deploy can declare a **purpose category**. The SDK and CLI set it for you on the reference templates: `token` for fungible tokens, `nft` for NFT and multi-token (game item) contracts, and `dapp` for pools.

| Category | Use it for |
|----------|-----------|
| `dapp` | General application contracts: game logic, marketplaces, escrow, pools |
| `token` | Fungible tokens (in-game currency) |
| `nft` | NFTs and multi-token item contracts |
| `entertainment` | Games and fun contracts that are not tokens or NFTs |
| `community` | Community, DAO or social contracts |
| `meme` | Meme tokens and novelty contracts |
| `tooling` | Developer tools and utilities |
| `other` | Anything else. **Must** include a `description_hash` of at least 4 bytes, or the deploy goes to the **Unsure** pool for community review |

Categories are case-insensitive. An unknown category is **rejected**. Leaving the category out is allowed and the deploy is judged on the bytecode alone.

**For a game:** deploy your currency with the reference fungible template (`token`), your items with the NFT or multi-token template (`nft`), and any custom game-logic contract as `dapp` or `entertainment`. Avoid `other`, since an Unsure deploy waits on community votes before it lands. On the mainnet beta there is no community review, so an Unsure deploy is **rejected** outright.

Bytecode rules that apply to every deploy: it must not be empty, must stay under the size limit (32 KiB), must contain only valid opcodes with no truncated `PUSH`, and must not match the blocklist. Check before paying fees with `boing_qaCheck`:

```json
{"jsonrpc":"2.0","id":1,"method":"boing_qaCheck","params":["0x<bytecode hex>","dapp"]}
```

The result is `allow`, `reject` (with `rule_id` and `message`) or `unsure`.

## Builder workflow

1. Prefer reference fungible / NFT templates and canonical deploy artifacts from the SDK.
2. Run `boing_qaCheck` / local QA tooling before paying fees on a doomed deploy.
3. Read Allow / Reject / Unsure outcomes on [Boing Observer](https://boing.observer).

## Further reading

- Plain-language: [QUALITY-ASSURANCE-NETWORK.md](https://github.com/Boing-Network/boing.network/blob/main/docs/QUALITY-ASSURANCE-NETWORK.md) · [PDF](https://boing.network/pdfs/QUALITY-ASSURANCE-NETWORK.pdf)
- Gate catalog: [QA-GATE-RULES.md](https://github.com/Boing-Network/boing.network/blob/main/docs/QA-GATE-RULES.md) · [PDF](https://boing.network/pdfs/QA-GATE-RULES.pdf)
