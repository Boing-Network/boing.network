import { useState, type ReactNode } from "react";
import { shortHex } from "../../lib/format";
import type { ObserverNavigate } from "./ObserverView";

export function CopyButton({ value, label = "Copy" }: { value: string; label?: string }): React.ReactElement {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="observer__copy"
      title={`Copy ${value}`}
      aria-label={`${label}: ${value}`}
      onClick={() => {
        void navigator.clipboard
          .writeText(value)
          .then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
          })
          .catch(() => {});
      }}
    >
      {copied ? "Copied" : "Copy"}
    </button>
  );
}

type LinkProps = { navigate: ObserverNavigate; full?: boolean };

export function AccountLink({ address, navigate, full }: LinkProps & { address: string }): React.ReactElement {
  return (
    <button
      type="button"
      className="observer__link observer__mono"
      title={address}
      onClick={() => navigate({ kind: "account", address: address.toLowerCase() })}
    >
      {full ? address : shortHex(address)}
    </button>
  );
}

export function TxLink({ id, navigate, full }: LinkProps & { id: string }): React.ReactElement {
  return (
    <button
      type="button"
      className="observer__link observer__mono"
      title={id}
      onClick={() => navigate({ kind: "tx", id: id.toLowerCase() })}
    >
      {full ? id : shortHex(id)}
    </button>
  );
}

export function BlockLink({ height, navigate }: { height: number; navigate: ObserverNavigate }): React.ReactElement {
  return (
    <button type="button" className="observer__link" onClick={() => navigate({ kind: "block", height })}>
      #{height.toLocaleString()}
    </button>
  );
}

export function Fields({ children }: { children: ReactNode }): React.ReactElement {
  return <dl className="observer__fields">{children}</dl>;
}

export function Field({ label, children }: { label: string; children: ReactNode }): React.ReactElement {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

export function Panel({ title, actions, children }: { title?: string; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="observer__panel">
      {(title || actions) && (
        <div className="observer__panel-head">
          {title && <h2 className="observer__h2">{title}</h2>}
          {actions}
        </div>
      )}
      {children}
    </section>
  );
}

export function Loading({ what }: { what: string }): React.ReactElement {
  return (
    <p className="observer__muted" role="status">
      Loading {what}…
    </p>
  );
}

export function ErrorNote({ message, onRetry }: { message: string; onRetry?: () => void }): React.ReactElement {
  return (
    <div className="observer__error" role="alert">
      <span>{message}</span>
      {onRetry && (
        <button type="button" className="observer__btn" onClick={onRetry}>
          Retry
        </button>
      )}
    </div>
  );
}

export function StatusBadge({ success, error }: { success: boolean | null; error?: string | null }) {
  if (success == null) return <span className="observer__badge">Pending</span>;
  return success ? (
    <span className="observer__badge observer__badge--ok">Success</span>
  ) : (
    <span className="observer__badge observer__badge--fail" title={error ?? undefined}>
      Failed
    </span>
  );
}
