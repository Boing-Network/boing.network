# Native multisig

**Status:** implemented. **Public testnet: on from block 300,000** (pinned in the testnet-v0.1.36 preset; v0.1.35 had 260,000). Off on every other network, mainnet beta included, until a release sets an activation height after its own review. Rehearse on a private chain with `BOING_MULTISIG_ACTIVATION_HEIGHT=0`.

## Why

At mainnet beta genesis the treasury (190M BOING) and the community pots are each controlled by **one** Ed25519 key held offline by two custodians. Two custodians holding copies of one key protects against losing it, but not against either of them (or anyone who gets one backup) spending alone. A native M-of-N multisig makes the chain itself require several owners to approve every payment, and records who approved what.

## How it works

| Tx (payload index) | Who sends it | What it does |
|---|---|---|
| `MultisigCreate { owners, threshold }` (**46**) | anyone | Creates a multisig account at `multisig_account(sender, tx nonce)` (a BLAKE3 hash, so nobody has a key for it). Returns the 32-byte account id. 1 to 16 owners, threshold 1 to the owner count, no duplicates, no keyless protocol accounts. |
| ordinary `Transfer` | anyone | Funds the multisig. |
| `MultisigPropose { multisig, action, expires_at }` (**47**) | an owner | Stores the proposal (counts as the proposer's approval). Returns the proposal id. `expires_at` is unix seconds, at most 90 days after the block. |
| `MultisigApprove { multisig, proposal_id, action_hash }` (**48**) | another owner | Adds the approval. When approvals reach the threshold the action runs in the same tx (returns `[1]`). `action_hash` must equal `multisig_action_hash(action)` of the stored proposal. |

Actions:

- `Transfer { to, amount }`: send BOING from the multisig.
- `SetOwners { owners, threshold }`: replace the owners and threshold. This bumps the multisig's epoch, which **voids every other open proposal**, so an old proposal can't be completed by owners who have been removed.

**Action hash (testnet-v0.1.36, independent audit 2026-12-13 W-M1).** `multisig_action_hash(action) = blake3("boing.multisig.action.v1\0" ‖ bincode(action))`. The wallet computes it from the action it decoded and shows the owner, and the VM refuses an approval whose hash doesn't match the stored proposal. A malicious RPC can then no longer show "send 1 BOING to Alice" while the owner's signature approves a full-balance transfer to someone else. `boing_getMultisig` also returns each proposal's `action_hash`, as a convenience only.

Rules the VM enforces: only current owners may propose or approve; one approval per owner; no approvals after expiry; an executed proposal can't run again; if the multisig can't cover a transfer when the last approval arrives, that approval fails and is not recorded (top up and approve again). Every multisig tx is an ordinary tx from the owner's own key, so the signing hash and `SignedTransaction` layout are unchanged and existing wallets can sign it once they can build the payload.

State lives in the multisig account's own contract storage (config, owners, proposals), so it is part of the state root. Read it with `boing_execution::read_multisig` / `read_multisig_proposal`.

## Moving the treasury into a multisig (after activation)

1. Each custodian generates their own key (no shared copies this time).
2. One of them sends `MultisigCreate` with all custodian keys as owners and a threshold of 2 (for two custodians, 2-of-2; with a third, offline recovery key, 2-of-3 tolerates losing one key).
3. Test it with a small transfer in and a `Transfer` proposal out.
4. Transfer the treasury balance from the genesis treasury key to the multisig, and publish the multisig id. Observer's genesis page can then follow the funds.

## Not in this change (follow-ups before activation)

- ~~An RPC read method (`boing_getMultisig`) and SDK builders~~ (done 2026-12-12). Express signing support and Observer display.
- A review of this design in its own right (it changes consensus once activated).
- Mainnet activation height, set in a release.
