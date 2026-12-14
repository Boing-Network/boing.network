---
title: What is Boing
description: Independent Layer 1 with protocol-level Quality Gate — public testnet today; mainnet not live.
---

Boing Network is an **independent Layer 1**: its own accounts, VM, consensus, and JSON-RPC surface — not an EVM L2 or a fork of another chain.

**Quality, enforced by the protocol.** Deployments are screened by the **Boing Quality Gate** before they land on the ledger. That does **not** mean “scam-proof”; it means transparent automated checks plus a community path for edge cases.

## Status you should assume

| Network | Chain id | Status |
|---------|----------|--------|
| Public testnet | **6913** (`0x1b01`) | **Live** |
| Mainnet | **6914** (`0x1b02`) | **Beta postponed, no date set; not live yet** |

Testnet assets are for experimentation. The testnet **may be reset** (chain state wiped and restarted), so balances, tokens and contracts on it can disappear. Nothing on testnet carries over to mainnet. Do not treat them as mainnet claims or transferable real-world value.

### What a testnet reset wipes

A reset restarts the chain from a new genesis, so **all** chain state goes:

| On testnet before the reset | After the reset |
|---|---|
| BOING balances and nonces | Gone. Use the faucet again; nonces start at 0 |
| Deployed contracts (tokens, NFTs, multi-token items, pools) | Gone, along with every balance and item they held. Redeploy; the new addresses differ |
| `.boing` names | Gone. Register them again; the first to register a label gets it |
| Media blobs | Gone. Upload again |
| Your keys | Unchanged. Keys live in your wallet or server, not on chain, so your account ids stay the same |

Keep deploy and setup steps scripted, store contract addresses in config, and keep your own record of anything players earned on testnet if you want to honour it later. The chain will not do that for you.

### Mainnet beta date vs TGE

The **mainnet beta network** (chain id 6914) is postponed while security fixes continue, and **no launch date is set**. When a date is announced, it is a network date, not a token generation event (TGE) announcement. **No TGE date is set**, which is what "No TGE date" on boing.network means. The two statements do not conflict.

## Product map

| Product | Job | URL |
|---------|-----|-----|
| **Boing Express** | Non-custodial wallet; injects `window.boing` for dApps | [boing.express](https://boing.express) |
| **Boing Finance** | Swaps, pools, tokens, NFTs on Boing L1 (plus related tools) | [boing.finance](https://boing.finance) |
| **Boing Observer** | Explorer, QA visibility, chain reads | [boing.observer](https://boing.observer) |
| **Website** | Portal, faucet, resources, **PDF library** | [boing.network](https://boing.network) |

## What “native” means for builders

- Addresses are **32-byte AccountIds** (Ed25519 public keys), shown as `0x` + 64 hex.
- Transactions are **bincode-encoded** and signed with Boing domains (`BOING_TX_V2`, optional priority tip) — not Ethereum RLP / secp256k1.
- Prefer **`@boing-network/boing-sdk`** and live **`boing_getNetworkInfo`** over hardcoding heights or contract addresses.

For exact wire formats, see the [specifications](/resources/specialist-specs/). Printable overviews are in the [PDF library](/resources/pdfs/).
