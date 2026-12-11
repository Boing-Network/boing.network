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
| [GHSA-rvrw-jpg8-jgx7](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-rvrw-jpg8-jgx7) (unbounded future-consensus buffer), reported by [jes16jupyter](https://github.com/jes16jupyter) | High | 75,000 | Pending: payable at mainnet beta | Pending: reporter to provide | Pending: created at award | Pending |
| [GHSA-95j2-c2vw-3m83](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-95j2-c2vw-3m83) (access lists bypass mempool byte limits), reported by [jes16jupyter](https://github.com/jes16jupyter) | Medium | 20,000 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |
| [GHSA-6fpx-vjfx-7h9j](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-6fpx-vjfx-7h9j) (historical receipts reloaded per transaction), reported by [jes16jupyter](https://github.com/jes16jupyter) | Low | 1,500 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |
| [GHSA-5rjf-qg28-h7rf](https://github.com/Boing-Network/boing.network/security/advisories/GHSA-5rjf-qg28-h7rf) (gateway oversize memo ignores block params), reported by [jes16jupyter](https://github.com/jes16jupyter) | Low | 1,500 | Pending: payable at mainnet beta | Pending: reporter to provide | n/a | Pending |

**Pending awards:** all eight reports above are owed to [jes16jupyter](https://github.com/jes16jupyter), 178,000 BOING in total. The first four (`GHSA-73r8`, `GHSA-mpxf`, `GHSA-xhjc`, `GHSA-hv5c`, 80,000 BOING) were fixed in `testnet-v0.1.29` (2026-12-08); the next four (`GHSA-rvrw`, `GHSA-95j2`, `GHSA-6fpx`, `GHSA-5rjf`, 98,000 BOING, amounts approved by Nico 2026-12-11) in `testnet-v0.1.30` (2026-12-10). Medium and Low awards are paid by transfer from `community_bug_bounty` once mainnet beta is live and the reporter has given a Boing mainnet account. The 75,000 BOING High award for `GHSA-rvrw` is paid as a 36-step vesting schedule created on the award date. Each row is then updated with the date, account and payment tx.
