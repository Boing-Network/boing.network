/**
 * Incidents and maintenance notices for /status and the site-wide banner.
 * Source: src/data/status-incidents.json (edited by hand during an incident; see the `_howto` there).
 */
import data from '../data/status-incidents.json';

export type IncidentStatus = 'investigating' | 'identified' | 'monitoring' | 'maintenance' | 'resolved';

export interface IncidentUpdate {
  time: string;
  text: string;
}

export interface Incident {
  id: string;
  network: 'mainnet' | 'testnet' | 'site';
  title: string;
  status: IncidentStatus;
  started: string;
  resolved: string | null;
  updates: IncidentUpdate[];
}

export const STATUS_LABEL: Record<IncidentStatus, string> = {
  investigating: 'Investigating',
  identified: 'Cause found',
  monitoring: 'Fix in place, monitoring',
  maintenance: 'Planned maintenance',
  resolved: 'Resolved',
};

const all = ((data as { incidents?: Incident[] }).incidents ?? []).slice();

/** Open incidents (anything not resolved), newest first. */
export function activeIncidents(list: Incident[] = all): Incident[] {
  return list.filter((i) => i.status !== 'resolved').sort((a, b) => b.started.localeCompare(a.started));
}

/** Resolved incidents from the last `days` days, newest first. */
export function recentResolved(list: Incident[] = all, days = 90, now = Date.now()): Incident[] {
  const cutoff = now - days * 86_400_000;
  return list
    .filter((i) => i.status === 'resolved' && Date.parse(i.resolved ?? i.started) >= cutoff)
    .sort((a, b) => b.started.localeCompare(a.started));
}

/** "20 Jan 2027, 09:14 UTC" */
export function formatUtc(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const date = d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' });
  const time = d.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit', timeZone: 'UTC' });
  return `${date}, ${time} UTC`;
}
