# Staking reward pool

The 50% staking reserve (500,000,000 BOING) is not held by anyone's key. At mainnet genesis it goes
to a keyless **reward pool** account, and the chain itself pays it out to validators once a month,
based on each validator's uptime that month. No transaction can move BOING out of the pool; only the
block rule below does.

Code: `crates/boing-tokenomics/src/reward_pool.rs` (rule and tests), hooked into block production and
block import (`crates/boing-node/src/block_producer.rs`, `block_validation.rs`), switched on for
mainnet in `crates/boing-node/src/mainnet_genesis.rs`. Node-level tests:
`crates/boing-node/tests/staking_reward_pool.rs`.

## The rule

| Parameter | Value | Constant |
|-----------|-------|----------|
| Month | 2,629,746 s (average calendar month), counted from the first block, by block timestamp | `REWARD_POOL_MONTH_SECS` |
| Monthly budget | up to **4,166,666 BOING** (500M over 120 months), less once the pool runs low | `REWARD_POOL_MONTHLY_BUDGET_BOING` |
| Uptime threshold | **90%**; below it a validator gets nothing that month | `REWARD_POOL_UPTIME_THRESHOLD_BPS` |
| Most one validator can get | **1/10** of the month's budget (about 416,666 BOING) | `REWARD_POOL_MIN_SHARES` |
| Excluded | the team-run genesis validator (mainnet beta) | `RewardPoolRule::excluded` |

At the first block of a new month the chain settles the month before:

1. **Uptime** for each validator = blocks it produced ÷ blocks it was expected to produce, capped at
   100%. Every block, each validator in the set is expected to produce `1 / n` of it (`n` = set
   size). Leaders rotate round-robin, so an online validator produces its own turns; when it is
   offline the next validator takes the turn. Missed turns therefore show up without anyone
   reporting them.
2. Validators with uptime of at least 90% qualify.
3. The budget is split into `max(qualifying validators, 10)` equal **slots**.
4. Each qualifying validator receives `slot × uptime × (blocks it was in the set ÷ blocks in the
   month)`. A validator that joins halfway through the month gets about half a slot.
5. Whatever is not paid stays in the pool. Months with no blocks pay nothing, and their budget is
   not carried forward.

### Example

With 3 outside validators, all at 100% uptime for the whole month, each receives 1/10 of the budget
(about 416,666 BOING). Together they receive 30% of the budget, and the other 70% stays in the pool.
With 20 validators at 100%, each receives 1/20 and the whole budget is paid.

## Mainnet beta

The beta runs exactly one validator, the team's own, and it is excluded. The pool's records start at
genesis, but it pays nothing until outside validators can join, which happens only once the
multi-validator launch rules are lifted (see [MAINNET-READINESS.md](MAINNET-READINESS.md)). The
team validator still earns the ordinary block emission (newly minted, 70% of the yearly schedule).
That emission is separate from this pool.

## Reading the pool

The pool account is `boing_tokenomics::staking_reward_pool_account()` (BLAKE3 of
`BOING_STAKING_REWARD_POOL_V1`). Its balance is an ordinary account balance. The current month's
records (start time, month index, blocks, and each tracked validator's produced, expected and present
counts) and one permanent record per monthly settlement (month, time, budget, total paid, and each
paid validator's amount and uptime) live in the pool account's contract storage.

Public RPC ([RPC-API-SPEC.md](RPC-API-SPEC.md#staking-reward-pool)):

- `boing_getStakingRewardPool []`: balance, rules, the month in progress with each validator's
  uptime and what it would receive if the month ended now, and the latest settlement.
- `boing_getStakingRewardPoolSettlement [index]`: one monthly settlement (0-based, oldest first).

```json
{"jsonrpc":"2.0","id":1,"method":"boing_getStakingRewardPool","params":[]}
```

SDK: `BoingClient.getStakingRewardPool()` / `getStakingRewardPoolSettlement(index)`.

## Limits to know

- Uptime is measured by block production. It does not cover votes on blocks led by others. A
  validator that produces its turns but skips voting is still at 100% here. Liveness slashing covers
  missed votes separately.
- Blocks are produced only when there are transactions, so a quiet month has few samples.
- Changing any parameter after launch is a consensus change that needs an activation height, like
  every other rule in `ExecutionHistory`.
