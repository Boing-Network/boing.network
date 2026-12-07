-- Status monitor state. One row per check in `latest`; `daily` drives the 90-day uptime bars;
-- `samples` (kept 48 h) drives the 24 h latency line; `incidents` is the derived outage log.

CREATE TABLE IF NOT EXISTS latest (
  check_id   TEXT PRIMARY KEY,
  status     TEXT NOT NULL,
  latency_ms INTEGER,
  message    TEXT NOT NULL,
  checked_at INTEGER NOT NULL,
  -- When the check entered its current status (ms).
  since      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS daily (
  check_id    TEXT NOT NULL,
  day         TEXT NOT NULL,
  up          INTEGER NOT NULL DEFAULT 0,
  degraded    INTEGER NOT NULL DEFAULT 0,
  down        INTEGER NOT NULL DEFAULT 0,
  unknown     INTEGER NOT NULL DEFAULT 0,
  latency_sum INTEGER NOT NULL DEFAULT 0,
  latency_n   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (check_id, day)
);

CREATE TABLE IF NOT EXISTS samples (
  check_id   TEXT NOT NULL,
  checked_at INTEGER NOT NULL,
  status     TEXT NOT NULL,
  latency_ms INTEGER
);
CREATE INDEX IF NOT EXISTS samples_by_time ON samples (checked_at);

CREATE TABLE IF NOT EXISTS incidents (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  check_id   TEXT NOT NULL,
  status     TEXT NOT NULL,
  message    TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER
);
CREATE INDEX IF NOT EXISTS incidents_open ON incidents (check_id, ended_at);
CREATE INDEX IF NOT EXISTS incidents_by_start ON incidents (started_at);

CREATE TABLE IF NOT EXISTS meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
