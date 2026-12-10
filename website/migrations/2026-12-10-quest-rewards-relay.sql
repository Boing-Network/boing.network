-- Quest Rewards rules 1.1.0-draft: relay (pass-through) signal. Run once (ALTER TABLE ADD COLUMN is not idempotent).
ALTER TABLE passport_funding ADD COLUMN received_in_base TEXT NOT NULL DEFAULT '0';
ALTER TABLE passport_funding ADD COLUMN pass_through_bps INTEGER NOT NULL DEFAULT 0;
