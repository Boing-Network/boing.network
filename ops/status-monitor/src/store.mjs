/** SQLite storage for the status monitor (built-in `node:sqlite`, Node 22.13+; no npm packages). */
import { DatabaseSync } from "node:sqlite";
import { dayKey, incidentAction } from "./logic.mjs";

export const HISTORY_DAYS = 90;
const SAMPLE_RETENTION_MS = 48 * 3600_000;

const SCHEMA = `
-- One row per check: current state.
CREATE TABLE IF NOT EXISTS latest (
  check_id   TEXT PRIMARY KEY,
  status     TEXT NOT NULL,
  latency_ms INTEGER,
  message    TEXT NOT NULL,
  checked_at INTEGER NOT NULL,
  since      INTEGER NOT NULL  -- when the check entered its current status (ms)
);
-- Counts per UTC day: the 90-day bars.
CREATE TABLE IF NOT EXISTS daily (
  check_id TEXT NOT NULL, day TEXT NOT NULL,
  up INTEGER NOT NULL DEFAULT 0, degraded INTEGER NOT NULL DEFAULT 0,
  down INTEGER NOT NULL DEFAULT 0, unknown INTEGER NOT NULL DEFAULT 0,
  latency_sum INTEGER NOT NULL DEFAULT 0, latency_n INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (check_id, day)
);
-- Raw results, kept 48 h: the 24 h latency series.
CREATE TABLE IF NOT EXISTS samples (check_id TEXT NOT NULL, checked_at INTEGER NOT NULL, status TEXT NOT NULL, latency_ms INTEGER);
CREATE INDEX IF NOT EXISTS samples_by_time ON samples (checked_at);
-- Derived outage log.
CREATE TABLE IF NOT EXISTS incidents (
  id INTEGER PRIMARY KEY AUTOINCREMENT, check_id TEXT NOT NULL, status TEXT NOT NULL,
  message TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER
);
CREATE INDEX IF NOT EXISTS incidents_open ON incidents (check_id, ended_at);
CREATE INDEX IF NOT EXISTS incidents_by_start ON incidents (started_at);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
`;

export function openStore(path) {
  const db = new DatabaseSync(path);
  db.exec("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;");
  db.exec(SCHEMA);
  return db;
}

export function getMeta(db, key) {
  const row = db.prepare("SELECT value FROM meta WHERE key = ?").get(key);
  return row ? row.value : null;
}

function setMeta(db, key, value) {
  db.prepare("INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value").run(key, value);
}

/**
 * Records one tick. `results` is a Map of check id -> Result.
 * @param {DatabaseSync} db
 */
export function recordTick(db, results, now, chain) {
  const day = dayKey(now);
  const prevById = new Map(db.prepare("SELECT check_id, status, since FROM latest").all().map((r) => [r.check_id, r]));
  const openById = new Map(db.prepare("SELECT id, check_id, status FROM incidents WHERE ended_at IS NULL").all().map((r) => [r.check_id, r]));

  const upsertLatest = db.prepare(
    `INSERT INTO latest (check_id, status, latency_ms, message, checked_at, since) VALUES (?, ?, ?, ?, ?, ?)
     ON CONFLICT(check_id) DO UPDATE SET status = excluded.status, latency_ms = excluded.latency_ms,
       message = excluded.message, checked_at = excluded.checked_at, since = excluded.since`,
  );
  const upsertDaily = db.prepare(
    `INSERT INTO daily (check_id, day, up, degraded, down, unknown, latency_sum, latency_n) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT(check_id, day) DO UPDATE SET up = up + excluded.up, degraded = degraded + excluded.degraded,
       down = down + excluded.down, unknown = unknown + excluded.unknown,
       latency_sum = latency_sum + excluded.latency_sum, latency_n = latency_n + excluded.latency_n`,
  );
  const insSample = db.prepare("INSERT INTO samples (check_id, checked_at, status, latency_ms) VALUES (?, ?, ?, ?)");
  const openInc = db.prepare("INSERT INTO incidents (check_id, status, message, started_at) VALUES (?, ?, ?, ?)");
  const updInc = db.prepare("UPDATE incidents SET status = ?, message = ? WHERE id = ?");
  const closeInc = db.prepare("UPDATE incidents SET ended_at = ? WHERE id = ?");

  db.exec("BEGIN");
  try {
    for (const [id, r] of results) {
      const prev = prevById.get(id);
      const since = prev && prev.status === r.status ? prev.since : now;
      upsertLatest.run(id, r.status, r.latency_ms, r.message, now, since);
      upsertDaily.run(
        id,
        day,
        r.status === "up" ? 1 : 0,
        r.status === "degraded" ? 1 : 0,
        r.status === "down" ? 1 : 0,
        r.status === "unknown" ? 1 : 0,
        r.latency_ms ?? 0,
        r.latency_ms == null ? 0 : 1,
      );
      insSample.run(id, now, r.status, r.latency_ms);
      const o = openById.get(id);
      const action = incidentAction(o ?? null, r.status);
      if (action.kind === "open") openInc.run(id, r.status, r.message, now);
      else if (action.kind === "update" && o) updInc.run(action.status, r.message, o.id);
      else if (action.kind === "close" && o) closeInc.run(now, o.id);
    }
    if (chain) setMeta(db, "chain", JSON.stringify(chain));
    setMeta(db, "last_run", String(now));
    db.prepare("DELETE FROM samples WHERE checked_at < ?").run(now - SAMPLE_RETENTION_MS);
    db.prepare("DELETE FROM daily WHERE day < ?").run(dayKey(now - (HISTORY_DAYS + 30) * 86_400_000));
    db.exec("COMMIT");
  } catch (e) {
    db.exec("ROLLBACK");
    throw e;
  }
}
