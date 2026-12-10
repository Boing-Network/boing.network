-- Builder Grants (docs/BUILDER-GRANTS.md): applications from the /build/grants form and their milestones.

-- status: in_review | approved | declined | withdrawn | completed | cancelled
-- checks: JSON { failures: [], flags: [] } from the automatic checks (flags are for reviewers only).
-- code_hash, first_funder, first_funder_is_faucet, sweep_to, sweep_bps are copied at submit time so later
-- applications can be compared against them.
CREATE TABLE IF NOT EXISTS grant_applications (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  rules_version TEXT NOT NULL,
  applicant_account_hex TEXT NOT NULL,
  contract_hex TEXT NOT NULL,
  payout_account_hex TEXT NOT NULL,
  project_name TEXT NOT NULL,
  summary TEXT NOT NULL,
  plan TEXT NOT NULL,
  contact TEXT NOT NULL,
  repo_url TEXT NOT NULL,
  demo_url TEXT,
  tier TEXT NOT NULL,
  amount_base TEXT NOT NULL,
  approved_base TEXT,
  status TEXT NOT NULL,
  checks TEXT NOT NULL DEFAULT '{}',
  code_hash TEXT,
  first_funder TEXT,
  first_funder_is_faucet INTEGER NOT NULL DEFAULT 0,
  sweep_to TEXT,
  sweep_bps INTEGER NOT NULL DEFAULT 0,
  review_note TEXT,
  submitted_at TEXT NOT NULL,
  decided_at TEXT,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_grant_applications_applicant ON grant_applications(applicant_account_hex);
CREATE INDEX IF NOT EXISTS idx_grant_applications_contract ON grant_applications(contract_hex);
CREATE INDEX IF NOT EXISTS idx_grant_applications_status ON grant_applications(status);

-- One row per milestone of an approved grant. status: pending | approved | paid | cancelled
-- Paid with one VestingCreate on mainnet; vesting_schedule_id comes from the receipt's return_data.
CREATE TABLE IF NOT EXISTS grant_milestones (
  application_id INTEGER NOT NULL,
  milestone_id TEXT NOT NULL,
  amount_base TEXT NOT NULL,
  status TEXT NOT NULL,
  due_at TEXT,
  evidence TEXT,
  approved_at TEXT,
  vesting_tx_hash TEXT,
  vesting_schedule_id TEXT,
  paid_at TEXT,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (application_id, milestone_id)
);
