import { useEffect, useState } from "react";
import { walletApi, walletErrorText, type WalletAccount, type WalletStatus } from "../../lib/wallet";

const REVEAL_HIDE_MS = 60_000;

export function WalletSettings({
  status,
  account,
  onStatus,
  onRemoved,
}: {
  status: WalletStatus;
  account: WalletAccount;
  onStatus: (s: WalletStatus) => void;
  onRemoved: () => void;
}): React.ReactElement {
  return (
    <div className="wallet__settings">
      <RenameAccount key={account.index} account={account} onStatus={onStatus} />
      <RevealSecret kind={status.kind} />
      <ChangePassword />
      <RemoveWallet onRemoved={onRemoved} />
    </div>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="wallet__section">
      <h2 className="wallet__h2">{title}</h2>
      {children}
    </section>
  );
}

function useResult() {
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const run = async (fn: () => Promise<void>, okText?: string) => {
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      await fn();
      if (okText) setDone(okText);
    } catch (e) {
      setError(walletErrorText(e));
    } finally {
      setBusy(false);
    }
  };
  const view = (
    <>
      {error && <p className="wallet__error">{error}</p>}
      {done && <p className="wallet__ok">{done}</p>}
    </>
  );
  return { busy, run, view };
}

function RenameAccount({ account, onStatus }: { account: WalletAccount; onStatus: (s: WalletStatus) => void }) {
  const [label, setLabel] = useState(account.label);
  const r = useResult();
  return (
    <Section title="Account name">
      <form
        className="wallet__inline"
        onSubmit={(e) => {
          e.preventDefault();
          void r.run(async () => onStatus(await walletApi.renameAccount(account.index, label)), "Saved.");
        }}
      >
        <input value={label} onChange={(e) => setLabel(e.target.value)} maxLength={40} aria-label="Account name" />
        <button type="submit" className="wallet__btn" disabled={r.busy || label.trim() === "" || label === account.label}>
          Save
        </button>
      </form>
      {r.view}
    </Section>
  );
}

function RevealSecret({ kind }: { kind: WalletStatus["kind"] }) {
  const what = kind === "key" ? "private key" : "recovery phrase";
  const [password, setPassword] = useState("");
  const [secret, setSecret] = useState<string | null>(null);
  const r = useResult();

  useEffect(() => {
    if (secret == null) return;
    const t = setTimeout(() => setSecret(null), REVEAL_HIDE_MS);
    return () => clearTimeout(t);
  }, [secret]);

  return (
    <Section title={`Show ${what}`}>
      <p className="wallet__muted">
        Anyone with your {what} controls your funds. Only show it when nobody can see your screen.
      </p>
      {secret ? (
        <>
          <p className="wallet__secret wallet__mono">{secret}</p>
          <button type="button" className="wallet__btn" onClick={() => setSecret(null)}>
            Hide
          </button>
        </>
      ) : (
        <form
          className="wallet__inline"
          onSubmit={(e) => {
            e.preventDefault();
            void r.run(async () => {
              setSecret(await walletApi.reveal(password));
              setPassword("");
            });
          }}
        >
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="Password"
            autoComplete="current-password"
            aria-label="Password"
          />
          <button type="submit" className="wallet__btn" disabled={r.busy || password === ""}>
            Show
          </button>
        </form>
      )}
      {r.view}
    </Section>
  );
}

function ChangePassword() {
  const [oldPw, setOldPw] = useState("");
  const [newPw, setNewPw] = useState("");
  const [newPw2, setNewPw2] = useState("");
  const r = useResult();
  const valid = oldPw !== "" && newPw.length >= 8 && newPw === newPw2;
  return (
    <Section title="Change password">
      <form
        className="wallet__stack"
        onSubmit={(e) => {
          e.preventDefault();
          void r.run(async () => {
            await walletApi.changePassword(oldPw, newPw);
            setOldPw("");
            setNewPw("");
            setNewPw2("");
          }, "Password changed.");
        }}
      >
        <input type="password" value={oldPw} onChange={(e) => setOldPw(e.target.value)} placeholder="Current password" aria-label="Current password" autoComplete="current-password" />
        <input type="password" value={newPw} onChange={(e) => setNewPw(e.target.value)} placeholder="New password (at least 8 characters)" aria-label="New password" autoComplete="new-password" />
        <input type="password" value={newPw2} onChange={(e) => setNewPw2(e.target.value)} placeholder="New password again" aria-label="New password again" autoComplete="new-password" />
        <div>
          <button type="submit" className="wallet__btn" disabled={r.busy || !valid}>
            {r.busy ? "Saving…" : "Change password"}
          </button>
        </div>
      </form>
      {r.view}
    </Section>
  );
}

function RemoveWallet({ onRemoved }: { onRemoved: () => void }) {
  const [password, setPassword] = useState("");
  const r = useResult();
  return (
    <Section title="Remove wallet from this computer">
      <p className="wallet__muted">
        Your funds stay on the network. You'll need your recovery phrase or private key to use them again.
      </p>
      <form
        className="wallet__inline"
        onSubmit={(e) => {
          e.preventDefault();
          void r.run(async () => {
            await walletApi.remove(password);
            onRemoved();
          });
        }}
      >
        <input
          type="password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          placeholder="Password"
          aria-label="Password to remove wallet"
          autoComplete="current-password"
        />
        <button type="submit" className="wallet__btn wallet__btn--danger" disabled={r.busy || password === ""}>
          Remove
        </button>
      </form>
      {r.view}
    </Section>
  );
}
