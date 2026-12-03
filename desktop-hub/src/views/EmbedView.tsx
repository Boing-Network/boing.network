import { useState, useCallback, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AppIcon } from "../components/AppIcons";
import { BoingLoaderDots } from "../components/BoingLoaderDots";
import { openExternal } from "../lib/openExternal";
import { isTauri } from "../lib/tauri";

/** Embed ids whose native webview has finished a first load (survives tab switches). */
const loadedEmbeds = new Set<string>();

type Props = {
  url: string;
  title: string;
  appId: string;
  /** Inactive embeds stay mounted (hidden) so the app keeps its state between tab switches. */
  active?: boolean;
  /** A modal or overlay is open: native webviews would paint over it, so hide them meanwhile. */
  suspended?: boolean;
};

function LoadingSpinner() {
  return (
    <div className="app-loading" role="status" aria-live="polite" aria-busy="true" aria-label="Loading app">
      <BoingLoaderDots size="lg" />
      <span className="app-loading-text">Loading…</span>
    </div>
  );
}

function ErrorFallback({
  onRetry,
  onOpenInBrowser,
  title,
}: {
  onRetry: () => void;
  onOpenInBrowser: () => void;
  title: string;
}) {
  return (
    <div className="app-error" role="alert">
      <p className="app-error-title">Couldn’t load {title}</p>
      <p className="app-error-desc">Check your connection or open the app in your browser.</p>
      <div className="app-error-actions">
        <button type="button" className="app-error-btn" onClick={onRetry}>
          Retry
        </button>
        <button type="button" className="app-error-btn primary" onClick={onOpenInBrowser}>
          Open in browser
        </button>
      </div>
    </div>
  );
}

export function EmbedView(props: Props) {
  return isTauri() ? <NativeEmbedView {...props} /> : <IframeEmbedView {...props} />;
}

/**
 * Desktop: Observer, Express and Finance forbid framing (X-Frame-Options DENY /
 * frame-ancestors 'none'), so each app runs in its own native child webview, positioned
 * over this view's content area by the Rust side (src-tauri/src/embeds.rs).
 */
function NativeEmbedView({ url, title, appId, active = true, suspended = false }: Props) {
  const contentRef = useRef<HTMLDivElement>(null);
  const [loading, setLoading] = useState(() => !loadedEmbeds.has(appId));
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const visible = active && !suspended && !error;

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<{ id: string }>("hub-embed-loaded", (ev) => {
      if (ev.payload.id !== appId) return;
      loadedEmbeds.add(appId);
      setLoading(false);
      setError(false);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, [appId]);

  useEffect(() => {
    if (!visible) return;
    const el = contentRef.current;
    if (!el) return;
    let frame = 0;
    const place = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const r = el.getBoundingClientRect();
        void invoke("embed_show", {
          id: appId,
          url,
          x: r.left,
          y: r.top,
          width: r.width,
          height: r.height,
        }).catch(() => {
          setLoading(false);
          setError(true);
        });
      });
    };
    place();
    const ro = new ResizeObserver(place);
    ro.observe(el);
    window.addEventListener("resize", place);
    return () => {
      cancelAnimationFrame(frame);
      ro.disconnect();
      window.removeEventListener("resize", place);
      void invoke("embed_hide_all").catch(() => {});
    };
  }, [visible, appId, url, attempt]);

  useEffect(() => {
    if (!loading || error || !visible) return;
    const t = setTimeout(() => {
      setLoading(false);
      setError(true);
    }, 25000);
    return () => clearTimeout(t);
  }, [loading, error, visible, attempt]);

  const handleRetry = useCallback(() => {
    setError(false);
    setLoading(true);
    setAttempt((a) => a + 1);
    void invoke("embed_reload", { id: appId }).catch(() => {});
  }, [appId]);

  const handleOpenInBrowser = useCallback(async () => {
    try {
      await openExternal(url);
    } catch {
      /* allowlist / open failure */
    }
  }, [url]);

  if (!active) return null;

  return (
    <div className="app-window">
      <EmbedTitleBar title={title} appId={appId} onOpenInBrowser={handleOpenInBrowser} />
      <div className="app-content" ref={contentRef}>
        {error ? (
          <ErrorFallback onRetry={handleRetry} onOpenInBrowser={handleOpenInBrowser} title={title} />
        ) : (
          loading && <LoadingSpinner />
        )}
      </div>
    </div>
  );
}

function EmbedTitleBar({
  title,
  appId,
  onOpenInBrowser,
}: {
  title: string;
  appId: string;
  onOpenInBrowser: () => void;
}) {
  return (
    <header className="app-title-bar" aria-label={`${title} window`}>
      <span className="app-title-bar-icon">
        <AppIcon appId={appId} size={18} />
      </span>
      <span className="app-title-bar-title">{title}</span>
      <div className="app-title-bar-actions">
        <button
          type="button"
          className="app-title-bar-btn"
          onClick={onOpenInBrowser}
          title={`Open ${title} in browser`}
          aria-label={`Open ${title} in default browser`}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden>
            <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
            <polyline points="15 3 21 3 21 9" />
            <line x1="10" y1="14" x2="21" y2="3" />
          </svg>
          <span className="app-title-bar-btn-label">Open in browser</span>
        </button>
      </div>
    </header>
  );
}

/** Browser / `vite dev` preview only: the desktop app uses native webviews instead. */
function IframeEmbedView({ url, title, appId, active = true }: Props) {
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [iframeKey, setIframeKey] = useState(0);

  const handleLoad = useCallback(() => {
    setLoading(false);
    setError(false);
  }, []);

  const handleError = useCallback(() => {
    setLoading(false);
    setError(true);
  }, []);

  const handleRetry = useCallback(() => {
    setError(false);
    setLoading(true);
    setIframeKey((k) => k + 1);
  }, []);

  const iframeUrl = url;

  useEffect(() => {
    if (!loading || error) return;
    const t = setTimeout(() => {
      setLoading(false);
      setError(true);
    }, 20000);
    return () => clearTimeout(t);
  }, [loading, error, iframeKey]);

  const handleOpenInBrowser = useCallback(async () => {
    try {
      await openExternal(iframeUrl);
    } catch {
      /* allowlist / open failure — leave the embed as-is */
    }
  }, [iframeUrl]);

  return (
    <div className="app-window" hidden={!active} aria-hidden={!active}>
      <EmbedTitleBar title={title} appId={appId} onOpenInBrowser={handleOpenInBrowser} />
      <div className="app-content">
        {error ? (
          <ErrorFallback onRetry={handleRetry} onOpenInBrowser={handleOpenInBrowser} title={title} />
        ) : (
          <>
            {loading && <LoadingSpinner />}
            {/*
              Cross-origin embeds need allow-scripts + allow-same-origin so the remote
              apps can use their own storage/cookies. That combination does not isolate
              the iframe from itself; CSP + shell.open allowlist harden the hub shell.
            */}
            <iframe
              key={iframeKey}
              className="app-embed"
              src={iframeUrl}
              title={title}
              sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox"
              allow="clipboard-read; clipboard-write"
              referrerPolicy="strict-origin-when-cross-origin"
              onLoad={handleLoad}
              onError={handleError}
              style={{ opacity: loading ? 0 : 1 }}
            />
          </>
        )}
      </div>
    </div>
  );
}
