import { useCallback, useEffect, useRef, useState } from "react";
import type { BoingValidatorsReport } from "@boing-network/boing-sdk";
import { isTauri } from "../../lib/tauri";
import { fetchLocalHealth, formatDuration, nodeApi, type LocalHealth, type NodeInfo, type SnapshotManifest } from "../../lib/node";

/** Within this many blocks of the public tip counts as synced. */
export const SYNC_SLACK = 3;
const POLL_MS = 5000;
const SNAPSHOT_POLL_MS = 30 * 60 * 1000;

export interface HubNode {
  desktop: boolean;
  info: NodeInfo | null;
  health: LocalHealth | null;
  error: string | null;
  now: number;
  networkHeight: number | null;
  localHeight: number | null;
  synced: boolean;
  syncPct: number | null;
  /** Rough time left to catch up, from the rate seen since the dashboard opened. */
  eta: string | null;
  /** Seconds the node has run without answering its RPC yet (loading saved blocks), or null. */
  loadingFor: number | null;
  /** Seconds since the local height last moved while behind, or null. */
  stalledFor: number | null;
  /** Seconds the node has answered with zero peers, or null. */
  noPeersFor: number | null;
  /** Latest published chain snapshot, null if none (or not reachable), undefined while checking. */
  snapshot: SnapshotManifest | null | undefined;
  refresh: () => Promise<void>;
}

/** State of the Hub's built-in node, polled every few seconds, plus what a first-time operator needs to know. */
export function useHubNode(report: BoingValidatorsReport | null): HubNode {
  const desktop = isTauri();
  const [info, setInfo] = useState<NodeInfo | null>(null);
  const [health, setHealth] = useState<LocalHealth | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now() / 1000);
  const [snapshot, setSnapshot] = useState<SnapshotManifest | null | undefined>(undefined);
  const firstHealthy = useRef<{ t: number; h: number } | null>(null);
  const lastAdvance = useRef<{ t: number; h: number } | null>(null);
  const zeroPeersSince = useRef<number | null>(null);

  const refresh = useCallback(async () => {
    if (!desktop) return;
    try {
      const i = await nodeApi.info();
      setInfo(i);
      setHealth(i.running ? await fetchLocalHealth() : null);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
    setNow(Date.now() / 1000);
  }, [desktop]);

  useEffect(() => {
    void refresh();
    const t = window.setInterval(() => void refresh(), POLL_MS);
    return () => window.clearInterval(t);
  }, [refresh]);

  useEffect(() => {
    if (!desktop) return;
    let stop = false;
    const load = () =>
      nodeApi
        .snapshotInfo()
        .then((m) => !stop && setSnapshot(m))
        .catch(() => !stop && setSnapshot(null));
    void load();
    const t = window.setInterval(load, SNAPSHOT_POLL_MS);
    return () => {
      stop = true;
      window.clearInterval(t);
    };
  }, [desktop]);

  const running = Boolean(info?.running);
  const networkHeight = report?.height ?? null;
  const localHeight = running ? (health?.head_height ?? null) : null;
  const synced = localHeight != null && networkHeight != null && localHeight + SYNC_SLACK >= networkHeight;
  const syncPct = localHeight != null && networkHeight ? Math.min(100, (localHeight / Math.max(networkHeight, 1)) * 100) : null;

  if (!running) {
    firstHealthy.current = null;
    lastAdvance.current = null;
    zeroPeersSince.current = null;
  }
  if (localHeight != null) {
    if (firstHealthy.current == null) firstHealthy.current = { t: now, h: localHeight };
    if (lastAdvance.current == null || localHeight > lastAdvance.current.h) lastAdvance.current = { t: now, h: localHeight };
  }
  const peers = health?.p2p?.peer_count;
  if (peers === 0) zeroPeersSince.current ??= now;
  else if (peers != null) zeroPeersSince.current = null;

  let eta: string | null = null;
  if (firstHealthy.current && localHeight != null && networkHeight != null && !synced) {
    const dt = now - firstHealthy.current.t;
    const dh = localHeight - firstHealthy.current.h;
    if (dt > 30 && dh > 0) eta = formatDuration(((networkHeight - localHeight) / dh) * dt);
  }

  return {
    desktop,
    info,
    health,
    error,
    now,
    networkHeight,
    localHeight,
    synced,
    syncPct,
    eta,
    loadingFor: running && health == null && info?.startedAt ? Math.max(0, now - info.startedAt) : null,
    stalledFor: running && !synced && lastAdvance.current ? now - lastAdvance.current.t : null,
    noPeersFor: running && zeroPeersSince.current != null ? now - zeroPeersSince.current : null,
    snapshot,
    refresh,
  };
}
