# Testnet anchor rotation: replace the keyless bootstrap anchor

**Status:** pinned for block **225,000** (`BOING_TESTNET_ANCHOR_ROTATION` in `crates/boing-node/src/network_preset.rs`). From 225,000 the only anchor is `0x55bcadacddcb2c333d62343033e40c7e0bbec7874a9691e22b4d6e1ac1cccce4`; the key was generated on 2026-12-12 on the hosted validator's machine (step 1) and is kept only in a user-only env file there and offline. Every testnet node must run a release with this pin before the chain reaches 225,000.

## Why

In open validator mode the public testnet (6913) has one anchor: the bootstrap account `0x0101…01` (`BOING_TESTNET_GENESIS_ACCOUNT`). Nobody holds a private key for it. The hosted validator runs as that account without `BOING_VALIDATOR_KEY`, and legacy consensus never needed a signature from it.

Consensus v2 counts only anchor signatures and signs every proposal, vote and timeout. At 210,000 on 2026-12-12 the validator could build blocks but never sign one, and the chain stalled at 209,999 (see [CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md)). Before v2 can be scheduled again, the anchor must be a validator with a real key.

Counting the open validators toward v2 quorums instead would not help on its own. The keyless anchor still could not sign, so all of the open validators would have to be online for every block.

## What the code does

`OpenValidatorParams::anchor_rotation` (`boing-state`) holds an optional `{ from_height, anchors }`. For a block at height `h`, `anchors_at(h)` returns the rotation's anchors when `h >= from_height`, and the original anchors before that. That set is used for:

- the consensus set (anchors ∪ active open validators), and with it the leader schedule and liveness accounting (`OpenValidatorRegistry::consensus_set(params, h)`);
- the anchor-only quorum in legacy consensus and the counting set of consensus v2 (`BoingNode::sync_open_validator_set` takes the set for the next height);
- QA v2 reviewer eligibility of anchors (`vm.rs`).

An id that is an anchor before or after the rotation can never register as an open validator. `boing_getValidators` reports the current anchors and the scheduled `anchor_rotation`.

The testnet pins the rotation in the preset (`BOING_TESTNET_ANCHOR_ROTATION = Some((height, pubkey))`). `BOING_ANCHOR_ROTATION=<height>:<hex pubkey>[,<hex pubkey>...]` sets one on a network that pins none (devnets, tests). On a network with a pin, a different value makes the node refuse to start.

Tests: `boing-state` `anchor_rotation_switches_set_at_height`; `open_validator_set.rs` `anchor_rotation_hands_the_chain_to_the_new_anchor_at_its_height`; `consensus_v2_node.rs` `keyless_anchor_cannot_commit_under_v2` (the 2026-12-12 stall) and `rotated_keyed_anchor_commits_under_v2` (the testnet shape: keyless anchor, then a keyed one, then v2 with certificates; the old node follows by certificate).

## Steps

1. **Make the key.** Generate a fresh Ed25519 key for the new anchor on the validator host (a raw 32-byte seed as hex, the `BOING_VALIDATOR_KEY` format). Store it only in the node's env file, readable by its user alone. Its public key is the new anchor id. Never paste the secret into chat, a repo or a ticket.
2. **Pin it.** Set `BOING_TESTNET_ANCHOR_ROTATION = Some((R, <pubkey bytes>))`, with `R` = current tip plus a margin that gives every operator time to upgrade. Ship a testnet release and announce `R` as a required upgrade.
3. **Run two nodes across `R`.** The handover needs no restart at `R` itself:
   - Keep the current validator (keyless, `0x0101…`) running. It decides every block up to `R - 1`. **Upgrade it to the rotation release before `R`** and check that its own `boing_getValidators.open.anchor_rotation` is non-null. On an older release it doesn't know about the rotation, so it keeps proposing as `0x0101` from `R` on. Every upgraded node rejects those blocks, but any node still on the old release follows them onto a fork.
   - Make sure nothing else can start as `0x0101` on an old release: stopped rollback containers (`*-old-*`), the Fly `boing-testnet-1` machine (stopped and cordoned since 2026-12-05) and any node started with `BOING_VALIDATOR=1` and no `BOING_VALIDATOR_KEY`. Keep them stopped with no restart policy, or remove them.
   - Before the chain reaches `R`, start a second validator node with `BOING_VALIDATOR=1` and `BOING_VALIDATOR_KEY=<new key>` on the new release. Until `R` it is not in the set and simply follows.
   - From `R` the new node is the only anchor and proposes. The old node drops out of the set and follows. Retire it, or keep it as a follower.
   - Upgrade the bootnode and RPC nodes to the release before `R`. Check `boing_getValidators.open.anchor_rotation` on each.
4. **Then schedule consensus v2** at a height after `R` (see [CONSENSUS-V2-TESTNET-ACTIVATION.md](CONSENSUS-V2-TESTNET-ACTIVATION.md)). The new anchor alone is a v2 quorum (1 of 1).

**Rollback** before `R`: ship a release with `None` again. After `R`, nodes without the rotation reject the new anchor's blocks, so fix forward.

## After the rotation: running the only anchor

Since block 225,000 the new anchor (`0x55bc…cce4`) is the only node that can produce and commit blocks. Open validators can propose but never commit without its vote. If it is offline, the chain stops (no fork, no lost funds) until it is back.

- **Back up its data folder daily**, with the node stopped or from a filesystem snapshot. Keep at least one copy off the host. The key lives only in the node's env file; back that file up separately and offline, never next to the data.
- **Keep a cold standby, not a hot one.** A second machine may follow the chain as a plain node (no `BOING_VALIDATOR_KEY`). Never start a second node with the anchor key while the first might still be running: two nodes signing as the anchor is equivocation.
- **Cutover to the standby:** stop the old anchor for good first (stop it, disable its restart policy, and confirm its process is gone). Check the standby is at the tip and its head hash matches the public RPC. Then restart the standby with `BOING_VALIDATOR=1` and the anchor's `BOING_VALIDATOR_KEY`.
- **Resyncing the anchor after data loss: start it without the key first.** A node that holds the anchor key refuses catch-up blocks that name itself as proposer unless it holds its own vote for them (`ForgedOwnProposal`, `node.rs`). After data loss it holds none, so with the key set it cannot resync its own chain and the network stays halted. Instead:
  1. Restore the newest data backup if you have one; otherwise start from the daily snapshot ([snapshot-testnet release](https://github.com/Boing-Network/boing.network/releases/tag/snapshot-testnet)) or from genesis.
  2. Start the node **without** `BOING_VALIDATOR_KEY` (and with `BOING_VALIDATOR=0`), connected to the bootnode, and let it sync to the last committed block. Compare the head hash with the bootnode or the Oracle follower.
  3. Stop it, put the key back, and start it as the validator. It proposes from the next height.
- **Watch it.** The status page and the every-minute failover check alert when the height stops moving. A stalled anchor with no data problem usually recovers with a restart, which also resets a stuck view.
