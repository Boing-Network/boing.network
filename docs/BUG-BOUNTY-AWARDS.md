# Bug bounty awards ledger (mainnet beta)

Public record of every award paid from the `community_bug_bounty` genesis account. Policy, tiers and the
vesting rule: [MAINNET-BETA-LAUNCH-RUNBOOK.md](MAINNET-BETA-LAUNCH-RUNBOOK.md) §10.

**Vesting:** Critical and High awards are locked on chain with native vesting
([BOING-NATIVE-VESTING.md](BOING-NATIVE-VESTING.md)): 36 equal monthly steps, the first on the award date (no
cliff). The schedule cannot be cancelled. Check any schedule with `boing_getVestingSchedule [id]` or
`boing vesting show <id>`. Medium and Low are paid in full by transfer when the fix ships.

| Report | Tier | Award (BOING) | Award date | Recipient account | Vesting schedule id | Create / payment tx |
|--------|------|--------------:|------------|-------------------|---------------------|---------------------|
| [GHSA-73r8-xw46-r75r](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-73r8-xw46-r75r) (pool factory pair squatting), reported by [jes16jupyter](https://github.com/jes16jupyter) | Medium | 20,000 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |
| [GHSA-mpxf-5383-2j7r](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-mpxf-5383-2j7r) (no-code directory entries), reported by [jes16jupyter](https://github.com/jes16jupyter) | Medium | 20,000 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |
| [GHSA-xhjc-wwj3-r63g](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-xhjc-wwj3-r63g) (one-gas deploys), reported by [jes16jupyter](https://github.com/jes16jupyter) | Medium | 20,000 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |
| [GHSA-hv5c-q788-hxqp](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-hv5c-q788-hxqp) (DEX discovery sort cost), reported by [jes16jupyter](https://github.com/jes16jupyter) | Medium | 20,000 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |

**Pending awards:** the four reports above were fixed in `testnet-v0.1.29` (2026-12-08) and are owed to
[jes16jupyter](https://github.com/jes16jupyter), 80,000 BOING in total. They are paid by transfer from
`community_bug_bounty` once mainnet beta is live and the reporter has given a Boing mainnet account; the row is then
updated with the date, account and payment tx.
