-- Lets the credibility indexer look up uptime samples by owner without a full table scan
-- (was ~3M of the D1 free tier's 5M daily row reads). Apply before deploying the indexer change:
--   npx wrangler d1 execute boing-network-db --remote --file=website/migrations/2026-12-01-validator-uptime-owner-index.sql
CREATE INDEX IF NOT EXISTS idx_validator_uptime_owner ON validator_uptime_samples(owner, sampled_at);
