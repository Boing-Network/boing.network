import { useState } from "react";
import { submitQuest, type PassportProfile, type PassportRules, type Quest } from "../../lib/passport";
import { ROLE_LABELS, portalErrorText } from "../../lib/portal";
import type { WalletAccount } from "../../lib/wallet";
import type { PortalState, TestnetTab } from "./TestnetView";

/** Where in the Hub each quest is done. */
export type HubTarget = { label: string; go: () => void };

export function QuestsPanel({
  rules,
  profile,
  account,
  unlocked,
  portal,
  hubTarget,
  onTab,
  onOpenWallet,
  onSubmitted,
}: {
  rules: PassportRules | null;
  profile: PassportProfile | null;
  account: WalletAccount | null;
  unlocked: boolean;
  portal: PortalState;
  hubTarget: (questId: string) => HubTarget | null;
  onTab: (t: TestnetTab) => void;
  onOpenWallet: () => void;
  onSubmitted: () => void;
}): React.ReactElement {
  if (!rules) return <p className="tn__muted">Loading quests…</p>;
  const registered = portal.account?.registered === true;
  const status = new Map((profile?.quests ?? []).map((q) => [q.quest_id, q.verification_status]));

  return (
    <div>
      <h3 className="tn__h3">Passport quests</h3>
      <p className="tn__muted">
        Complete a quest, then submit it. On-chain quests are checked against the testnet right away; the others are
        reviewed by the team. Each submission is signed by your wallet.
      </p>
      {!account ? (
        <p className="tn__muted" style={{ marginTop: 12 }}>
          <button type="button" className="tn__link" onClick={onOpenWallet}>
            Set up a wallet
          </button>{" "}
          to take part.
        </p>
      ) : !registered && portal.account ? (
        <p className="tn__muted" style={{ marginTop: 12 }}>
          <button type="button" className="tn__link" onClick={() => onTab("profile")}>
            Register this account
          </button>{" "}
          before submitting quests.
        </p>
      ) : null}
      <div className="tn__section">
        {rules.quests.map((q) => (
          <QuestRow
            key={q.id}
            quest={q}
            status={status.get(q.id) ?? null}
            canSubmit={Boolean(account && registered)}
            account={account}
            unlocked={unlocked}
            target={hubTarget(q.id)}
            onOpenWallet={onOpenWallet}
            onSubmitted={onSubmitted}
          />
        ))}
      </div>
    </div>
  );
}

function QuestRow({
  quest,
  status,
  canSubmit,
  account,
  unlocked,
  target,
  onOpenWallet,
  onSubmitted,
}: {
  quest: Quest;
  status: string | null;
  canSubmit: boolean;
  account: WalletAccount | null;
  unlocked: boolean;
  target: HubTarget | null;
  onOpenWallet: () => void;
  onSubmitted: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [proof, setProof] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const manual = quest.verificationType === "manual";
  const done = status === "verified";
  const inReview = status === "pending";

  const submit = async () => {
    if (!account) return;
    if (!unlocked) {
      onOpenWallet();
      return;
    }
    if (manual && !proof.trim()) {
      setError("Add a link, handle or note so the team can check it.");
      return;
    }
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const r = await submitQuest(account, quest.id, proof);
      setResult(r.verified ? "Verified on-chain." : r.message);
      setOpen(false);
      onSubmitted();
    } catch (e) {
      setError(portalErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="tn__card" style={{ marginBottom: 10 }}>
      <div className="tn__row">
        <strong>{quest.name}</strong>
        {quest.tracks.map((t) => (
          <span key={t} className="tn__badge">
            {ROLE_LABELS[t] ?? t}
          </span>
        ))}
        <span className="tn__spacer" />
        {done ? (
          <span className="tn__badge tn__badge--ok">Done</span>
        ) : status ? (
          <span className="tn__badge tn__badge--warn">{status === "pending" ? "In review" : status}</span>
        ) : (
          <span className="tn__muted tn__small">{manual ? "Reviewed by the team" : "Checked on-chain"}</span>
        )}
      </div>
      <p className="tn__muted">{quest.description}</p>
      {!done && (
        <div className="tn__row">
          {target && (
            <button type="button" className="tn__btn" onClick={target.go}>
              {target.label}
            </button>
          )}
          {canSubmit && !open && !inReview && (
            <button type="button" className="tn__btn tn__btn--primary" disabled={busy} onClick={() => (manual ? setOpen(true) : void submit())}>
              {busy ? "Checking…" : manual ? "Submit…" : "I've done this, check it"}
            </button>
          )}
        </div>
      )}
      {open && (
        <div>
          <label className="tn__field">
            Proof (a link, handle or short note)
            <input value={proof} onChange={(e) => setProof(e.target.value)} maxLength={500} />
          </label>
          <div className="tn__row">
            <button type="button" className="tn__btn" onClick={() => setOpen(false)}>
              Cancel
            </button>
            <button type="button" className="tn__btn tn__btn--primary" disabled={busy} onClick={() => void submit()}>
              {busy ? "Submitting…" : unlocked ? "Sign and submit" : "Unlock wallet to submit"}
            </button>
          </div>
        </div>
      )}
      {result && <div className="tn__success">{result}</div>}
      {error && <p className="tn__error">{error}</p>}
    </div>
  );
}
