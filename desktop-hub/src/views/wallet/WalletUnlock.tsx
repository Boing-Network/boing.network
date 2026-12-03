import { useEffect, useState } from "react";
import { walletApi, walletErrorText, type WalletStatus } from "../../lib/wallet";
import { shortHex } from "../../lib/format";

const FORGET_WORD = "REMOVE";

export function WalletUnlock({
  onUnlocked,
  onForgotten,
}: {
  onUnlocked: (s: WalletStatus) => void;
  onForgotten: () => void;
}): React.ReactElement {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [forgetOpen, setForgetOpen] = useState(false);
  const [forgetText, setForgetText] = useState("");
  const [accounts, setAccounts] = useState<WalletStatus["accounts"]>([]);

  useEffect(() => {
    walletApi.status().then(
      (s) => setAccounts(s.accounts),
      () => {},
    );
  }, []);

  return (
    <div className="wallet wallet--center">
      <form
        className="wallet__card"
        onSubmit={(e) => {
          e.preventDefault();
          setBusy(true);
          setError(null);
          walletApi
            .unlock(password)
            .then(onUnlocked, (err: unknown) => setError(walletErrorText(err)))
            .finally(() => {
              setBusy(false);
              setPassword("");
            });
        }}
      >
        <h1 className="wallet__title">Unlock wallet</h1>
        {accounts[0] && (
          <p className="wallet__muted">
            {accounts[0].label} · <span className="wallet__mono">{shortHex(accounts[0].address)}</span>
            {accounts.length > 1 && ` and ${accounts.length - 1} more`}
          </p>
        )}
        <label className="wallet__field">
          Password
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            autoFocus
          />
        </label>
        {error && (
          <p className="wallet__error" role="alert">
            {error}
          </p>
        )}
        <div className="wallet__actions">
          <button type="submit" className="wallet__btn wallet__btn--primary" disabled={busy || password === ""}>
            {busy ? "Unlocking…" : "Unlock"}
          </button>
        </div>

        <details className="wallet__forget" open={forgetOpen} onToggle={(e) => setForgetOpen(e.currentTarget.open)}>
          <summary>Forgot your password?</summary>
          <p className="wallet__muted">
            The password can't be recovered. You can remove this wallet from the Hub and import it again with your
            recovery phrase or private key. Without them, removing it loses access to the funds.
          </p>
          <label className="wallet__field">
            Type {FORGET_WORD} to remove the wallet from this computer
            <input value={forgetText} onChange={(e) => setForgetText(e.target.value)} autoComplete="off" />
          </label>
          <button
            type="button"
            className="wallet__btn wallet__btn--danger"
            disabled={forgetText !== FORGET_WORD}
            onClick={() => {
              walletApi.forget().then(onForgotten, (err: unknown) => setError(walletErrorText(err)));
            }}
          >
            Remove wallet
          </button>
        </details>
      </form>
    </div>
  );
}
