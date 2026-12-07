import { useEffect, useState } from "react";
import { openExternal } from "../../lib/openExternal";
import { formatBytes } from "../../lib/node";
import { CopyText } from "../testnet/CodeBlock";
import { DISCORD_URL } from "../testnet/validatorGuide";
import { IS_WINDOWS, NodeHelp, NodeProblems, Progress, SyncStatus, type NodeActions } from "./NodeParts";
import type { HubNode } from "./useHubNode";

export type WizardStep = "install" | "start" | "sync" | "fund" | "register";

const STEPS: Array<{ id: WizardStep; label: string }> = [
  { id: "install", label: "Install" },
  { id: "start", label: "Start" },
  { id: "sync", label: "Sync" },
  { id: "fund", label: "Get BOING" },
  { id: "register", label: "Register" },
];

export interface WizardFunding {
  /** Bond plus fee headroom, formatted ("102"). */
  needed: string;
  /** Current balance formatted, or null while loading. */
  balance: string | null;
  /** 0..100 toward `needed`. */
  pct: number;
  enough: boolean;
  /** Faucet claims needed on their own. */
  faucetDays: number;
  address: string | null;
  claimFaucet: () => Promise<void>;
  faucetBusy: boolean;
  faucetMsg: string | null;
  /** One-time validator grant: tops the wallet up to `needed`. */
  requestGrant: () => Promise<void>;
  grantBusy: boolean;
  grantMsg: string | null;
  /** The grant was refused or isn't available: show the other ways. */
  grantFailed: boolean;
}

export interface WizardRegistration {
  bond: string;
  fee: string | null;
  walletUnlocked: boolean;
  registrationOpen: boolean;
  busy: boolean;
  error: string | null;
  register: () => Promise<void>;
}

/** Which steps are finished, from the live state. */
export function wizardDone(node: HubNode, funded: boolean, registered: boolean): Record<WizardStep, boolean> {
  const info = node.info;
  return {
    install: Boolean(info?.installed),
    start: Boolean(info?.running || info?.restoring),
    sync: node.synced,
    fund: funded,
    register: registered,
  };
}

/**
 * First-run setup, one step per screen: install the node, start it (fast start from the snapshot or a
 * full sync), wait for the sync, get BOING for the bond, register. It moves on by itself as each step
 * completes; finished steps can be revisited from the step bar.
 */
export function SetupWizard({
  node,
  actions,
  funding,
  registration,
  hasWallet,
  onOpenWallet,
  onAdvanced,
}: {
  node: HubNode;
  actions: NodeActions;
  funding: WizardFunding;
  registration: WizardRegistration;
  hasWallet: boolean;
  onOpenWallet: () => void;
  /** Skip the wizard: register a node on a server, or use the full dashboard. */
  onAdvanced: () => void;
}): React.ReactElement | null {
  const { info, snapshot } = node;
  const done = wizardDone(node, funding.enough, false);
  const firstOpen = STEPS.find((s) => !done[s.id])?.id ?? "register";
  const [picked, setPicked] = useState<WizardStep | null>(null);
  // Follow progress automatically: a picked step is dropped once the live state moves past it.
  useEffect(() => setPicked(null), [firstOpen]);
  const step = picked ?? firstOpen;
  const reachable = (id: WizardStep) =>
    done[id] || id === firstOpen || (id === "fund" && (done.start || firstOpen === "sync")) || (id === "register" && done.fund && firstOpen === "sync");
  if (!info) return null;
  const { busy } = actions;
  const installPct = actions.installProgress?.total
    ? Math.round((actions.installProgress.downloaded / actions.installProgress.total) * 100)
    : null;

  return (
    <div className="vw">
      <ol className="vw__bar" aria-label="Setup steps">
        {STEPS.map((s, i) => {
          const state = s.id === step ? "current" : done[s.id] ? "done" : "todo";
          return (
            <li key={s.id} className={`vw__dot vw__dot--${state}`}>
              <button type="button" disabled={!reachable(s.id) || s.id === step} onClick={() => setPicked(s.id)} aria-current={s.id === step ? "step" : undefined}>
                <span className="vw__dot-mark">{done[s.id] && s.id !== step ? "✓" : i + 1}</span>
                <span className="vw__dot-label">{s.label}</span>
              </button>
            </li>
          );
        })}
      </ol>

      <div className="vw__card">
        {step === "install" && (
          <>
            <h2 className="vw__title">Install the Boing node</h2>
            <p className="vw__lead">The Hub downloads the official node, checks it and runs it for you in the background.</p>
            <NodeProblems node={node} actions={actions} />
            <div className="vw__actions">
              <button type="button" className="tn__btn tn__btn--primary tn__btn--wide" disabled={!!busy || info.installing} onClick={() => void actions.install()}>
                {busy || info.installing ? `Downloading${installPct != null ? ` ${installPct}%` : "…"}` : "Install"}
              </button>
            </div>
          </>
        )}

        {step === "start" && (
          <>
            <h2 className="vw__title">Start your node</h2>
            {!info.hasChainData && snapshot ? (
              <>
                <p className="vw__lead">Your node needs a copy of the blockchain first. How should it get one?</p>
                <div className="vd__choices">
                  <button type="button" className="vd__choice vd__choice--recommended vw__choice" disabled={!!busy} onClick={() => void actions.fastStart(false)}>
                    <span className="tn__row">
                      <strong>Fast start</strong>
                      <span className="tn__badge tn__badge--ok">recommended</span>
                    </span>
                    <span className="tn__muted tn__small">Ready in about 25 minutes · {formatBytes(snapshot.sizeBytes)} download</span>
                  </button>
                  <button type="button" className="vd__choice vw__choice" disabled={!!busy} onClick={() => void actions.start()}>
                    <strong>Full sync</strong>
                    <span className="tn__muted tn__small">Checks every block yourself · about 30 minutes or more</span>
                  </button>
                </div>
              </>
            ) : (
              <>
                <p className="vw__lead">
                  {info.hasChainData
                    ? "Your node is stopped. Start it to continue."
                    : "It downloads the blockchain first, which takes about 30 minutes, longer from far away or on a slow disk."}
                </p>
                <div className="vw__actions">
                  <button type="button" className="tn__btn tn__btn--primary tn__btn--wide" disabled={!!busy} onClick={() => void actions.start()}>
                    {busy ?? "Start my node"}
                  </button>
                </div>
              </>
            )}
            <NodeProblems node={node} actions={actions} />
            {IS_WINDOWS && !info.hasChainData && <p className="vw__note">If Windows asks whether boing-node can use the network, choose Allow.</p>}
            {info.hasChainData && <NodeHelp node={node} actions={actions} />}
          </>
        )}

        {step === "sync" && (
          <>
            <h2 className="vw__title">{node.synced ? "Your node is synced" : "Your node is catching up"}</h2>
            <p className="vw__lead">
              {node.synced
                ? "It's up to date with the network."
                : "You can close this window. The Hub keeps your node running in the tray."}
            </p>
            <SyncStatus node={node} actions={actions} />
            <NodeProblems node={node} actions={actions} />
            {!done.fund && (
              <div className="vw__actions">
                <button type="button" className="tn__btn tn__btn--primary" onClick={() => setPicked("fund")}>
                  Get BOING meanwhile →
                </button>
              </div>
            )}
            <NodeHelp node={node} actions={actions} />
          </>
        )}

        {step === "fund" && (
          <>
            <h2 className="vw__title">Get {funding.needed} test BOING</h2>
            <p className="vw__lead">
              100 BOING is your validator bond (you get it back when you leave), plus a little for fees. Test BOING is free.
            </p>
            {funding.enough ? (
              <>
                <div className="tn__success" role="status">
                  You have {funding.balance} BOING. That's enough.
                </div>
                {!node.synced && (
                  <div className="vw__actions">
                    <button type="button" className="tn__btn" onClick={() => setPicked("sync")}>
                      ← Back to the sync
                    </button>
                  </div>
                )}
              </>
            ) : !hasWallet ? (
              <div className="vw__actions">
                <button type="button" className="tn__btn tn__btn--primary tn__btn--wide" onClick={onOpenWallet}>
                  Create a wallet first
                </button>
              </div>
            ) : (
              <>
                <div className="vd__status">
                  <div className="vd__status-head">
                    {funding.balance ?? "…"} of {funding.needed} BOING
                  </div>
                  <Progress pct={funding.pct} label="Balance" />
                </div>
                <div className="vw__actions">
                  <button
                    type="button"
                    className="tn__btn tn__btn--primary tn__btn--wide"
                    disabled={funding.grantBusy}
                    onClick={() => void funding.requestGrant()}
                  >
                    {funding.grantBusy ? "Requesting…" : "Get my BOING"}
                  </button>
                </div>
                {funding.grantMsg && <p className={funding.grantFailed ? "tn__warn tn__small" : "vw__note"}>{funding.grantMsg}</p>}
                {funding.grantFailed && (
                  <div className="vd__choices">
                    <div className="vd__choice">
                      <strong>Daily faucet</strong>
                      <span className="tn__muted tn__small">
                        20 BOING a day{funding.faucetDays > 1 ? ` · about ${funding.faucetDays} days` : ""}
                      </span>
                      <button type="button" className="tn__btn" disabled={funding.faucetBusy} onClick={() => void funding.claimFaucet()}>
                        {funding.faucetBusy ? "Requesting…" : "Claim 20 BOING"}
                      </button>
                    </div>
                    <div className="vd__choice">
                      <strong>Ask on Discord</strong>
                      <span className="tn__muted tn__small">Post your address in #node.</span>
                      <span className="tn__row">
                        <button type="button" className="tn__btn" onClick={() => void openExternal(DISCORD_URL)}>
                          Open Discord
                        </button>
                        {funding.address && <CopyText value={funding.address} label="Copy address" />}
                      </span>
                    </div>
                  </div>
                )}
                {funding.faucetMsg && <p className="vw__note">{funding.faucetMsg}</p>}
                <p className="vw__note">One grant per wallet. This page moves on by itself when the BOING arrives.</p>
              </>
            )}
          </>
        )}

        {step === "register" && (
          <>
            <h2 className="vw__title">Register your node</h2>
            <p className="vw__lead">
              This locks the {registration.bond} BOING bond and adds your node to the validator set at the next epoch.
            </p>
            {!node.synced && <p className="tn__warn tn__small">Available once your node is synced.</p>}
            {!registration.registrationOpen && <p className="tn__warn tn__small">Registration isn't open on this network yet.</p>}
            {registration.error && <p className="tn__error">{registration.error}</p>}
            <div className="vw__actions">
              <button
                type="button"
                className="tn__btn tn__btn--primary tn__btn--wide"
                disabled={!node.synced || !funding.enough || !registration.registrationOpen || registration.busy}
                onClick={() => (registration.walletUnlocked ? void registration.register() : onOpenWallet())}
              >
                {registration.busy ? "Registering…" : registration.walletUnlocked ? "Register my node" : "Unlock wallet to register"}
              </button>
            </div>
            {registration.fee && <p className="vw__note">Network fee about {registration.fee}.</p>}
          </>
        )}
      </div>

      <p className="vw__foot">
        <button type="button" className="tn__link" onClick={onAdvanced}>
          Running a node on a server, or want the full dashboard? Skip setup
        </button>
      </p>
    </div>
  );
}
