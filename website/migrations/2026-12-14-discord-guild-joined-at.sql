-- Quest Rewards rules 1.3.0-draft: when each linked Discord user joined the Boing server (min_guild_member_days).
-- Filled by the credibility indexer's Discord sync. Run once (ALTER TABLE ADD COLUMN is not idempotent).
ALTER TABLE discord_links ADD COLUMN guild_joined_at TEXT;
