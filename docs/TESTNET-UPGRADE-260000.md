# Public testnet upgrade at block 260,000 (December 2026)

**Status:** scheduled. Pinned in `BOING_TESTNET_UPGRADE_2026_12_FROM` (`crates/boing-node/src/network_preset.rs`), first released in `testnet-v0.1.32` (2026-12-12). **Every testnet node must run testnet-v0.1.37 or later before block 260,000.** testnet-v0.1.37 (2026-12-14) changes how QA pool votes are charged under the up-front VM gas rule, so from 260,000 an older node computes different results and stops following the chain. Native multisig and the Base bridge are **not** part of this upgrade any more: testnet-v0.1.36 moves them to block **300,000** with their hardening. testnet-v0.1.37 also schedules consensus v2 at **280,000** ([CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md)); remove `BOING_CONSENSUS_V2_FROM=off` from any node before upgrading, or v0.1.37 refuses to start.

One height turns on three rules, and switches one unsafe transaction off, that are built and tested but were never active on chain 6913:

| Rule | What changes from block 260,000 | Discovery |
|------|---------------------------------|-----------|
| Up-front VM gas (internal review 2026-11, VM-2) | A contract call, batch or deploy runs only if the sender holds the fee for the call's full gas budget (40M gas on testnet, about 0.4 BOING at the micro fee) plus tip and value. A tx that fails after VM work pays for the gas it used. Mainnet beta runs this from genesis. | behaviour only |
| Blake3 VM opcode `0x20` + hashed-key templates | The opcode exists, so the hashed-key templates (fungible v5, wBOING v2, secured v3, LP share v3, LP vault v4, multi-token v2) can deploy. Fungible v3 also becomes valid but is retired: deploy v5 ([HASHED-STORAGE-KEY-TEMPLATES.md](HASHED-STORAGE-KEY-TEMPLATES.md)). | `blake3_opcode_activation_height` |
| `blobs_root` in the block header (media blobs Phase 3) | Every block header carries `blobs_root_of_transactions`; blocks without it (or with a wrong one) are rejected. | `blobsRootHeaderActivationHeight` |
| ~~Native multisig and Base bridge~~ | Moved to block **300,000** in testnet-v0.1.36 (see [BOING-NATIVE-MULTISIG.md](BOING-NATIVE-MULTISIG.md) and [BOING-BASE-BRIDGE.md](BOING-BASE-BRIDGE.md)). | `bridge_activation_height` |
| QA pool votes under up-front gas (testnet-v0.1.37) | A QA pool vote reserves and pays for the deploy init work it can trigger (21,000 + 5,000,000 gas), the same as a direct deploy with init code. Every vote needs about 0.05 BOING free at the micro fee, or it fails with a 21,000-gas charge. | behaviour only |
| BLS aggregate appeal resolve (tx 33) refused (audit 2026-12-12) | **From block 228,000 in testnet-v0.1.35** (audit 2026-12-13 H1 moved it down from 260,000; `BOING_TESTNET_TX33_REFUSED_FROM`). `ResolveSlashAppealBlsAggregate` always fails in execution. Its BLS keys travel in the tx and aren't bound to the resolvers, so a block producer could otherwise decide any slash appeal. Resolve appeals with tx 32 until an on-chain BLS key registry exists. Mainnet refuses it from genesis. | behaviour only |

The heights are pinned in the testnet preset, so an operator only needs to run the release. A testnet node refuses to start if `BOING_VM_BLAKE3_OPCODE_ACTIVATION_HEIGHT` or `BOING_BLOBS_ROOT_HEADER_ACTIVATION_HEIGHT` is set to a different value (PR 321), so a leftover setting can't fork it.

## Why 260,000

The tip was about 194.6k on 2026-12-11 and the chain adds roughly 4,000 blocks a day (blocks are only produced when a transaction is pending, so this varies). Consensus v2 switches at 210,000. 260,000 leaves about 12 days after the v2 crossing for every operator to upgrade. Ship the release only once the v2 crossing is healthy.

## Covered by tests

- `crates/boing-node/tests/consensus_v2_node.rs::v2_chain_crosses_blobs_root_header_height`: a v2 chain crosses the header height (with Blake3 on at the same block); a fresh follower syncs block + certificate across it to the same state root, and a node without the gate refuses the first upgraded block instead of forking silently.
- `...::four_validators_cross_blobs_root_header_height`: four v2 validators commit across the height.
- `crates/boing-node/src/network_preset.rs::testnet_upgrade_2026_12_gates`, `crates/boing-execution/tests/vm_gas_accounting.rs`, Blake3 / template v3 unit tests in `boing-execution`.

## Steps

1. Release `testnet-v0.1.32` with this preset and announce block 260,000 as a **required** upgrade.
2. Deploy the hosted validator first, then the bootnode and RPC nodes. Check on each: `boing_getNetworkInfo.blake3_opcode_activation_height == 260000`.
3. Watch the crossing: the validator keeps committing with certificates, block 260,000's JSON has `blobs_root`, and a follower started from an empty data dir syncs past it.
4. Rollback only before 260,000 (a release with the heights removed). After it, fix forward.

## Still waiting (separate releases)

QA v2, liveness slashing, governance consensus txs and the BLS committee flip stay off until their known gaps are closed.
