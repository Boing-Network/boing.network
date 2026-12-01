# Bug bounty awards ledger (mainnet beta)

Public record of every award paid from the `community_bug_bounty` genesis account. Policy, tiers and the
vesting rule: [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) §10.

**Vesting:** Critical and High awards are locked on chain with native vesting
([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)): 36 equal monthly steps, the first on the award date (no
cliff). The schedule cannot be cancelled. Check any schedule with `boing_getVestingSchedule [id]` or
`boing vesting show <id>`. Medium and Low are paid in full by transfer when the fix ships.

| Report | Tier | Award (BOING) | Award date | Recipient account | Vesting schedule id | Create / payment tx |
|--------|------|--------------:|------------|-------------------|---------------------|---------------------|
| _none yet_ | | | | | | |
