-- Builder Grants admin page sessions (docs/BUILDER-GRANTS.md). Token stored only as its SHA-256.
CREATE TABLE IF NOT EXISTS grant_admin_sessions (
  token_hash TEXT PRIMARY KEY,
  account_id_hex TEXT NOT NULL,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL
);
