# Native vesting

Boing has built-in vesting: BOING can be locked on chain and released to one account on a fixed
schedule. The protocol enforces the schedule. Nobody, including the account that created it, can
cancel it, shorten it, or send the locked BOING anywhere else.

Code: `crates/boing-primitives/src/vesting.rs` (rules, storage layout), `crates/boing-execution/src/vm.rs`
(`execute_vesting_create`, `execute_vesting_claim`), tests in `crates/boing-execution/tests/vesting.rs`.

## Transactions

| Index | Payload | Who sends it | What it does |
|------:|---------|--------------|--------------|
| 44 | `VestingCreate { beneficiary, amount, first_unlock_time, period_secs, period_count }` | Anyone with the balance | Moves `amount` from the sender into the vesting escrow and records a new schedule. The receipt's `return_data` is the schedule id (u64 LE). Ids start at 1 and count up across the chain. |
| 45 | `VestingClaim { schedule_id }` | The schedule's beneficiary only | Sends everything unlocked and not yet claimed to the beneficiary. `return_data` is the amount (u128 LE). Fails if nothing new has unlocked. |

Both cost the normal 21,000 gas fee and are signed like every other payload (byte layout in
[BOING-SIGNED-TRANSACTION-ENCODING.md](BOING-SIGNED-TRANSACTION-ENCODING.md)). A wallet that signs them
must know the two new payload indices; existing payloads are unchanged.

## The schedule

`amount` unlocks in `period_count` equal steps. The first step unlocks at `first_unlock_time`, then one
step every `period_secs`. After step `k` of `n`, `floor(amount × k / n)` has unlocked; the last step
releases the remainder, so the whole amount always comes out. Claims can be made at any time after a
step unlocks and catch up on every step missed.

Limits: `amount ≥ period_count` base units (so every step releases something), `period_count` 1 to
1,200, `period_secs` 1 second to 10 years (ignored when `period_count` is 1, which makes a plain
time lock), `first_unlock_time` at most 20 years after the creating block. The beneficiary may not be
the zero account or a keyless protocol account (treasury, burn sink, bridge escrow, vesting escrow).

Examples, with `VESTING_MONTH_SECS = 2,629,746` (an average calendar month):

| Use | `first_unlock_time` | `period_secs` | `period_count` |
|-----|---------------------|---------------|----------------|
| Critical / High bug bounty award: 36 monthly payments, the first on the award date | award date | `VESTING_MONTH_SECS` | 36 |
| 12-month cliff, then 36 months linear in monthly steps (fully vested at month 48) | start + 13 × `VESTING_MONTH_SECS` | `VESTING_MONTH_SECS` | 36 |
| Single release on a date | the date | 0 | 1 |

### Time

Schedules follow the **block timestamp**, not block height, because Boing produces blocks only when
there are transactions, so heights do not track calendar time. Block timestamps never go backwards and
importing nodes reject a block more than 600 seconds ahead of their own clock
(`MAX_BLOCK_TIMESTAMP_FUTURE_SECS`). In practice a step can unlock at most about ten minutes early, and
never early by more than that.

## Where the BOING sits and how to check it

All locked BOING is held by one keyless account, the vesting escrow:
`blake3("BOING_VESTING_ESCROW_V1")`. No key exists for it, and only `VestingClaim` moves BOING out of
it. Each schedule (beneficiary, creator, amount, claimed, terms) is stored in that account's contract
storage, so it is part of the state root.

Anyone can read a schedule with the public RPC:

```json
{"jsonrpc":"2.0","id":1,"method":"boing_getVestingSchedule","params":[1]}
```

or with the CLI (`boing vesting show 1`). The result shows the beneficiary, the creator, the amount,
how much has unlocked, been claimed and is still locked, and the next unlock time (see [RPC-API-SPEC.md](RPC-API-SPEC.md#native-vesting)). The
escrow's balance is always at least the sum of what every schedule has not yet released.

## Sending the transactions

- CLI: `boing vesting create --to <account> --amount 360000 --first-unlock 2027-02-01 --steps 36`
  (monthly by default; `--period-secs` to change; `--dry-run` to print the signed tx), and
  `boing vesting claim <id>`. Both sign with `--secret-hex` / `BOING_SECRET_HEX` and the chain id from
  `BOING_CHAIN_ID`.
- SDK (`@boing-network/boing-sdk`): `encodeTransactionPayload({ kind: 'vestingCreate', ... })` /
  `{ kind: 'vestingClaim', scheduleId }`, and `BoingClient.getVestingSchedule(id)`.
- Wallets: a wallet must add payload indices 44 and 45 before its users can sign these. Until Boing
  Express does, beneficiaries claim with the CLI or the SDK.

## What it does not do

- **No cancellation or clawback.** If an award turns out to be wrong after the schedule is created,
  the remaining payments still go out. Create a schedule only once the award is final.
- **No change of beneficiary.** If the beneficiary loses its key, the remaining BOING stays locked
  forever.
- **No delegation or staking of locked BOING.** It stays in the escrow until claimed.
- **Nothing happens automatically.** The beneficiary sends a `VestingClaim` to receive unlocked BOING.

## Activation

| Network | Vesting |
|---------|---------|
| Mainnet beta (6914) | On from genesis, pinned (`BOING_VESTING_ACTIVATION_HEIGHT` is refused) |
| Public testnet (6913) | From height **177,700** (testnet-v0.1.28, `BOING_TESTNET_VESTING_FROM`). Older nodes stop at the first block after it that holds a vesting transaction, so every node must run v0.1.28+ before then |
| Chains without a preset (local dev) | On from genesis |

`BOING_VESTING_ACTIVATION_HEIGHT` overrides the preset on non-mainnet networks (`off` turns it off).
Every node of a network must use the same value. Before the activation height the mempool refuses
vesting payloads and a block containing one fails that transaction.

## Genesis

Turning vesting on does not change the genesis file or the genesis state root. The only schedules in
genesis state are High / Critical bug bounty awards listed under `bounty_awards` in the mainnet genesis
file ([BUG-BOUNTY-AWARDS.md](BUG-BOUNTY-AWARDS.md)): they are written at height 0 with the same storage
layout as `VestingCreate`, `creator` = the `community_bug_bounty` account, ids from 1 in file order.
Everything else funded at genesis (for example the team tranche accounts) locks BOING with ordinary
`VestingCreate` transactions after launch, so those ids start after the genesis ones.
