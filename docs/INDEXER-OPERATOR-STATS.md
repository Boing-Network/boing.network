# Operator statistics

The dashboard reads a compact index of all testnet proposals starting at height 1. The leaderboard separately uses the current liveness window and sampled validator history. Proposal dates measure the first and last observed proposal, not continuous uptime.

The local operator job validates header hashes and continuity through a finalized checkpoint and verifies the final digest against the NFT indexer. It keeps totals and first and last dates per proposer. It refreshes validator ownership from boing_getValidators. A current owner receives the combined total of their validator IDs. An unmapped proposer is counted under its own ID. Changes in current ownership can therefore change historical grouping.

The website database holds one record in operator_proposal_index with id 1 and a JSON payload containing end, hash, updated, counts and owners. The private deployment job provisions this table. The endpoint does not require a per-block copy in the legacy blocks table.

GET /api/portal/operator-stats?account_id_hex= accepts a 32-byte account in hex, with an optional 0x prefix. Rank is one plus the number of owners with strictly more proposals. An account with no proposals receives zero and no rank. Missing, inconsistent or stale data returns HTTP 503. If the checkpoint is older than ten minutes, check the PC task, RPC and finalized indexer before rebuilding. Never advance across a missing header.

Run node --test scripts/operator-stats.test.mjs in website to check the API contract.
