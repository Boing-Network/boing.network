# Features built but not scheduled: what still blocks each one

Written 2026-12-12 after the testnet upgrade at block 260,000 was scheduled (up-front VM gas, Blake3 opcode + fungible template v3, `blobs_root` in the header; [TESTNET-UPGRADE-260000.md](TESTNET-UPGRADE-260000.md)). The six features below stay off on every network until their gaps close.

| Feature | Gap | Status |
|---|---|---|
| Governance consensus txs (37–39) | Passed with 2/3 of stake *cast*, no turnout floor; ballots kept the stake held at vote time. | **Fixed** on branch `governance-turnout`: cooling needs cast stake ≥ 1/3 of all bonded stake, re-measured from current stake. Remaining: testnet's total bonded stake is ~300 BOING and the anchor bonds 0, so whoever bonds a few hundred BOING still controls testnet governance. Give the anchor real stake (or count only validator-set members) before a testnet height. |
| QA v2 | Default pool needed 10,000 BOING bonded per reviewer; testnet can't fund that. | **Fixed** on branch `qa-v2-testnet`: per-network reviewer stake, testnet = 100 BOING. Ready for a height. |
| Native multisig | No read RPC, no SDK, no wallet or explorer support, no design review. | **RPC + SDK done** on branch `multisig-rpc` (`boing_getMultisig`, builders, golden vectors). Remaining: Boing Express signing UI, Observer display (other repos), and the design review. |
| Liveness slashing | See below. | Design decision needed. |
| BLS committee flip (tx 33) | See below. Security issue found. | Mempool refusal merged (PR 319); execution refuses it from testnet 260,000 / mainnet genesis; on-chain key registry needed. |
| Boing ↔ Base bridge | Base Sepolia vault and attestor relayer not deployed. | Operator steps below. |

## Liveness slashing

What the code does today:

- `Node::tick_liveness` returns immediately when consensus v2 is active, and in open-validator mode. Testnet runs open mode and switches to v2 at 210,000, so liveness slashing could never fire there.
- Evidence is a quorum of `LivenessMissAttestation`s ("validator X missed height H"), but nodes never gossip or collect them, so no node can build a report with more than one signer.
- One report burns 10% of stake (`LIVENESS_SLASH_BPS`). Under v2 a height can have several views, and "missed height H" doesn't say which view's leader failed.

Proposed design (needs your call before building, because it sets slashing economics):

1. **Evidence = timeout certificates.** Under v2, a `TimeoutCert` for `(height, view)` is already a quorum of signed "we gave up on this view" messages. The view's leader is deterministic (`leader(height, view)`), so a TC *is* signed evidence that that leader failed. No new gossip is needed; nodes already hold the TCs.
2. **Report = K TCs within a window.** `ReportLiveness` carries K TCs (suggest K = 3, matching `LIVENESS_MISS_THRESHOLD`) where the offender is the leader, all within the last N blocks (suggest 1,000, the open-mode liveness window). Execution re-derives each leader from the block's validator set and verifies each TC's quorum; each `(offender, height, view)` can be used once.
3. **Penalty:** keep 10%, or start lower (1%) for the first months, since honest nodes behind a bad network also miss views. Jail on first report either way.
4. Stake mode only (open mode keeps its jail rule), and only from a release height.

Estimated work: a new evidence version (wire index after 48), execution + mempool checks, TC retention on nodes, tests that mirror `equivocation_slash.rs`.

## BLS committee flip (tx 33): security issue

`ResolveSlashAppealBlsAggregate` (33) is admitted today, with or without the flip height. Execution verifies the aggregate signature against BLS public keys that the transaction itself carries (`signer_bls_pubkeys`), and **nothing binds those keys to the pinned resolvers' accounts**: no proof of possession is checked on this path, and the dual-key registry (`bls_dual_key_registry.bin`) is node-local, not chain state. Anyone who can get a tx 33 into a block can generate fresh keys for every pinned resolver, sign either outcome, and decide any pending slash appeal. The mempool only accepts tx 33 from a validator, but a block producer can include one directly.

Exposure today is low: the pinned set is the block's validator set (testnet: our anchor; mainnet beta: one team validator with slashing off). It becomes real as soon as outside validators are in the set.

- **Done (branch `bls-tx33-unbound-keys`):** nodes refuse tx 33 in the mempool. Node policy only, so no replay risk.
- **Done (consensus):** `ExecutionHistory::bls_aggregate_resolve_refused_from` makes tx 33 fail in execution from testnet block 260,000 (mainnet: genesis). Blocks below 260,000 replay unchanged, so history needs no check.
- **Needed:** add an on-chain BLS key registry: a `RegisterBlsKey { pubkey, pop }` tx from the validator's own account, PoP verified in execution, keys stored in state; tx 33 then looks keys up instead of carrying them. Only after that can the flip get a height.

## Base bridge: operator steps

From [BOING-BASE-BRIDGE.md](BOING-BASE-BRIDGE.md); all need your keys and accounts. Commands: boing.finance `docs/bridge-deploy-runbook.md`.

1. Deploy `BoingBridgeVault` + bBOING to Base Sepolia and register the attestor (`boing.finance/scripts/bridge/deploy-base-sepolia.sh`).
2. Register a separate Ed25519 attestor key for the anchor (`BridgeSetAttestor`, tx 50) once the bridge is active, then run the relayer (`boing.finance/scripts/bridge/attest-relayer.mjs`) with that key and the vault attestor key. The consensus key never goes into the relayer.
3. ~~Ship a node release with the claim quorum change and pin a testnet bridge height in the preset.~~ testnet-v0.1.36 pins the bridge at block 300,000 with chain-side claim caps and registered attestor keys (claims need ⌈2n/3⌉ of the consensus validators, so the zero-bond anchor can sign them).
