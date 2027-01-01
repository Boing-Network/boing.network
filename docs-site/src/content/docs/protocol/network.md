---
title: Network & activations
description: Public testnet identity, tip fields, and activation heights from the live boing-node RPC.
---

The public testnet uses chain **6913**. Check `boing_getNetworkInfo` for the current head, finalized height, validator count and activation settings. These values were checked on 27 December 2026 at finalized block **362,509**.

## Identity

| Field | Value (public testnet) |
|-------|-------------------------|
| `chain_id` | **6913** |
| `chain_id` hex | **`0x1b01`** (SDK: `BOING_TESTNET_CHAIN_ID_HEX`) |
| `chain_name` | Boing Testnet |
| Public RPC | `https://testnet-rpc.boing.network/` |
| Consensus model | `locked_two_phase_bft` since block 280,000, with `commit_certificate` finality |
| Validator set | Read `consensus.validator_count` on each check. Membership can change between epochs. |
| Native symbol | **BOING**, 18 decimals |

Mainnet beta **6914** is postponed with no launch date or public RPC. The planned beta starts with one validator and a restricted feature set. Independent audits remain incomplete.

## Tip fields

From the same method: `head_height`, `finalized_height`, `latest_block_hash`, plus `chain_native` aggregates (`account_count`, `total_balance`, `total_stake`, …). Use these for dashboards — do not invent circulating-supply definitions from them (`rpc.not_available` currently includes `staking_apy`).

**Finality.** Check the receipt status and compare its block height with `finalized_height`. Finality requires a commit certificate. Block time targets two seconds when transactions are pending. A quiet testnet can stay at the same height.

## Gated heights (testnet 6913)

The [testnet preset](https://github.com/Boing-Network/boing.network/blob/main/crates/boing-node/src/network_preset.rs) supplies historical activation heights. All rows below have activated on chain 6913 except the scheduled change at 420,000.

| Knob | Height | Meaning (short) |
|------|--------|-----------------|
| Native base units | **1050** (`native_currency.base_units_from_height`) | Ledger uses 18-decimal base units from this height |
| Media blob admission | **1200** (`boing_getMediaBlobParams.activationHeight`) | Put/Announce path active |
| PHASE7 256 MiB cap | **1306** (`phase7CapActivationHeight`) | Cap active at tip when `phase7CapActiveAtTip` is true |
| Download permissions | **1317** | Media downloads private by default |
| Storage tree v2 | **1500** | 256-bit contract storage routing |
| Account tree v3 | **1500** | Full 256-bit account-key routing |
| VM hardening | **1500** (`vm_hardening_activation_height`) | Hardening rules from this height |
| Equivocation slash | **1600** | Slash path for equivocation |
| VM jump strict | **1600** | Strict jump rules |
| QA canonical | **1700** | On-chain QA policy / public Unsure pool semantics |
| Native vesting | **177,700** | Vesting schedules and claims |
| Anchor rotation | **225,000** | Keyed validator anchor |
| Transaction 33 | **228,000** | Aggregate appeal resolution refused in execution |
| VM and header | **260,000** | Up-front gas reservation, Blake3 opcode and blob root |
| Consensus v2 | **280,000** | Prepare and commit votes with certificates |
| Native multisig and Base bridge rules | **300,000** | Protocol activation only. Verify external bridge services separately. |
| Strict nonces | **340,000** | Each sender must use the next nonce |
| Execution safety | **420,000 (scheduled)** | Mixed blocks execute in order. Only independent, fully declared transfer-only blocks qualify for parallel execution. |

**Upgrade before 420,000.** [Install `testnet-v0.1.40`](/nodes/run-a-node/) and confirm that `execution_safety_activation_height` is `420000`. See the [execution rules](https://github.com/Boing-Network/boing.network/blob/main/docs/EXECUTION-SAFETY.md).

QA v2, liveness slashing and governance consensus transactions have no activation height on this testnet. A missing field on an older node does not establish activation.

Current node builds apply these heights automatically on chain 6913. A node running an older build forks at the first height it doesn't know; see [Troubleshooting](/nodes/troubleshooting/#stops-at-a-specific-height).

## Client hints

The current source defaults are advisory. Running nodes may advertise earlier versions in `client_hints` on network info and health.

- `min_wallet_version`: **0.1.18**
- `recommended_wallet_version`: **0.1.27**
- `recommended_sdk`: **0.9.0**
- `sdk_npm_package`: **`@boing-network/boing-sdk`**

## Machine-readable pointers

- Repo metadata: [chain-metadata.json](https://github.com/Boing-Network/boing.network/blob/main/docs/chain-metadata.json)
- HTTP discovery: `/.well-known/boing-rpc`, `/openapi.json`, `/live`, `/ready`
