-- Quest Rewards (docs/QUEST-REWARDS.md): funding signals for the anti-farming filter, payout rounds and items.

-- Written by the credibility indexer alongside passport_signals.
CREATE TABLE IF NOT EXISTS passport_funding (
  account_id_hex TEXT PRIMARY KEY,
  first_funder TEXT,
  first_funded_at TEXT,
  first_funder_is_faucet INTEGER NOT NULL DEFAULT 0,
  faucet_drips_in INTEGER NOT NULL DEFAULT 0,
  non_faucet_in INTEGER NOT NULL DEFAULT 0,
  sweep_to TEXT,
  sweep_bps INTEGER NOT NULL DEFAULT 0,
  sent_out_base TEXT NOT NULL DEFAULT '0',
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_passport_funding_funder ON passport_funding(first_funder);
CREATE INDEX IF NOT EXISTS idx_passport_funding_sweep ON passport_funding(sweep_to);

-- One row per payout round. status: draft | published | paying | paid
CREATE TABLE IF NOT EXISTS payout_rounds (
  id TEXT PRIMARY KEY,
  rules_version TEXT NOT NULL,
  snapshot_week TEXT NOT NULL,
  snapshot_root TEXT,
  budget_base TEXT NOT NULL,
  total_base TEXT NOT NULL DEFAULT '0',
  items_root TEXT,
  eligible INTEGER NOT NULL DEFAULT 0,
  held INTEGER NOT NULL DEFAULT 0,
  distributor_hex TEXT,
  status TEXT NOT NULL,
  appeal_until TEXT,
  created_at TEXT NOT NULL,
  published_at TEXT,
  paid_at TEXT
);

-- One row per account per round. status: eligible | held | ineligible | excluded | paid
-- immediate_* is the batch transfer, vesting_* the VestingCreate (schedule id from receipt return_data).
CREATE TABLE IF NOT EXISTS payout_items (
  round_id TEXT NOT NULL,
  account_id_hex TEXT NOT NULL,
  tiers TEXT NOT NULL,
  weight REAL NOT NULL DEFAULT 0,
  amount_base TEXT NOT NULL DEFAULT '0',
  immediate_base TEXT NOT NULL DEFAULT '0',
  vested_base TEXT NOT NULL DEFAULT '0',
  status TEXT NOT NULL,
  reasons TEXT NOT NULL DEFAULT '[]',
  review_note TEXT,
  immediate_tx_hash TEXT,
  immediate_status TEXT,
  vesting_tx_hash TEXT,
  vesting_status TEXT,
  vesting_schedule_id TEXT,
  immediate_signed_hex TEXT,  -- kept until paid so a dropped tx can be resubmitted byte for byte
  vesting_signed_hex TEXT,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (round_id, account_id_hex)
);
CREATE INDEX IF NOT EXISTS idx_payout_items_account ON payout_items(account_id_hex);
CREATE INDEX IF NOT EXISTS idx_payout_items_round_status ON payout_items(round_id, status);
