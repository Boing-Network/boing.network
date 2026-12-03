import { useMemo, useState, type FormEvent } from "react";
import { walletApi, walletErrorText, type WalletStatus } from "../../lib/wallet";

type Step =
  | { kind: "choose" }
  | { kind: "showPhrase"; phrase: string }
  | { kind: "confirmPhrase"; phrase: string; positions: number[] }
  | { kind: "importPhrase" }
  | { kind: "importKey" }
  | { kind: "password"; secret: { phrase: string } | { key: string }; back: Step };

function pickPositions(count: number, words: number): number[] {
  const set = new Set<number>();
  const buf = new Uint32Array(1);
  while (set.size < count) {
    crypto.getRandomValues(buf);
    set.add(buf[0] % words);
  }
  return [...set].sort((a, b) => a - b);
}

export function WalletSetup({ onDone }: { onDone: (s: WalletStatus) => void }): React.ReactElement {
  const [step, setStep] = useState<Step>({ kind: "choose" });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const go = (next: Step) => {
    setError(null);
    setStep(next);
  };

  const startCreate = async () => {
    setBusy(true);
    try {
      go({ kind: "showPhrase", phrase: await walletApi.generatePhrase() });
    } catch (e) {
      setError(walletErrorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="wallet wallet--center">
      <div className="wallet__card wallet__card--wide">
        {step.kind === "choose" && (
          <>
            <h1 className="wallet__title">Set up your wallet</h1>
            <p className="wallet__muted">
              Your keys are encrypted with your password and kept in this computer's system keychain. A recovery
              phrase from Boing Express opens the same accounts here.
            </p>
            <div className="wallet__choices">
              <button type="button" className="wallet__choice" disabled={busy} onClick={() => void startCreate()}>
                <strong>Create a new wallet</strong>
                <span>Get a new 24-word recovery phrase.</span>
              </button>
              <button type="button" className="wallet__choice" onClick={() => go({ kind: "importPhrase" })}>
                <strong>Import a recovery phrase</strong>
                <span>12 or 24 words, for example from Boing Express.</span>
              </button>
              <button type="button" className="wallet__choice" onClick={() => go({ kind: "importKey" })}>
                <strong>Import a private key</strong>
                <span>One account from a 64-character hex key.</span>
              </button>
            </div>
          </>
        )}

        {step.kind === "showPhrase" && (
          <ShowPhrase
            phrase={step.phrase}
            onBack={() => go({ kind: "choose" })}
            onNext={() => go({ kind: "confirmPhrase", phrase: step.phrase, positions: pickPositions(3, 24) })}
          />
        )}

        {step.kind === "confirmPhrase" && (
          <ConfirmPhrase
            phrase={step.phrase}
            positions={step.positions}
            onBack={() => go({ kind: "showPhrase", phrase: step.phrase })}
            onConfirmed={() => go({ kind: "password", secret: { phrase: step.phrase }, back: step })}
          />
        )}

        {step.kind === "importPhrase" && (
          <ImportSecret
            title="Import a recovery phrase"
            label="Recovery phrase"
            placeholder="Type or paste your 12 or 24 words, separated by spaces"
            multiline
            onBack={() => go({ kind: "choose" })}
            onNext={(v) => {
              const words = v.trim().split(/\s+/);
              if (words.length !== 12 && words.length !== 24) {
                setError("A recovery phrase has 12 or 24 words.");
                return;
              }
              go({ kind: "password", secret: { phrase: words.join(" ").toLowerCase() }, back: step });
            }}
          />
        )}

        {step.kind === "importKey" && (
          <ImportSecret
            title="Import a private key"
            label="Private key"
            placeholder="0x followed by 64 hex characters"
            onBack={() => go({ kind: "choose" })}
            onNext={(v) => {
              if (!/^(0x)?[0-9a-fA-F]{64}$/.test(v.trim())) {
                setError("A private key is 64 hex characters (32 bytes).");
                return;
              }
              go({ kind: "password", secret: { key: v.trim() }, back: step });
            }}
          />
        )}

        {step.kind === "password" && (
          <ChoosePassword
            busy={busy}
            onBack={() => go(step.back)}
            onSubmit={async (password) => {
              setBusy(true);
              setError(null);
              try {
                const status =
                  "phrase" in step.secret
                    ? await walletApi.create(step.secret.phrase, password)
                    : await walletApi.importKey(step.secret.key, password);
                onDone(status);
              } catch (e) {
                setError(walletErrorText(e));
              } finally {
                setBusy(false);
              }
            }}
          />
        )}

        {error && (
          <p className="wallet__error" role="alert">
            {error}
          </p>
        )}
      </div>
    </div>
  );
}

function ShowPhrase({ phrase, onBack, onNext }: { phrase: string; onBack: () => void; onNext: () => void }) {
  const [revealed, setRevealed] = useState(false);
  const [saved, setSaved] = useState(false);
  const words = phrase.split(" ");
  return (
    <>
      <h1 className="wallet__title">Write down your recovery phrase</h1>
      <p className="wallet__muted">
        These 24 words are the only way to get your funds back if you lose this computer or forget your password.
        Write them on paper in order and keep them somewhere safe. Never type them into a website or share them.
      </p>
      <div className={`wallet__phrase ${revealed ? "" : "wallet__phrase--hidden"}`} aria-hidden={!revealed}>
        {words.map((w, i) => (
          <span key={i} className="wallet__word">
            <span className="wallet__word-n">{i + 1}</span>
            {revealed ? w : "•••••"}
          </span>
        ))}
      </div>
      {!revealed && (
        <button type="button" className="wallet__btn" onClick={() => setRevealed(true)}>
          Show phrase
        </button>
      )}
      <label className="wallet__check">
        <input type="checkbox" checked={saved} onChange={(e) => setSaved(e.target.checked)} disabled={!revealed} />
        I wrote down all 24 words in order.
      </label>
      <div className="wallet__actions">
        <button type="button" className="wallet__btn" onClick={onBack}>
          Back
        </button>
        <button type="button" className="wallet__btn wallet__btn--primary" disabled={!saved} onClick={onNext}>
          Continue
        </button>
      </div>
    </>
  );
}

function ConfirmPhrase({
  phrase,
  positions,
  onBack,
  onConfirmed,
}: {
  phrase: string;
  positions: number[];
  onBack: () => void;
  onConfirmed: () => void;
}) {
  const words = useMemo(() => phrase.split(" "), [phrase]);
  const [typed, setTyped] = useState<string[]>(() => positions.map(() => ""));
  const [wrong, setWrong] = useState(false);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const ok = positions.every((p, i) => typed[i].trim().toLowerCase() === words[p]);
    setWrong(!ok);
    if (ok) onConfirmed();
  };
  return (
    <form onSubmit={submit}>
      <h1 className="wallet__title">Check your backup</h1>
      <p className="wallet__muted">Type these words from your written phrase.</p>
      <div className="wallet__confirm-grid">
        {positions.map((p, i) => (
          <label key={p} className="wallet__field">
            Word {p + 1}
            <input
              value={typed[i]}
              onChange={(e) => setTyped((t) => t.map((v, j) => (j === i ? e.target.value : v)))}
              autoComplete="off"
              spellCheck={false}
              autoFocus={i === 0}
            />
          </label>
        ))}
      </div>
      {wrong && <p className="wallet__error">Those words don't match. Check your written phrase.</p>}
      <div className="wallet__actions">
        <button type="button" className="wallet__btn" onClick={onBack}>
          Show phrase again
        </button>
        <button type="submit" className="wallet__btn wallet__btn--primary">
          Continue
        </button>
      </div>
    </form>
  );
}

function ImportSecret({
  title,
  label,
  placeholder,
  multiline,
  onBack,
  onNext,
}: {
  title: string;
  label: string;
  placeholder: string;
  multiline?: boolean;
  onBack: () => void;
  onNext: (value: string) => void;
}) {
  const [value, setValue] = useState("");
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        onNext(value);
      }}
    >
      <h1 className="wallet__title">{title}</h1>
      <p className="wallet__muted">It's encrypted with your password and never leaves this computer.</p>
      <label className="wallet__field">
        {label}
        {multiline ? (
          <textarea
            value={value}
            onChange={(e) => setValue(e.target.value)}
            placeholder={placeholder}
            rows={4}
            autoComplete="off"
            spellCheck={false}
            autoFocus
          />
        ) : (
          <input
            type="password"
            value={value}
            onChange={(e) => setValue(e.target.value)}
            placeholder={placeholder}
            autoComplete="off"
            spellCheck={false}
            autoFocus
          />
        )}
      </label>
      <div className="wallet__actions">
        <button type="button" className="wallet__btn" onClick={onBack}>
          Back
        </button>
        <button type="submit" className="wallet__btn wallet__btn--primary" disabled={value.trim() === ""}>
          Continue
        </button>
      </div>
    </form>
  );
}

function ChoosePassword({
  busy,
  onBack,
  onSubmit,
}: {
  busy: boolean;
  onBack: () => void;
  onSubmit: (password: string) => Promise<void>;
}) {
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const tooShort = pw.length > 0 && pw.length < 8;
  const mismatch = pw2.length > 0 && pw !== pw2;
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (pw.length >= 8 && pw === pw2) void onSubmit(pw);
      }}
    >
      <h1 className="wallet__title">Choose a password</h1>
      <p className="wallet__muted">
        You'll type it to unlock the wallet in the Hub. It can't be recovered, but your recovery phrase or key can
        always restore the wallet.
      </p>
      <label className="wallet__field">
        Password (at least 8 characters)
        <input type="password" value={pw} onChange={(e) => setPw(e.target.value)} autoComplete="new-password" autoFocus />
      </label>
      <label className="wallet__field">
        Type it again
        <input type="password" value={pw2} onChange={(e) => setPw2(e.target.value)} autoComplete="new-password" />
      </label>
      {tooShort && <p className="wallet__muted">Use at least 8 characters.</p>}
      {mismatch && <p className="wallet__error">The passwords don't match.</p>}
      <div className="wallet__actions">
        <button type="button" className="wallet__btn" onClick={onBack} disabled={busy}>
          Back
        </button>
        <button
          type="submit"
          className="wallet__btn wallet__btn--primary"
          disabled={busy || pw.length < 8 || pw !== pw2}
        >
          {busy ? "Encrypting…" : "Create wallet"}
        </button>
      </div>
    </form>
  );
}
