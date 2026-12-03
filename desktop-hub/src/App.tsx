import { Fragment, useState, useEffect, useCallback, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { HUB_APP_URLS, type HubView } from "./config";
import {
  STORAGE_KEY_VIEW,
  STORAGE_KEY_LAST_APP,
  getWelcomeDismissed,
  setWelcomeDismissed,
  clearWelcomeDismissed,
  getShowIntro,
  setShowIntro,
} from "./lib/storage";
import { AppIcon } from "./components/AppIcons";
import { IntroView } from "./components/IntroView";
import { UpdateOverlay } from "./components/UpdateOverlay";
import { HubFooter } from "./components/HubFooter";
import { RpcDiagnosticsModal } from "./components/RpcDiagnosticsModal";
import { HubRpcConfigProvider } from "./lib/hubRpcConfig";
import { ChainProvider } from "./lib/chain";
import { WalletProvider } from "./lib/walletContext";
import { useUpdateCheck } from "./hooks/useUpdateCheck";
import { isTauri } from "./lib/tauri";
import { HomeView } from "./views/HomeView";
import { EmbedView } from "./views/EmbedView";
import { QaOperatorView } from "./views/QaOperatorView";
import { ObserverView, type ObserverRoute } from "./views/observer/ObserverView";
import { WalletView } from "./views/wallet/WalletView";
import { FinanceView } from "./views/finance/FinanceView";
import { WelcomeView } from "./views/WelcomeView";
import { HubEngraveBackground } from "./components/HubEngraveBackground";
import "./styles.css";

const NAV_ITEMS: { id: HubView; label: string; description: string; operator?: boolean }[] = [
  { id: "home", label: "Home", description: "Boing Network overview" },
  { id: "observer", label: "Observer", description: "Explore blocks, transactions and accounts" },
  { id: "express", label: "Wallet", description: "Send and receive BOING with keys kept in your system keychain" },
  { id: "finance", label: "Finance", description: "Swap tokens and see pools and your portfolio" },
  { id: "network", label: "Testnet", description: "Testnet ecosystem — register, faucet, quests, developers" },
  {
    id: "qa",
    label: "QA operator",
    description: "Day-to-day governance QA pool — list, vote, and apply policy in the hub (no shell required)",
    operator: true,
  },
];

function isValidView(v: string): v is HubView {
  return ["home", "observer", "express", "finance", "network", "qa"].includes(v);
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

const EMBED_VIEWS = ["network"] as const;
type EmbedViewId = (typeof EMBED_VIEWS)[number];

function isEmbedViewId(v: HubView): v is EmbedViewId {
  return (EMBED_VIEWS as readonly string[]).includes(v);
}

const WINDOW_TITLE_BASE = "Boing Network Hub";

type AppPhase = "intro" | "welcome" | "app";

/**
 * When coming from splash (at /app), update check already ran there — skip "updating".
 * Goes straight to intro (if enabled), welcome, or app.
 */
function getInitialPhase(): AppPhase {
  return getShowIntro() ? "intro" : getWelcomeDismissed() ? "app" : "welcome";
}

function App() {
  const [phase, setPhase] = useState<AppPhase>(getInitialPhase);
  const [view, setViewState] = useState<HubView>("home");
  const [lastEmbedView, setLastEmbedView] = useState<HubView | null>(null);
  const [showIntroNextLaunch, setShowIntroNextLaunchState] = useState(getShowIntro);
  const mainRef = useRef<HTMLElement>(null);
  const { status: updateStatus, runCheck, clearStatus } = useUpdateCheck();
  const [rpcDiagnosticsOpen, setRpcDiagnosticsOpen] = useState(false);
  const [settingsMenuOpen, setSettingsMenuOpen] = useState(false);
  /** Embedded apps stay mounted once opened, so switching tabs keeps wallet / DEX state. */
  const [mountedEmbeds, setMountedEmbeds] = useState<EmbedViewId[]>([]);
  /** Built-in Observer stays mounted once opened, so its navigation history survives tab switches. */
  const [observerMounted, setObserverMounted] = useState(false);
  const [walletMounted, setWalletMounted] = useState(false);
  const [financeMounted, setFinanceMounted] = useState(false);
  /** Set by other built-in apps (e.g. Wallet history) to open a page in Observer. */
  const [observerRoute, setObserverRoute] = useState<ObserverRoute | null>(null);

  const [pendingView, setPendingView] = useState<HubView | null>(null);

  const enterApp = useCallback((startView?: HubView) => {
    setWelcomeDismissed();
    if (startView) setPendingView(startView);
    setPhase("app");
  }, []);

  const handleShowWelcome = useCallback(() => {
    clearWelcomeDismissed();
    setPhase("welcome");
  }, []);

  const handleShowIntroNextLaunchChange = useCallback((show: boolean) => {
    setShowIntro(show);
    setShowIntroNextLaunchState(show);
  }, []);

  const dismissUpdateFeedback = useCallback(() => {
    clearStatus();
  }, [clearStatus]);

  const handleCheckForUpdates = useCallback(() => {
    void runCheck({ persistError: true, notifyUpToDate: true }).then((result) => {
      if (result === "proceed") clearStatus();
    });
  }, [runCheck, clearStatus]);

  const handleIntroComplete = useCallback((skipIntroNextTime: boolean) => {
    if (skipIntroNextTime) {
      setShowIntro(false);
      setShowIntroNextLaunchState(false);
    }
    setPhase(getWelcomeDismissed() ? "app" : "welcome");
  }, []);

  useEffect(() => {
    if (phase !== "app") return;
    try {
      const stored = localStorage.getItem(STORAGE_KEY_VIEW);
      if (stored && isValidView(stored)) {
        setViewState(stored);
        if (stored !== "home") setLastEmbedView(stored);
      }
      const lastApp = localStorage.getItem(STORAGE_KEY_LAST_APP);
      if (lastApp && isValidView(lastApp) && lastApp !== "home") setLastEmbedView(lastApp);
    } catch {
      /* ignore */
    }
  }, [phase]);

  const setView = useCallback((next: HubView) => {
    setViewState(next);
    if (next !== "home") setLastEmbedView(next);
    try {
      localStorage.setItem(STORAGE_KEY_VIEW, next);
      if (next !== "home") localStorage.setItem(STORAGE_KEY_LAST_APP, next);
    } catch {
      /* ignore */
    }
    mainRef.current?.focus({ preventScroll: true });
  }, []);

  // Welcome screen shortcuts ("Open wallet", "Register on testnet") land directly on that app.
  useEffect(() => {
    if (phase !== "app" || pendingView == null) return;
    setPendingView(null);
    setView(pendingView);
  }, [phase, pendingView, setView]);

  useEffect(() => {
    if (phase !== "app") return;
    const onKeyDown = (e: KeyboardEvent) => {
      // Don't hijack keys a modal or a form field already handled (e.g. Esc closing RPC
      // diagnostics, or Esc while editing QA operator JSON drafts).
      if (e.defaultPrevented || rpcDiagnosticsOpen) return;
      if (e.key === "Escape") {
        if (isEditableTarget(e.target)) return;
        setView("home");
        e.preventDefault();
        return;
      }
      if (e.altKey && e.key >= "1" && e.key <= "6") {
        const i = Number(e.key) - 1;
        const item = NAV_ITEMS[i];
        if (item) {
          e.preventDefault();
          setView(item.id);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [phase, setView, rpcDiagnosticsOpen]);

  useEffect(() => {
    if (phase !== "app") return;
    mainRef.current?.focus({ preventScroll: true });
  }, [phase]);

  useEffect(() => {
    if (phase !== "app") return;
    const label = view === "home" ? "Home" : NAV_ITEMS.find((n) => n.id === view)?.label ?? view;
    const title = view === "home" ? WINDOW_TITLE_BASE : `${label} — ${WINDOW_TITLE_BASE}`;
    document.title = title;
    if (isTauri()) {
      void getCurrentWindow().setTitle(title).catch(() => {});
    }
  }, [phase, view]);

  const isEmbedView = isEmbedViewId(view);
  const isQaView = view === "qa";
  // Native app webviews paint above the hub UI, so hide them while a modal or overlay shows.
  const embedsSuspended =
    rpcDiagnosticsOpen || settingsMenuOpen || (updateStatus.phase !== "idle" && updateStatus.phase !== "ready");

  useEffect(() => {
    if (view === "observer") setObserverMounted(true);
    if (view === "express") setWalletMounted(true);
    if (view === "finance") setFinanceMounted(true);
    if (!isEmbedViewId(view)) return;
    setMountedEmbeds((prev) => (prev.includes(view) ? prev : [...prev, view]));
  }, [view]);
  const lastUsedAppId: HubView | null = lastEmbedView;

  if (phase === "intro") {
    return <IntroView onComplete={handleIntroComplete} />;
  }

  if (phase === "welcome") {
    return (
      <>
        <UpdateOverlay
          status={updateStatus}
          onDismissError={dismissUpdateFeedback}
          onRetryError={() => void runCheck({ persistError: true })}
        />
        <WelcomeView
          onOpenWallet={() => enterApp("express")}
          onRegister={() => enterApp("network")}
          onContinueAsGuest={() => enterApp()}
        />
      </>
    );
  }

  return (
    <div className="hub">
      <HubEngraveBackground />
      <HubRpcConfigProvider>
      <ChainProvider>
      <WalletProvider>
      <UpdateOverlay
        status={updateStatus}
        onDismissError={dismissUpdateFeedback}
        onRetryError={() => void runCheck({ persistError: true })}
      />
      <RpcDiagnosticsModal open={rpcDiagnosticsOpen} onClose={() => setRpcDiagnosticsOpen(false)} />
      <a href="#main-content" className="skip-link">
        Skip to main content
      </a>
      <aside className="hub-sidebar">
        <div
          className="hub-brand"
          role="button"
          tabIndex={0}
          onClick={() => setView("home")}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              setView("home");
            }
          }}
          aria-label="Boing Network — go to Home"
        >
          <img src="/favicon.svg" alt="" className="hub-logo" />
          <span className="hub-title">Boing Network</span>
        </div>
        <nav className="hub-nav" aria-label="Main navigation">
          {NAV_ITEMS.map((item, index) => (
            <Fragment key={item.id}>
              {item.operator && !NAV_ITEMS[index - 1]?.operator && (
                <div className="hub-nav-section" role="presentation">
                  Operator tools
                </div>
              )}
              <button
                type="button"
                className={`hub-nav-item ${view === item.id ? "active" : ""}`}
                onClick={() => setView(item.id)}
                title={`${item.description} (Alt+${index + 1})`}
                aria-current={view === item.id ? "page" : undefined}
              >
                <span className="hub-nav-icon">
                  <AppIcon appId={item.id} size={18} />
                </span>
                <span className="hub-nav-label">{item.label}</span>
              </button>
            </Fragment>
          ))}
        </nav>
        <HubFooter
          onShowWelcome={handleShowWelcome}
          showIntroNextLaunch={showIntroNextLaunch}
          onShowIntroNextLaunchChange={handleShowIntroNextLaunchChange}
          onCheckForUpdates={handleCheckForUpdates}
          onOpenRpcDiagnostics={() => setRpcDiagnosticsOpen(true)}
          onSettingsOpenChange={setSettingsMenuOpen}
        />
      </aside>
      <main
        id="main-content"
        ref={mainRef}
        className="hub-main"
        tabIndex={-1}
        role="main"
        aria-label={
          view === "home"
            ? "Home"
            : isEmbedView || isQaView || view === "observer" || view === "express" || view === "finance"
              ? (NAV_ITEMS.find((n) => n.id === view)?.label ?? "App")
              : undefined
        }
      >
        {view === "home" && <HomeView onNavigate={setView} lastUsedAppId={lastUsedAppId} />}
        {isQaView && <QaOperatorView />}
        {observerMounted && (
          <div className="hub-native-view" hidden={view !== "observer"}>
            <ObserverView externalRoute={observerRoute} />
          </div>
        )}
        {financeMounted && (
          <div className="hub-native-view" hidden={view !== "finance"}>
            <FinanceView
              onOpenWallet={() => setView("express")}
              onOpenInObserver={(route) => {
                setObserverRoute({ ...route });
                setView("observer");
              }}
            />
          </div>
        )}
        {walletMounted && (
          <div className="hub-native-view" hidden={view !== "express"}>
            <WalletView
              onOpenInObserver={(route) => {
                setObserverRoute({ ...route });
                setView("observer");
              }}
            />
          </div>
        )}
        {mountedEmbeds.map((id) => (
          <EmbedView
            key={id}
            appId={id}
            url={HUB_APP_URLS[id]}
            title={NAV_ITEMS.find((n) => n.id === id)?.label ?? id}
            active={view === id}
            suspended={embedsSuspended}
          />
        ))}
      </main>
      </WalletProvider>
      </ChainProvider>
      </HubRpcConfigProvider>
    </div>
  );
}

export default App;
