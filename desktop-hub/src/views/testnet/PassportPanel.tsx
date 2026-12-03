import { useEffect, useState } from "react";
import {
  TIER_LABELS,
  getLeaderboard,
  type Leaderboard,
  type PassportProfile,
  type PassportRules,
  type PassportTrack,
} from "../../lib/passport";
import { ROLE_LABELS, PORTAL_URL, portalErrorText } from "../../lib/portal";
import { openExternal } from "../../lib/openExternal";
import type { WalletAccount } from "../../lib/wallet";

export function PassportPanel({
  rules,
  profile,
  profileError,
  account,
}: {
  rules: PassportRules | null;
  profile: PassportProfile | null;
  profileError: string | null;
  account: WalletAccount | null;
}): React.ReactElement {
  const [track, setTrack] = useState<PassportTrack>("user");
  const [board, setBoard] = useState<Leaderboard | null>(null);
  const [boardError, setBoardError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setBoard(null);
    setBoardError(null);
    getLeaderboard(track)
      .then((b) => !cancelled && setBoard(b))
      .catch((e: unknown) => !cancelled && setBoardError(portalErrorText(e)));
    return () => {
      cancelled = true;
    };
  }, [track]);

  const badgeName = (id: string) => rules?.badges.find((b) => b.id === id)?.name ?? id;
  const earned = new Set((profile?.badges ?? []).map((b) => b.id));

  return (
    <div>
      <h3 className="tn__h3">Your Testnet Passport</h3>
      <p className="tn__muted">
        Badges come from your activity on the testnet and are counted per track. Enough badges, including the
        required ones, raise your tier.
        {profile && !profile.indexed && " Your account hasn't been indexed yet; it's picked up within an hour of your first activity."}
      </p>
      {profileError && <p className="tn__error">{profileError}</p>}
      {!account && <p className="tn__muted" style={{ marginTop: 10 }}>Set up a wallet to see your Passport.</p>}

      {profile && profile.tracks.length > 0 && (
        <div className="tn__section tn__grid tn__grid--3">
          {profile.tracks.map((t) => (
            <div key={t.track} className="tn__card">
              <div className="tn__row">
                <strong>{ROLE_LABELS[t.track] ?? t.track}</strong>
                <span className="tn__spacer" />
                <span className={`tn__badge ${t.tier !== "none" ? "tn__badge--ok" : ""}`}>{TIER_LABELS[t.tier]}</span>
              </div>
              <div className="tn__muted tn__small">
                {t.badge_count} badges · {t.score} points
              </div>
              {t.progress && (
                <div className="tn__muted tn__small">
                  Next: {TIER_LABELS[t.progress.next]} with {t.progress.need_badges} badges ({t.progress.have_badges} now)
                  {t.progress.missing_required.length > 0 &&
                    `, including ${t.progress.missing_required.map(badgeName).join(", ")}`}
                  {t.progress.needs_verified_social && ", plus a linked Discord"}.
                </div>
              )}
            </div>
          ))}
        </div>
      )}
      {profile && profile.tracks.length === 0 && profile.registered === false && (
        <p className="tn__muted" style={{ marginTop: 10 }}>Register this account to start a Passport.</p>
      )}

      {rules && (
        <section className="tn__section">
          <h3 className="tn__h3">Badges</h3>
          <div className="tn__grid tn__grid--3">
            {rules.badges.map((b) => (
              <div key={b.id} className="tn__card" style={{ opacity: earned.has(b.id) ? 1 : 0.6 }}>
                <div className="tn__row">
                  <strong>{earned.has(b.id) ? "✓ " : ""}{b.name}</strong>
                  <span className="tn__spacer" />
                  <span className="tn__muted tn__small">{b.points} pt</span>
                </div>
                <div className="tn__muted tn__small">{b.description}</div>
              </div>
            ))}
          </div>
        </section>
      )}

      {profile && (
        <section className="tn__section">
          <h3 className="tn__h3">Discord</h3>
          <p className="tn__muted">
            {profile.discord.linked
              ? `Linked as ${profile.discord.username ?? "your account"}.`
              : "Gold tiers need a verified Discord link. Linking happens on boing.network, because Discord sends you back to the website."}
          </p>
          {!profile.discord.linked && profile.discord.enabled && (
            <button
              type="button"
              className="tn__btn"
              style={{ marginTop: 8 }}
              onClick={() => void openExternal(`${PORTAL_URL}/testnet/passport`)}
            >
              Link Discord on boing.network
            </button>
          )}
        </section>
      )}

      <section className="tn__section">
        <div className="tn__row">
          <h3 className="tn__h3" style={{ margin: 0 }}>Leaderboard</h3>
          <span className="tn__spacer" />
          <select value={track} onChange={(e) => setTrack(e.target.value as PassportTrack)} aria-label="Track">
            {(rules?.tracks ?? [{ id: "user" as const, label: "Users" }]).map((t) => (
              <option key={t.id} value={t.id}>
                {t.label}
              </option>
            ))}
          </select>
        </div>
        {boardError && <p className="tn__error">{boardError}</p>}
        {!board && !boardError && <p className="tn__muted">Loading…</p>}
        {board && board.entries.length === 0 && <p className="tn__muted">No one has a tier on this track yet.</p>}
        {board && board.entries.length > 0 && (
          <table className="tn__table" style={{ marginTop: 8 }}>
            <thead>
              <tr>
                <th>#</th>
                <th>Account</th>
                <th>Tier</th>
                <th className="tn__num">Badges</th>
                <th className="tn__num">Score</th>
              </tr>
            </thead>
            <tbody>
              {board.entries.map((e) => (
                <tr key={e.rank}>
                  <td>{e.rank}</td>
                  <td className="tn__mono">{e.account}</td>
                  <td>{TIER_LABELS[e.tier]}</td>
                  <td className="tn__num">{e.badges}</td>
                  <td className="tn__num">{e.score}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </div>
  );
}
