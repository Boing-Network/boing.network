import { useState } from "react";

function useCopy(value: string): [boolean, () => void] {
  const [copied, setCopied] = useState(false);
  const copy = () =>
    void navigator.clipboard
      .writeText(value)
      .then(() => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1200);
      })
      .catch(() => {});
  return [copied, copy];
}

/** Preformatted command with a copy button. */
export function CodeBlock({ code }: { code: string }): React.ReactElement {
  const [copied, copy] = useCopy(code);
  return (
    <pre className="tn__code">
      <button type="button" className="tn__btn tn__copy" onClick={copy}>
        {copied ? "Copied" : "Copy"}
      </button>
      {code}
    </pre>
  );
}

/** Inline link-style copy button. */
export function CopyText({ value, label = "Copy" }: { value: string; label?: string }): React.ReactElement {
  const [copied, copy] = useCopy(value);
  return (
    <button type="button" className="tn__link" onClick={copy}>
      {copied ? "Copied" : label}
    </button>
  );
}
