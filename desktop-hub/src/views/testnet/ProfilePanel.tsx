import { useState, type FormEvent } from "react";
import { ROLE_LABELS, portalErrorText, registerAccount, signIn, type PortalRole } from "../../lib/portal";
import { formatTimestamp } from "../../lib/format";
import type { WalletAccount } from "../../lib/wallet";
import type { PortalState } from "./TestnetView";

const ROLE_HINTS: Record<PortalRole, string> = {
  user: "Use the network, complete quests and earn Passport badges.",
  node_operator: "Run a node and a validator with a 100 BOING bond.",
  developer: "Build and register dApps on the testnet.",
};

type Form = { role: PortalRole; email: string; discord_handle: string; github_username: string; node_multiaddr: string };

const EMPTY: Form = { role: "user", email: "", discord_handle: "", github_username: "", node_multiaddr: "" };

export function ProfilePanel({
  account,
  unlocked,
  portal,
  onOpenWallet,
}: {
  account: WalletAccount | null;
  unlocked: boolean;
  portal: PortalState;
  onOpenWallet: () => void;
}): React.ReactElement {
  const [form, setForm] = useState<Form | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);

  if (!account) {
    return (
      <div>
        <p className="tn__muted">Your testnet profile belongs to a wallet account. Set up the Hub wallet first.</p>
        <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet} style={{ marginTop: 12 }}>
          Open Wallet
        </button>
      </div>
    );
  }

  const reg = portal.account;
  const registered = reg?.registered === true;

  const startEdit = async () => {
    setError(null);
    setDone(null);
    if (!registered) {
      setForm({ ...EMPTY });
      return;
    }
    if (!unlocked) {
      onOpenWallet();
      return;
    }
    setBusy("Signing in…");
    try {
      // Sign-in returns the contact fields the public lookup hides, so the form starts filled in.
      const p = await signIn(account);
      setForm({
        role: p.role,
        email: p.email ?? "",
        discord_handle: p.discord_handle ?? "",
        github_username: p.github_username ?? "",
        node_multiaddr: p.node_multiaddr ?? "",
      });
    } catch (e) {
      setError(portalErrorText(e));
    } finally {
      setBusy(null);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!form) return;
    if (registered && !unlocked) {
      onOpenWallet();
      return;
    }
    if (form.role === "node_operator" && form.node_multiaddr && !form.node_multiaddr.startsWith("/")) {
      setError("A node address looks like /ip4/203.0.113.7/tcp/4001.");
      return;
    }
    setError(null);
    setBusy(registered ? "Signing and saving…" : "Registering…");
    try {
      await registerAccount(
        account,
        {
          role: form.role,
          email: form.email,
          discord_handle: form.discord_handle,
          github_username: form.github_username,
          // Sent for every role: the portal overwrites all fields on update, so keep what is already stored.
          node_multiaddr: form.node_multiaddr,
        },
        registered,
      );
      setDone(registered ? "Profile saved." : `Registered as ${ROLE_LABELS[form.role].toLowerCase()}.`);
      setForm(null);
      portal.reload();
    } catch (err) {
      setError(portalErrorText(err));
    } finally {
      setBusy(null);
    }
  };

  if (form) {
    const set = (k: keyof Form) => (e: { target: { value: string } }) => setForm({ ...form, [k]: e.target.value });
    return (
      <form onSubmit={(e) => void submit(e)}>
        <h3 className="tn__h3">{registered ? "Edit your testnet profile" : "Register for the testnet"}</h3>
        <p className="tn__muted" style={{ marginBottom: 12 }}>
          {registered
            ? "Picking another role adds that track to your account. Your wallet signs the change."
            : "Pick how you want to take part. You can add other tracks later."}
        </p>
        <div className="tn__choices" role="radiogroup" aria-label="Role">
          {(Object.keys(ROLE_LABELS) as PortalRole[]).map((r) => (
            <button
              key={r}
              type="button"
              role="radio"
              aria-checked={form.role === r}
              className={`tn__choice ${form.role === r ? "active" : ""}`}
              onClick={() => setForm({ ...form, role: r })}
            >
              <strong>{ROLE_LABELS[r]}</strong>
              <div className="tn__muted tn__small">{ROLE_HINTS[r]}</div>
            </button>
          ))}
        </div>
        <label className="tn__field">
          Email (optional)
          <input type="email" value={form.email} onChange={set("email")} placeholder="you@example.com" maxLength={254} />
        </label>
        <label className="tn__field">
          Discord handle (optional)
          <input value={form.discord_handle} onChange={set("discord_handle")} placeholder="username" maxLength={64} />
        </label>
        {(form.role === "developer" || form.github_username !== "") && (
          <label className="tn__field">
            GitHub username (optional)
            <input value={form.github_username} onChange={set("github_username")} placeholder="octocat" maxLength={64} />
          </label>
        )}
        {(form.role === "node_operator" || form.node_multiaddr !== "") && (
          <label className="tn__field">
            Node address (optional, add it when your node is up)
            <input
              value={form.node_multiaddr}
              onChange={set("node_multiaddr")}
              placeholder="/ip4/203.0.113.7/tcp/4001"
              maxLength={256}
              spellCheck={false}
            />
          </label>
        )}
        <p className="tn__muted tn__small">
          Registration is stored by boing.network for the testnet program. Account: <span className="tn__mono">{account.address}</span>
        </p>
        {error && <p className="tn__error">{error}</p>}
        <div className="tn__actions">
          <button type="button" className="tn__btn" disabled={busy != null} onClick={() => setForm(null)}>
            Cancel
          </button>
          <button type="submit" className="tn__btn tn__btn--primary" disabled={busy != null}>
            {busy ?? (registered ? (unlocked ? "Sign and save" : "Unlock wallet to save") : "Register")}
          </button>
        </div>
      </form>
    );
  }

  return (
    <div>
      {done && (
        <div className="tn__success" role="status">
          {done}
        </div>
      )}
      {portal.loading && !reg && <p className="tn__muted">Checking registration…</p>}
      {portal.error && <p className="tn__error">{portal.error}</p>}
      {reg && !reg.registered && (
        <>
          <h3 className="tn__h3">You're not registered yet</h3>
          <p className="tn__muted">
            Register <strong>{account.label}</strong> to take part in quests, the Passport and validator programs.
          </p>
        </>
      )}
      {reg?.registered && (
        <>
          <h3 className="tn__h3">Your testnet profile</h3>
          <dl className="tn__details">
            <dt>Account</dt>
            <dd className="tn__mono">{reg.account_id_hex}</dd>
            <dt>Main role</dt>
            <dd>{ROLE_LABELS[reg.role] ?? reg.role}</dd>
            <dt>Tracks</dt>
            <dd>{reg.tracks.map((t) => ROLE_LABELS[t] ?? t).join(", ")}</dd>
            {reg.node_multiaddr && (
              <>
                <dt>Node</dt>
                <dd className="tn__mono">{reg.node_multiaddr}</dd>
              </>
            )}
            <dt>Registered</dt>
            <dd>{formatTimestamp(Math.floor(new Date(reg.created_at).getTime() / 1000))}</dd>
          </dl>
        </>
      )}
      {error && <p className="tn__error">{error}</p>}
      {reg && (
        <div className="tn__actions">
          <button type="button" className="tn__btn tn__btn--primary" disabled={busy != null} onClick={() => void startEdit()}>
            {busy ?? (reg.registered ? "Edit profile or join a track" : "Register")}
          </button>
        </div>
      )}
    </div>
  );
}
