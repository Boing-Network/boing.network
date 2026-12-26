# Execution safety activation

The node enables these consensus rules from genesis in the mainnet beta preset and on new chains without historical rules. Native multisig remains disabled by the mainnet preset. Historical networks use `ExecutionHistory.execution_safety_from`. On public testnet (6913), validators, builders, followers and replay tools must upgrade before block **420,000**. Check that `boing_getNetworkInfo` returns `execution_safety_activation_height` equal to 420000. Earlier versions can disagree on state after activation. Do not use an older binary to recover after activation. Native multisig queries already exclude contract accounts.

- Execute transactions in block order. Only a whole block of independent, fully declared transfers can take the parallel path. Mixed blocks trade some throughput for deterministic ordering.
- Keep contract accounts separate from native multisig identities. Existing code-free multisigs retain their configuration.
- On an existing v12 pool, both deposited amounts must be proportional to the whole shares minted within one basis point per asset. The VM checks the pinned runtime on direct and nested calls before funds move. A rejected deposit may need a new quote or a different size. Keep using a meaningful minimum share amount and a deadline to protect the quote. First mint, redemptions, balances and template hashes are unchanged.

For custody pools the CLI uses the online share quote as the default minimum and checks the same per-asset tolerance before approving tokens. For offline signing supply a positive `--min-liquidity`. An explicit zero is rejected. Use a fresh quote when conditions change.

Peer serving budgets are local networking policy and require no coordinated activation. See [block sync settings](ENVIRONMENT-VARIABLES.md).
