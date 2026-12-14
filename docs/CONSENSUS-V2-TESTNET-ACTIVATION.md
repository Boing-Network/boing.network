# Consensus v2 on the public testnet: activation runbook

**Status:** scheduled on testnet at block **280,000** (pinned 2026-12-14 for `testnet-v0.1.37`). Mainnet (6914) and new chains run consensus v2 from genesis. `testnet-v0.1.31` and `testnet-v0.1.32` first scheduled the switch at block 210,000, and the chain stalled at 209,999 because the only anchor had no key (below). The anchor rotation at 225,000 replaced it with the key-bearing `0x55bc…cce4`, which fixes that.

## Stall at 210,000 (2026-12-12)

The testnet's only anchor is the bootstrap account `0x0101…01` (`BOING_TESTNET_GENESIS_ACCOUNT`), and the hosted validator runs as that account without `BOING_VALIDATOR_KEY`. That account has no private key. Legacy consensus never needed one. Consensus v2 counts only anchor signatures, and every proposal, vote and timeout is signed. From 11:52 UTC the validator built block 210,000 every few seconds, but the engine dropped each one unsigned, so no v2 message was ever sent and no certificate exists anywhere. That made it safe to go back to legacy: no node has a v2 block.

Fix applied: `BOING_CONSENSUS_V2_FROM=off` on the hosted validator, its follower and the bootnode, then a release with v2 unscheduled. A node now logs an error at startup when v2 is scheduled and the local validator counts toward v2 quorums without a signing key.

Before scheduling v2 again: give the anchor a real key and make every node agree on the new anchor set (it is consensus-critical), then pick a new `H` with the steps below.

**Original plan (kept for the reschedule):** the testnet was to switch at a height pinned in a release.

## Checklist for 280,000

Every step before 280,000. The tip grows about 4,000 blocks a day, so 280,000 is around Dec 27 and 260,000 around Dec 22.

1. Merge, tag `testnet-v0.1.37`, and ship the listings/docs and Hub releases the usual way (see `node-release` notes in TESTNET.md section 9). Announce "required before 280,000".
2. **Remove `BOING_CONSENSUS_V2_FROM=off`** from the hosted validator, its follower, the bootnode and the Oracle follower. With `testnet-v0.1.37` a node with that value refuses to start (by design), so do this in the same window as the upgrade.
3. Upgrade the anchor (`0x55bc…cce4`) first, then the bootnode, followers and public RPC nodes. Check `boing_getNetworkInfo.consensus.consensus_v2_activation_height == 280000` on each.
4. Ask open validators (Hub users) to update: the Hub release pins `testnet-v0.1.37`. A node still on an older release stops at 279,999 rather than forking.
5. Watch the crossing (step 4 below). If the anchor does not produce 280,000 within a few minutes, check its log for v2 proposals before anything else; rolling back is only possible before 280,000.

## What changes at the activation height `H`

- Blocks at heights `>= H` are decided by the locked two-phase BFT (prepare + commit votes, timeouts, view changes) and are final only with a **commit certificate**. The validator stores each certificate under `chain/commit_certs/{h}.bin` and serves it on `/boing/commit-cert/1`.
- Blocks below `H` stay as they are: no certificate, imported through the legacy catch-up path.
- From `H`, a node with v2 on imports a synced block only together with a certificate that verifies against its validator set. Legacy vote gossip and bare-block catch-up are refused for heights `>= H`.
- `boing_getNetworkInfo` reports `consensus.model: locked_two_phase_bft`, `finality: commit_certificate` and `consensus_v2_activation_height: H`.

## Covered by tests

- `crates/boing-node/tests/consensus_v2_node.rs::single_validator_switches_to_v2_at_scheduled_height`: a running single-validator chain (the testnet shape) crosses `H`. Blocks below it carry no certificate and blocks from it on carry one. A fresh follower syncs across the boundary (legacy below, block + certificate above) and ends with the same state root.
- `...::soak_with_message_loss_and_restarts`: four validators with real block execution, 25% message loss, nodes going offline and back, and catch-up through block + certificate sync. Every height commits to one block everywhere, and all nodes reach the same tip after healing (3 seeds in debug, 12 in release).
- The `boing-consensus` bft simulators cover Byzantine validators (1 of 4, 2 of 7).

## Steps

The testnet has one hosted anchor validator (on our own server since 2026-12-05; formerly Fly `boing-testnet-1`), so the switch is a single coordinated release.

1. **Pick `H`.** Testnet only produces a block when a transaction is pending, so height grows slowly. Take the current tip from `boing_getSyncState` and add a margin that gives every operator time to upgrade, for example tip + 200. Announce `H` with the release.
2. **Pin it.** Set `BOING_TESTNET_CONSENSUS_V2_FROM = Some(H)` in `network_preset.rs`, update the `consensus_v2_defaults` test expectation, and ship a testnet release (see [TESTNET.md](TESTNET.md) section 9).
3. **Deploy the validator first** (the hosted validator on our server), then the bootnode (`bootnode.boing.network`) and any public RPC nodes. Check `boing_getNetworkInfo.consensus.consensus_v2_activation_height == H` on each.
4. **Watch the crossing.** At `H`, the validator log shows v2 proposals and commits, `chain/commit_certs/H.bin` appears, and the height keeps growing with faucet traffic. A follower started from an empty data dir must sync past `H` (this also exercises issue #190's bootnode fix).
5. **Rollback** (only before `H`): ship a release with `None` again (an env override no longer works once a height is pinned). After `H`, rolling back would fork nodes that have v2 on, so fix forward.

On the public testnet a node refuses to start when `BOING_CONSENSUS_V2_FROM` differs from the height pinned in its release. While v2 is unscheduled, `off` matches the pin and is accepted. **Before a release schedules v2 again, remove `BOING_CONSENSUS_V2_FROM=off` from the hosted validator, its follower and the bootnode**, or they will refuse to start on the new release. Devnets (other chain ids) can still override the height per node.

## Not needed for the switch

- No state migration: the safety state (lock and last vote) starts empty and is fsynced before the first v2 vote.
- No genesis or chain id change.
- Equivocation slashing for v2 (`ReportEquivocationV2`) runs only where both consensus v2 and equivocation slashing are active. Testnet's existing equivocation activation height applies.
