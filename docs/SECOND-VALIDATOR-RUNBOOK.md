# Second validator / path toward HA (H10)

**Goal:** Sync an independent second validator on testnet chain **6913**, register it in open mode and verify the live validator count.
**Do not claim HA or multi-validator BFT** until a live tip reports `validator_count >= 4` with matching sets and quorum commits under load.  
**Claim after close:** “second validator live; single-machine residual closed” — **not** BFT HA.  
**Capacity:** Allow for peak sync load and monitor memory and storage during catch-up.

Related: [PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md](PUBLIC-RPC-NODE-UPGRADE-CHECKLIST.md), [RUNBOOK.md](RUNBOOK.md) §8.1, [TESTNET.md](TESTNET.md), [TESTNET-VALIDATOR-GUIDE.md](TESTNET-VALIDATOR-GUIDE.md), [MAINNET-READINESS.md](MAINNET-READINESS.md) (H10).

## Quorum honesty (read first)

Quorum here is **`floor((n + f) / 2) + 1`** with `f = (n − 1) / 3` (integer division). It equals the classic `2f+1` when `n = 3f+1`, and keeps any two quorums overlapping in more than `f` validators for every other `n` (security review 2026-11; before that a bare `2f+1` gave `n = 2` / `n = 3` a quorum of **1**, so two honest validators could each commit a different block at the same height):

| Validators `n` | `f` | Quorum | What you get |
|----------------|-----|--------|--------------|
| **1** | 0 | 1 | Single-validator soak — **not HA** |
| **2** | 0 | 2 | Both votes required: no forks, but **either validator offline halts** the chain — **not HA** |
| **3** | 0 | 2 | Tolerates one offline validator, `f = 0` — **not BFT** |
| **4** | 1 | 3 | First classic Byzantine threshold (`f = 1`) |

Anchor mode applies the same formula over the active anchors (1→1, 2→2, 3→2, 4→3).

## Path Open — second validator on live testnet 6913 (preferred)

Live tip already uses open registration (`boing_getValidators.mode == "open"`). Do **not** flip to a static two-key `BOING_VALIDATORS` set on the mid-flight ledger without a dedicated cutover.

1. Provision independent storage and a unique peer identity.
2. Generate a distinct validator key and protect it with the host secret store.
3. Follow the [validator guide](TESTNET-VALIDATOR-GUIDE.md) to start the companion node.
4. Match the live network activation heights and validator settings.
5. Wait until the node syncs near tip (large PutBlob blocks need 2 GiB RAM; watch OOM).
6. Fund the owner (≥ **100 BOING** bond + fees) via faucet / operator; then:

   ```bash
   # From a machine with boing CLI; keys via env/files — never paste into chat logs casually
   export BOING_VALIDATOR_KEY=<node-secret-hex>
   # owner may equal node key:
   boing validator register --rpc https://testnet-rpc.boing.network/
   ```

7. Wait for the next open-validator epoch boundary (`boing_getValidators.open.next_epoch_height`). Confirm `validator_count >= 2` and the new id `in_set: true`.
8. Messaging: **“second validator live; dual-proposer / open-set soak”** — not “HA”.

Public gateway may keep pointing at **testnet-1 only** (single-hop Free Worker).

## Path A — Companion full node only

Run a separate node with `BOING_VALIDATOR=0` — sync / RPC failover only; does **not** raise `validator_count`.

## Path B — Dual-validator static set (new nets / coordinated cutover)

For **new** private / mainnet nets (or a planned restart): shared `BOING_VALIDATORS` of length 2 + per-node `BOING_VALIDATOR_KEY`. Still **not** BFT HA.

## Path C — Four validators (minimum honest BFT claim)

`n ≥ 4` before any “multi-validator BFT” language.

## Checklist

- [ ] Live `boing_getNetworkInfo.consensus.validator_count` / `boing_getValidators.validator_count` ≥ 2
- [ ] Every node shares identical activation heights and chain id
- [ ] P2P peers connected; tip advances
- [ ] Copy reviewed: no “HA” / “BFT” wording unless `n ≥ 4`
- [ ] Gateway / origin gate still single-hop Free Worker (no Workers Paid)
