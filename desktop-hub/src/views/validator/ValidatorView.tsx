import { useEffect, useMemo, useRef, useState } from "react";
import {
  boingOpenRegistrationOpen,
  buildValidatorDeregisterTransaction,
  buildValidatorRegisterTransaction,
  buildValidatorUnjailTransaction,
  bytesToHex,
  explainBoingRpcError,
  fetchSigningChainId,
  formatNativeAmount,
  hexToAccountId,
  hexToBytes,
  senderHexFromSecretKey,
  signValidatorRegistration,
  validateHex32,
  type AccountState,
  type BoingValidatorInfo,
  type TransactionInput,
} from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { useWallet } from "../../lib/walletContext";
import { CopyText } from "../testnet/CodeBlock";
import { NodeDashboard } from "./NodeDashboard";
import { useHubNode, type HubNode } from "./useHubNode";
import { useNodeActions } from "./NodeParts";
import { SetupWizard } from "./SetupWizard";
import { nodeApi } from "../../lib/node";
import { useValidatorsReport } from "../testnet/useValidatorsReport";
import "../testnet/testnet.css";
import "./validator.css";
import { openExternal } from "../../lib/openExternal";
import { shortHex } from "../../lib/format";
import { previewFirstStep, runSteps, walletErrorText, type TxStep } from "../../lib/wallet";
import { DISCORD_URL } from "../testnet/validatorGuide";

/** Faucet payout per claim; one claim per address every 24 hours (FaucetPanel, boing_faucetRequest). */
const FAUCET_AMOUNT = 20n * 10n ** 18n;
const SETUP_SKIPPED_KEY = "boing-hub-validator-setup-skipped";

/** Rough fee headroom on top of the bond (about 1 BOING per transaction on testnet). */
const FEE_HEADROOM = 2n * 10n ** 18n;

function amount(raw: string | bigint | undefined, decimals: number): string {
  if (raw == null) return "0";
  return formatNativeAmount(raw, decimals, { maxFractionDigits: 4 });
}

function statusBadge(v: BoingValidatorInfo): React.ReactElement {
  const cls = v.status === "active" ? "tn__badge tn__badge--ok" : v.status === "jailed" ? "tn__badge tn__badge--warn" : "tn__badge";
  return <span className={cls}>{v.status}</span>;
}

/** Short, plain text for a failed validator grant. */
function grantErrorText(e: unknown): string {
  const reason = (e as { data?: { reason?: unknown } } | null)?.data?.reason;
  const code = (e as { code?: unknown } | null)?.code;
  switch (reason) {
    case "faucet_grant_used":
      return "This wallet already got its one-time grant.";
    case "faucet_grant_not_needed":
      return "This wallet already has enough BOING.";
    case "faucet_grant_ip_limit":
      return "Your network already got a grant this week.";
    case "faucet_grant_daily_budget":
      return "Today's grants are used up. Try again tomorrow.";
  }
  if (code === -32601) return "Grants aren't available on this network yet.";
  return explainBoingRpcError(e);
}

function parseNodeKey(input: string): Uint8Array | null {
  const s = input.trim().replace(/^0x/i, "");
  if (!/^[0-9a-fA-F]{64}$/.test(s)) return null;
  return hexToBytes(`0x${s}`);
}

function selfAccessList(ownerHex: string) {
  const id = hexToAccountId(validateHex32(ownerHex));
  return { read: [id], write: [id] };
}

function buildClaimUnbondTransaction(nonce: bigint, ownerHex: string): TransactionInput {
  return {
    nonce,
    sender: hexToAccountId(validateHex32(ownerHex)),
    payload: { kind: "claimUnbond" },
    accessList: selfAccessList(ownerHex),
  };
}

/**
 * The user's own validator: run the node from the Hub, follow its dashboard, register it and manage it
 * (unjail, deregister, claim). Public validator info and the leaderboard stay in Testnet → Validators.
 */
export function ValidatorView({
  onOpenWallet,
  onOpenTestnet,
}: {
  onOpenWallet: () => void;
  /** Open a Testnet tab (faucet, profile, validators). */
  onOpenTestnet: (tab: "faucet" | "profile" | "validators") => void;
}): React.ReactElement {
  const { client, networkInfo } = useChain();
  const { status, account: selected } = useWallet();
  const account = status?.exists ? selected : null;
  const unlocked = Boolean(status?.unlocked);
  const decimals = networkInfo?.native_currency?.decimals ?? 18;
  const { report, reload, reloadKey } = useValidatorsReport();
  const node: HubNode = useHubNode(report);
  const nodeActions = useNodeActions(node);
  const [setupSkipped, setSetupSkipped] = useState(() => localStorage.getItem(SETUP_SKIPPED_KEY) === "1");
  const skipSetup = (skip: boolean) => {
    if (skip) localStorage.setItem(SETUP_SKIPPED_KEY, "1");
    else localStorage.removeItem(SETUP_SKIPPED_KEY);
    setSetupSkipped(skip);
  };
  const hubNodeId = node.info?.nodeId ?? null;
  const [acct, setAcct] = useState<AccountState | null>(null);
  // Keep the dashboard and its charts current while the app is open.
  useEffect(() => {
    const t = window.setInterval(reload, 30_000);
    return () => window.clearInterval(t);
  }, [reload]);

  useEffect(() => {
    let cancelled = false;
    if (account) {
      client
        .getAccount(account.address)
        .then((a) => !cancelled && setAcct(a))
        .catch(() => !cancelled && setAcct(null));
    }
    return () => {
      cancelled = true;
    };
  }, [client, account, reloadKey]);

  const mine = useMemo(() => {
    if (!report || !account) return [];
    const me = account.address.toLowerCase();
    return report.validators.filter((v) => v.owner?.toLowerCase() === me);
  }, [report, account]);

  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [confirmLeave, setConfirmLeave] = useState<string | null>(null);

  const run = async (label: string, steps: TxStep[], success: string) => {
    if (!account) return;
    if (!unlocked) {
      onOpenWallet();
      return;
    }
    setBusy(label);
    setError(null);
    setDone(null);
    try {
      await runSteps(client, account, steps);
      setDone(success);
      reload();
    } catch (e) {
      setError(walletErrorText(e));
    } finally {
      setBusy(null);
    }
  };

  const unjail = (v: BoingValidatorInfo) =>
    void run(
      "Unjailing…",
      [{ label: "Unjail", build: (nonce) => buildValidatorUnjailTransaction({ nonce, ownerHex: account!.address, nodeIdHex: v.id }) }],
      "Unjail submitted. Your validator rejoins the set at the next epoch.",
    );

  const deregister = (v: BoingValidatorInfo) => {
    setConfirmLeave(null);
    void run(
      "Leaving the set…",
      [{ label: "Deregister", build: (nonce) => buildValidatorDeregisterTransaction({ nonce, ownerHex: account!.address, nodeIdHex: v.id }) }],
      `Deregistration submitted. The bond unlocks ${report?.open?.deregister_delay ?? 100} blocks after you leave the set, then claim it here.`,
    );
  };

  const claim = () =>
    void run(
      "Claiming…",
      [{ label: "Claim unbond", build: (nonce) => buildClaimUnbondTransaction(nonce, account!.address) }],
      "Claim submitted. The unbonded BOING is back in your balance.",
    );

  // Registration form. By default it registers this Hub's own node with the key the Hub keeps for it;
  // "another node" is for a node on a server, with a pasted key.
  const [keySource, setKeySource] = useState<"hub" | "manual">("hub");
  const useHubKey = keySource === "hub" && hubNodeId != null;
  const [nodeKey, setNodeKey] = useState("");
  const [generated, setGenerated] = useState(false);
  const [nodeId, setNodeId] = useState<string | null>(null);
  const [fee, setFee] = useState<string | null>(null);
  const keyBytes = parseNodeKey(nodeKey);
  const registerRef = useRef<HTMLDetailsElement>(null);
  const fundRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let cancelled = false;
    setNodeId(null);
    if (!keyBytes) return;
    senderHexFromSecretKey(keyBytes)
      .then((id) => !cancelled && setNodeId(id))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [nodeKey]);

  const generateKey = () => {
    const bytes = crypto.getRandomValues(new Uint8Array(32));
    setNodeKey(bytesToHex(bytes));
    setGenerated(true);
  };

  const bond = report?.open ? BigInt(report.open.bond) : 100n * 10n ** 18n;
  const balance = acct ? BigInt(acct.balance) : null;
  const enough = balance != null && balance >= bond + FEE_HEADROOM;
  const registrationOpen = report ? boingOpenRegistrationOpen(report) : false;
  const regNodeId = useHubKey ? hubNodeId : nodeId;
  const nodeTaken = regNodeId ? report?.validators.some((v) => v.id.toLowerCase() === regNodeId.toLowerCase()) : false;
  const haveKey = useHubKey || keyBytes != null;

  const registerSteps = async (): Promise<TxStep[]> => {
    const key = useHubKey ? parseNodeKey(await nodeApi.revealKey()) : keyBytes;
    if (!account || !key) throw new Error("Enter a valid node key.");
    const chainId = await fetchSigningChainId(client);
    const { nodeIdHex, nodeSignature } = await signValidatorRegistration(account.address, key, { chainId });
    key.fill(0);
    return [
      {
        label: "Register validator",
        build: (nonce) => buildValidatorRegisterTransaction({ nonce, ownerHex: account.address, nodeIdHex, nodeSignature }),
      },
    ];
  };

  useEffect(() => {
    let cancelled = false;
    setFee(null);
    if (!account || !haveKey || !enough) return;
    registerSteps()
      .then((steps) => previewFirstStep(client, account.address, steps))
      .then((f) => !cancelled && setFee(f))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [nodeKey, useHubKey, account, enough, client]);

  const register = async () => {
    if (!account || !haveKey) return;
    if (!unlocked) {
      onOpenWallet();
      return;
    }
    setBusy("Registering…");
    setError(null);
    setDone(null);
    try {
      const steps = await registerSteps();
      await runSteps(client, account, steps);
      setDone(
        `Validator ${shortHex(regNodeId ?? "")} registered with a ${amount(bond, decimals)} BOING bond. It joins the set at the next epoch, so keep the node online.`,
      );
      setNodeKey("");
      setGenerated(false);
      reload();
    } catch (e) {
      setError(walletErrorText(e));
    } finally {
      setBusy(null);
    }
  };

  const [faucetBusy, setFaucetBusy] = useState(false);
  const [faucetMsg, setFaucetMsg] = useState<string | null>(null);
  const claimFaucet = async () => {
    if (!account) return;
    setFaucetBusy(true);
    setFaucetMsg(null);
    try {
      const r = await client.faucetRequest(account.address);
      setFaucetMsg(`${r.message || `Sent ${r.amount} BOING.`} It arrives with the next block.`);
      window.setTimeout(reload, 4000);
    } catch (e) {
      setFaucetMsg(explainBoingRpcError(e));
    } finally {
      setFaucetBusy(false);
    }
  };
  // One-time validator grant from the faucet (boing_faucetValidatorGrant): tops the wallet up to the bond
  // plus fees in one go. The daily faucet and Discord stay as fallbacks if it's unavailable or used.
  const [grantBusy, setGrantBusy] = useState(false);
  const [grantMsg, setGrantMsg] = useState<string | null>(null);
  const [grantFailed, setGrantFailed] = useState(false);
  const requestGrant = async () => {
    if (!account) return;
    setGrantBusy(true);
    setGrantMsg(null);
    setGrantFailed(false);
    try {
      await client.faucetValidatorGrant(account.address);
      setGrantMsg("On its way. It arrives with the next block, in a few seconds.");
      window.setTimeout(reload, 4000);
      window.setTimeout(reload, 10000);
    } catch (e) {
      setGrantFailed(true);
      setGrantMsg(grantErrorText(e));
    } finally {
      setGrantBusy(false);
    }
  };
  const shortfall = balance != null && !enough ? bond + FEE_HEADROOM - balance : null;
  const faucetDays = shortfall != null ? Number((shortfall + FAUCET_AMOUNT - 1n) / FAUCET_AMOUNT) : 0;

  const height = report?.height ?? 0;
  const pending = acct?.pending_unbond ? BigInt(acct.pending_unbond) : 0n;
  const unlockAt = acct?.unbond_unlock_height ?? null;

  const registered = mine.length > 0;
  const canRunHere = node.desktop && node.info?.supported !== false;
  const wizard = canRunHere && node.info != null && !registered && !setupSkipped;
  const needed = bond + FEE_HEADROOM;

  if (wizard) {
    return (
      <div className="tn">
        <header className="tn__header">
          <div>
            <h1 className="tn__title">Set up your validator</h1>
            <p className="tn__muted">Run a Boing testnet validator on this computer in five steps.</p>
          </div>
        </header>
        <SetupWizard
          node={node}
          actions={nodeActions}
          hasWallet={account != null}
          onOpenWallet={onOpenWallet}
          onAdvanced={() => skipSetup(true)}
          funding={{
            needed: amount(needed, decimals),
            balance: balance == null ? null : amount(balance, acct?.decimals ?? decimals),
            pct: balance == null ? 0 : Math.min(100, Number((balance * 100n) / needed)),
            enough,
            faucetDays,
            address: account?.address ?? null,
            claimFaucet,
            faucetBusy,
            faucetMsg,
            requestGrant,
            grantBusy,
            grantMsg,
            grantFailed,
          }}
          registration={{
            bond: amount(bond, decimals),
            fee,
            walletUnlocked: unlocked,
            registrationOpen: report == null || registrationOpen,
            busy: busy === "Registering…",
            error,
            register: () => {
              setKeySource("hub");
              return register();
            },
          }}
        />
      </div>
    );
  }

  return (
    <div className="tn">
      <header className="tn__header">
        <div>
          <h1 className="tn__title">Validator</h1>
          <p className="tn__muted">
            Your node and validator. The public leaderboard is in{" "}
            <button type="button" className="tn__link" onClick={() => onOpenTestnet("validators")}>
              Testnet → Validators
            </button>
            .
          </p>
        </div>
      </header>
      <div className="tn__panel">
      {busy && <p className="tn__muted">{busy}</p>}
      {done && (
        <div className="tn__success" role="status">
          {done}
        </div>
      )}
      {error && <p className="tn__error">{error}</p>}

      {!node.desktop ? (
        <p className="tn__muted">Running a node from the Hub needs the desktop app. You can register a node that runs on a server below.</p>
      ) : node.info?.supported === false ? (
        <div className="vd__callout">
          The Hub can't run a node on this computer (it supports Windows, Apple silicon Macs and Linux on x86-64). You can run one
          on a server and register it below.{" "}
          <button type="button" className="tn__link" onClick={() => onOpenTestnet("validators")}>
            Server steps
          </button>
        </div>
      ) : (
        <>
          <NodeDashboard node={node} actions={nodeActions} report={report} />
          {setupSkipped && !registered && (
            <p className="tn__small" style={{ marginTop: 8 }}>
              <button type="button" className="tn__link" onClick={() => skipSetup(false)}>
                Back to guided setup
              </button>
            </p>
          )}
        </>
      )}

      {/* Your validators */}
      {account && (
        <div className="tn__section">
          <h4 className="tn__h4">Your validators</h4>
          {mine.length === 0 && pending === 0n && (
            <p className="tn__muted">{account.label} doesn't own a validator yet. Register one below.</p>
          )}
          {mine.map((v) => {
            const canUnjail = v.status === "jailed" && v.jailed_until != null && height >= v.jailed_until;
            return (
              <div key={v.id} className="tn__card" style={{ marginBottom: 10 }}>
                <div className="tn__row">
                  <strong className="tn__mono">{shortHex(v.id, 10, 8)}</strong>
                  {statusBadge(v)}
                  {v.in_set && <span className="tn__badge tn__badge--ok">in set</span>}
                </div>
                <dl className="tn__details">
                  <dt>Bond</dt>
                  <dd>{amount(v.bond, decimals)} BOING</dd>
                  <dt>Uptime</dt>
                  <dd>
                    {v.uptime_pct.toFixed(1)}% ({v.missed_proposals} missed of {v.scheduled_proposals})
                  </dd>
                  {v.status === "jailed" && v.jailed_until != null && (
                    <>
                      <dt>Jailed until</dt>
                      <dd>
                        block {v.jailed_until.toLocaleString()}
                        {height < v.jailed_until && ` (${(v.jailed_until - height).toLocaleString()} blocks left)`}
                      </dd>
                    </>
                  )}
                  <dt>Times jailed</dt>
                  <dd>{v.jail_count}</dd>
                </dl>
                <div className="tn__actions">
                  {v.status === "jailed" && (
                    <button type="button" className="tn__btn tn__btn--primary" disabled={!canUnjail || !!busy} onClick={() => unjail(v)}>
                      {canUnjail ? "Unjail" : "Unjail after the cooldown"}
                    </button>
                  )}
                  {v.status !== "exiting" &&
                    (confirmLeave === v.id ? (
                      <>
                        <span className="tn__warn">Leave the set? The bond unlocks after {report?.open?.deregister_delay ?? 100} blocks.</span>
                        <button type="button" className="tn__btn" disabled={!!busy} onClick={() => deregister(v)}>
                          Yes, deregister
                        </button>
                        <button type="button" className="tn__link" onClick={() => setConfirmLeave(null)}>
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button type="button" className="tn__btn" disabled={!!busy} onClick={() => setConfirmLeave(v.id)}>
                        Deregister
                      </button>
                    ))}
                </div>
              </div>
            );
          })}
          {pending > 0n && (
            <div className="tn__card">
              <div className="tn__row">
                <span>Unbonding</span>
                <strong>{amount(pending, acct?.decimals ?? decimals)} BOING</strong>
                {unlockAt != null && height < unlockAt && (
                  <span className="tn__muted">claimable at block {unlockAt.toLocaleString()}</span>
                )}
              </div>
              <div className="tn__actions">
                <button
                  type="button"
                  className="tn__btn tn__btn--primary"
                  disabled={!!busy || (unlockAt != null && height < unlockAt)}
                  onClick={claim}
                >
                  Claim unbonded BOING
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Register */}
      <details className="tn__section vd__register" ref={registerRef} open={!registered}>
        <summary className="tn__h4">{registered ? "Register another node" : "Register a node"}</summary>
        {!account ? (
          <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet}>
            Set up a wallet first
          </button>
        ) : (
          <div className="tn__card">
            <p className="tn__muted tn__small">
              Your Hub account <strong>{account.label}</strong> is the owner: it pays and holds the bond and signs
              deregister, unjail and claim. The node key is separate: it only signs blocks and the proof that you own
              the node.
            </p>
            {report && !registrationOpen && (
              <p className="tn__warn">Open registration isn't active on this network yet.</p>
            )}
            {hubNodeId && (
              <div className="vd__choices vd__choices--tight" role="radiogroup" aria-label="Which node">
                <label className={`vd__choice${keySource === "hub" ? " vd__choice--recommended" : ""}`}>
                  <span className="tn__row">
                    <input type="radio" name="vd-key-source" checked={keySource === "hub"} onChange={() => setKeySource("hub")} />
                    <strong>The node running in this Hub</strong>
                  </span>
                  <span className="tn__muted tn__small">
                    Node id <span className="tn__mono">{shortHex(hubNodeId, 10, 8)}</span>. The Hub signs with its stored
                    key; nothing to copy.
                  </span>
                </label>
                <label className={`vd__choice${keySource === "manual" ? " vd__choice--recommended" : ""}`}>
                  <span className="tn__row">
                    <input type="radio" name="vd-key-source" checked={keySource === "manual"} onChange={() => setKeySource("manual")} />
                    <strong>Another node (on a server)</strong>
                  </span>
                  <span className="tn__muted tn__small">Paste or generate the key that node runs with.</span>
                </label>
              </div>
            )}
            {useHubKey && !node.synced && (
              <p className="tn__warn tn__small">
                {node.info?.running
                  ? "Your node is still catching up. If you register now it can't take its turns yet, misses them and may get jailed. Waiting until it shows synced is safer."
                  : "Your node isn't running. Start it above and let it sync before you register, or it will miss its turns and may get jailed."}
              </p>
            )}
            {!useHubKey && (
              <>
                <label className="tn__field">
                  <span>Node key (BOING_VALIDATOR_KEY, 32-byte hex)</span>
                  <input
                    type={generated ? "text" : "password"}
                    className="tn__mono"
                    value={nodeKey}
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(e) => {
                      setNodeKey(e.target.value);
                      setGenerated(false);
                    }}
                    placeholder="Paste the key your node runs with, or generate one"
                  />
                </label>
                <div className="tn__row">
                  <button type="button" className="tn__link" onClick={generateKey}>
                    Generate a new node key
                  </button>
                  {generated && <CopyText value={nodeKey} label="Copy key" />}
                </div>
                {generated && (
                  <p className="tn__warn tn__small">
                    Save this key in your node's validator.env (only you should be able to read it) before registering.
                    The Hub doesn't keep it, and your node needs it to sign blocks.
                  </p>
                )}
                {nodeKey && !keyBytes && <p className="tn__error">The node key must be 64 hex characters.</p>}
                {nodeId && (
                  <div className="tn__row">
                    <span>Node id</span>
                    <span className="tn__mono tn__small">{nodeId}</span>
                  </div>
                )}
              </>
            )}
            {nodeTaken && <p className="tn__warn tn__small">This node is already registered.</p>}
            <div className="tn__row">
              <span>Bond</span>
              <strong>{amount(bond, decimals)} BOING</strong>
              <span className="tn__muted">
                balance {balance == null ? "…" : `${amount(balance, acct?.decimals ?? decimals)} BOING`}
              </span>
            </div>
            {shortfall != null && (
              <div className="vd__callout" ref={fundRef}>
                <strong>Fund your wallet</strong>
                <p className="tn__small" style={{ margin: "4px 0 8px" }}>
                  You need {amount(shortfall, decimals)} more testnet BOING (the {amount(bond, decimals)} BOING bond plus
                  about {amount(FEE_HEADROOM, decimals)} for fees). Testnet BOING is free and has no value.
                </p>
                <div className="tn__row" style={{ marginBottom: 8 }}>
                  <button type="button" className="tn__btn tn__btn--primary" disabled={grantBusy} onClick={() => void requestGrant()}>
                    {grantBusy ? "Requesting…" : `Get ${amount(bond + FEE_HEADROOM, decimals)} BOING (one-time grant)`}
                  </button>
                  {grantMsg && <span className={grantFailed ? "tn__warn tn__small" : "tn__muted tn__small"}>{grantMsg}</span>}
                </div>
                {grantFailed && (
                  <ol className="vd__fund">
                    <li>
                      <strong>Faucet:</strong> 20 BOING per address once a day
                      {faucetDays > 1 ? `, so about ${faucetDays} days on its own` : ""}.{" "}
                      <button type="button" className="tn__btn" disabled={faucetBusy} onClick={() => void claimFaucet()}>
                        {faucetBusy ? "Requesting…" : "Claim 20 BOING now"}
                      </button>
                    </li>
                    <li>
                      Or ask in #node on{" "}
                      <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
                        Discord
                      </button>{" "}
                      with your address: <span className="tn__mono">{shortHex(account.address, 8, 6)}</span>{" "}
                      <CopyText value={account.address} label="Copy address" />
                    </li>
                  </ol>
                )}
                {faucetMsg && <p className="tn__muted tn__small">{faucetMsg}</p>}
                <p className="tn__muted tn__small">
                  {node.info?.running ? "Your node keeps syncing meanwhile. " : ""}The balance here updates by itself.
                </p>
              </div>
            )}
            {fee && <p className="tn__muted tn__small">Network fee about {fee}.</p>}
            <div className="tn__actions">
              <button
                type="button"
                className="tn__btn tn__btn--primary"
                disabled={!haveKey || !enough || !!nodeTaken || !!busy || (report != null && !registrationOpen)}
                onClick={() => void register()}
              >
                {unlocked ? "Sign and register" : "Unlock wallet to register"}
              </button>
            </div>
          </div>
        )}
        {account && (
          <p className="tn__muted tn__small" style={{ marginTop: 8 }}>
            To show on the operator leaderboard, add the Node operator role to your{" "}
            <button type="button" className="tn__link" onClick={() => onOpenTestnet("profile")}>
              testnet profile
            </button>
            .
          </p>
        )}
      </details>

      </div>
    </div>
  );
}
