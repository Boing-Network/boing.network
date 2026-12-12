# Stake-mode liveness slash (H2) — close path shipped

**Status:** **Shipped** as activation-gated consensus-ordered `ReportLiveness` (wire index **40**).  
**Default:** `BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT` unset / `never` / `off` → **never admitted** (safe for single-validator / open-jail soak).  
**Gate:** Mainnet readiness residual **H2** — **Closed** as the real stake-slash path (2026-11-12 Nico direction).

## What is live today

| Mode | Behavior | Stake burn? |
|------|----------|-------------|
| **Single-validator** | `tick_liveness` no-ops (`num_validators <= 1`) | No |
| **Open-validator** | Deterministic jail via `StateStore::apply_open_validator_block_hook` | No (jail only) |
| **Stake / static multi-validator** | `tick_liveness` wall-clock streak → diagnostics; diagnostics only: evidence needs a BFT quorum of attestations from the block's validator set (2 of 2, 3 of 4, …; security review 2026-11, M1), which the node does not collect yet | **Yes**, only via block execution of `ReportLiveness` after activation |

Tokenomics: `LIVENESS_SLASH_BPS` (10%) and `slash_liveness_stake` (covers `stake + pending_unbond`, escrow + appeals). Call site: VM `execute_report_liveness` ← `TransactionPayload::ReportLiveness`.

Regression: `cargo test -p boing-node --test liveness_slash` (leader timeout must not mutate committed stake outside execution) and `cargo test -p boing-node --test liveness_report_slash`.

## Evidence semantics (shipped)

**Kind B-lite — quorum miss attestations** (deterministic crypto; no wall-clock in the state root):

1. Attesters sign `BLAKE3(domain || height_le || offender || validator_count_le)` (`boing.liveness.miss.v1`).
2. Evidence needs `2f+1` distinct attesters with `f = (n−1)/3` (`n = validator_count` in the evidence).
3. Execution verifies signatures, burns via `slash_liveness_stake`, seeds `ConsensusSlashReason::Liveness` (idempotent per `(validator, height)`).
4. Mempool checks activation, evidence verify, offender ∈ set, and `validator_count == consensus.num_validators()`.

`tick_liveness` still uses a local streak ≥ `LIVENESS_MISS_THRESHOLD` before acting. No set size has a quorum of one any more (`quorum_size(n) = ⌊(n+f)/2⌋+1`, so `n = 2` needs both), so the node never queues a report on its own: that needs peer attestation collection (follow-up). Execution checks that `validator_count` equals the block's validator set size, that every attester and the offender are in that set, and that the evidence is for an earlier height.

**Do not** re-enable `slash_liveness_stake` from `tick_liveness` itself.

## Consensus v2 path: `ReportLivenessV2` (wire index 49, 2026-12-12)

The attestation path above never fires on consensus v2 (`tick_liveness` returns early) or in open mode. Under v2 the evidence is the **timeout certificates** the protocol already produces:

- A `TimeoutCert` for `(height, view)` is a BFT quorum of signed "we gave up on this view" messages. The view's leader is fixed by the validator set, so the certificate is signed proof that leader failed.
- **Leaders always propose** (decided 2026-12-12, after the audit). Where v2 liveness reports run, replicas always run their view timer, and a view-0 leader with an empty mempool proposes an empty block after one block time (a third of the view timeout). So a timed-out view, view 0 included, means its leader didn't propose: flooding a leader's mempool can't frame it any more. The cost is that an idle chain makes empty blocks.
- A report carries **5** certificates (`LIVENESS_V2_REQUIRED_TIMEOUTS`, so a rare network fault doesn't cost an honest leader 1%) for views the offender led, all within **1,000** blocks of the report (`LIVENESS_V2_WINDOW_BLOCKS`) and in the report block's stake-set epoch (the set only changes at epoch boundaries, so leaders re-derive exactly).
- Execution re-derives each leader from the block's validator set (`v2_leader_without_anchors`; round robin or VRF per `--leader-election`), verifies each quorum, and refuses certificates at or below the offender's previous liveness slash height, so evidence can't be reused.
- Penalty (decided 2026-12-12): **1%** of slashable stake (`LIVENESS_V2_SLASH_BPS`) and a **jail**: the stake-derived set skips the validator at refreshes until 1,000 blocks after the report's block (`LIVENESS_V2_JAIL_BLOCKS`). A later report needs certificates newer than that block. Appealable like other slashes.
- The jail only counts liveness slashes recorded from `max(liveness activation, consensus v2 activation)` on a node that runs the v2 schedule. From there the v1 `ReportLiveness` fails, so every new liveness slash is a v2 one and older v1 slashes don't jail anyone.
- Gas (audit 2026-12-12): 21,000 plus 3,000 per Ed25519 signature the evidence carries (`report_liveness_v2_gas`), charged up front, so a report that fails verification still pays for the checks.
- **Every node must run the schedule** (audit 2026-12-12): a node with liveness slashing and consensus v2 on, not in open mode, and without the stake-set config refuses to start. Otherwise it would fail reports that validators execute and fork off.
- Only for a stake validator set without anchors (`--validator-set stake`); open mode keeps its own jail rule, and testnet (open mode) is unaffected. Nodes collect certificates and queue the report themselves (`note_timeout_cert` / `maybe_queue_liveness_v2_report`).
- Gate: the same `BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT`, on a chain with consensus v2 active.

Tests: `crates/boing-node/tests/consensus_v2_node.rs::offline_validator_is_reported_from_timeout_certificates`, `crates/boing-execution/tests/liveness_v2.rs`, `stake_validator_set::tests::liveness_slash_jails_until_the_jail_ends`.

## Activation (coordinated)

```bash
# Example only — replace H well above tip; every validator/RPC node must agree
export BOING_LIVENESS_SLASH_ACTIVATION_HEIGHT=H
# or: --liveness-slash-activation-height H
```

Discovery: `boing_health` / `boing_getNetworkInfo` publish `liveness_slash_activation_height` (`null` = never).

Same rollout discipline as [GOVERNANCE-CONSENSUS-TX-ACTIVATION.md](GOVERNANCE-CONSENSUS-TX-ACTIVATION.md).

## Public testnet

Leave the env **unset** until an explicit soak decision. Open-mode jail remains the live liveness control on chain 6913.

## Refs

- Audit H2: Project store `docs/boing-network-protocol-audit.md`
- Code: `crates/boing-primitives/src/liveness.rs`, `crates/boing-execution` `execute_report_liveness`, `Node::tick_liveness` / `queue_liveness_report`
- Equivocation pattern: `crates/boing-node/tests/equivocation_slash.rs`
