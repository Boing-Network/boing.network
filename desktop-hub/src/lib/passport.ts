import { PORTAL_URL, authorize, PortalError, type PortalRole } from "./portal";
import type { WalletAccount } from "./wallet";

/** Testnet Passport: rules, a profile per account, leaderboards and quest submissions (boing.network API). */

export type PassportTrack = PortalRole;
export type Tier = "none" | "bronze" | "silver" | "gold";

export type Quest = {
  id: string;
  name: string;
  tracks: PassportTrack[];
  description: string;
  howToComplete: string;
  verificationType: "on_chain" | "manual";
  check: string;
};

export type BadgeRule = { id: string; name: string; track: PassportTrack | "all"; description: string; points: number };

export type PassportRules = {
  rules_version: string;
  disclaimer?: string;
  tracks: { id: PassportTrack; label: string; description: string }[];
  quests: Quest[];
  badges: BadgeRule[];
  tiers: { order: Tier[]; verified_social_status?: string } & Partial<
    Record<PassportTrack, Record<Exclude<Tier, "none">, { min_badges: number; requires: string[]; requires_verified_social?: boolean }>>
  >;
};

export type TrackStanding = {
  track: PassportTrack;
  tier: Tier;
  score: number;
  badge_count: number;
  progress: {
    next: Tier;
    have_badges: number;
    need_badges: number;
    missing_required: string[];
    needs_verified_social: boolean;
  } | null;
};

export type PassportProfile = {
  registered: boolean;
  indexed: boolean;
  indexed_at: string | null;
  tracks: TrackStanding[];
  badges: { id: string; name: string; track: string; earned_at: string; points: number }[];
  quests: { quest_id: string; verification_status: string; verified_at: string | null }[];
  discord: { enabled: boolean; linked: boolean; username: string | null };
};

export type LeaderboardEntry = { rank: number; account: string; tier: Tier; score: number; badges: number };
export type Leaderboard = { track: PassportTrack; tiers: Partial<Record<Tier, number>>; indexer_last_tick: string | null; entries: LeaderboardEntry[] };

async function get<T>(path: string): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`${PORTAL_URL}${path}`, { headers: { Accept: "application/json" } });
  } catch {
    throw new PortalError(`Couldn't reach the testnet portal (${PORTAL_URL}).`, 0);
  }
  const body = (await res.json().catch(() => ({}))) as { ok?: boolean; message?: string } & T;
  if (!res.ok || body.ok === false) throw new PortalError(body.message || `The portal returned HTTP ${res.status}.`, res.status);
  return body;
}

export const getPassportRules = () => get<PassportRules>("/api/passport/rules");

export const getPassportProfile = (accountHex: string) =>
  get<PassportProfile>(`/api/passport/profile?account_id_hex=${encodeURIComponent(accountHex.toLowerCase())}&t=${Date.now()}`);

export const getLeaderboard = (track: PassportTrack) =>
  get<Leaderboard>(`/api/passport/leaderboard?track=${encodeURIComponent(track)}&limit=50`);

export type QuestResult = { verified: boolean; message: string };

/** Submit a quest with a signed `quest_submit` proof. On-chain quests are checked right away. */
export async function submitQuest(account: WalletAccount, questId: string, proof?: string): Promise<QuestResult> {
  const sig = await authorize(account, "quest_submit");
  let res: Response;
  try {
    res = await fetch(`${PORTAL_URL}/api/quests/submit`, {
      method: "POST",
      headers: { Accept: "application/json", "Content-Type": "application/json" },
      body: JSON.stringify({
        quest_id: questId,
        account_id_hex: account.address.toLowerCase(),
        ...(proof?.trim() ? { proof_type: "note", proof_value: proof.trim() } : {}),
        ...sig,
      }),
    });
  } catch {
    throw new PortalError(`Couldn't reach the testnet portal (${PORTAL_URL}).`, 0);
  }
  const body = (await res.json().catch(() => ({}))) as { ok?: boolean; verified?: boolean; message?: string; error_code?: string };
  if (!res.ok || body.ok === false) throw new PortalError(body.message || `HTTP ${res.status}`, res.status, body.error_code);
  return { verified: Boolean(body.verified), message: body.message ?? "Submitted" };
}

export const TIER_LABELS: Record<Tier, string> = { none: "No tier yet", bronze: "Bronze", silver: "Silver", gold: "Gold" };
