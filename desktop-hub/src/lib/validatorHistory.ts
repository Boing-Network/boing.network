/**
 * Validator history recorded by this Hub while it is open (localStorage), so the Validator app can
 * chart uptime and sync over time. The chain keeps no per-validator history to query.
 */
export interface HistorySample {
  /** Unix seconds. */
  t: number;
  /** Blocks the local node is behind the public RPC. */
  behind?: number;
  /** On-chain uptime % (liveness window) of the registered validator. */
  uptime?: number;
}

const KEY = "boing-hub-validator-history-v1";
const MAX_SAMPLES = 2000;
/** At most one sample per field per minute. */
const MIN_GAP_SECS = 60;

export function loadHistory(): HistorySample[] {
  try {
    const raw = localStorage.getItem(KEY);
    const parsed = raw ? (JSON.parse(raw) as HistorySample[]) : [];
    return Array.isArray(parsed) ? parsed.filter((s) => typeof s?.t === "number") : [];
  } catch {
    return [];
  }
}

/** Append a sample unless the last one of the same kind is under a minute old. Returns the new list. */
export function recordSample(history: HistorySample[], sample: HistorySample): HistorySample[] {
  const kinds = (["behind", "uptime"] as const).filter((k) => sample[k] != null);
  if (kinds.length === 0) return history;
  const fresh = kinds.filter((k) => {
    for (let i = history.length - 1; i >= 0; i--) {
      if (history[i][k] != null) return sample.t - history[i].t >= MIN_GAP_SECS;
    }
    return true;
  });
  if (fresh.length === 0) return history;
  const s: HistorySample = { t: sample.t };
  for (const k of fresh) s[k] = sample[k];
  const next = [...history, s].slice(-MAX_SAMPLES);
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* storage full or unavailable: keep in memory */
  }
  return next;
}

export function seriesOf(history: HistorySample[], k: "behind" | "uptime"): { x: number; y: number }[] {
  return history.filter((s) => s[k] != null).map((s) => ({ x: s.t, y: s[k]! }));
}
