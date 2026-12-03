import { useCallback, useEffect, useMemo, useState } from "react";
import {
  boingOpenRegistrationOpen,
  buildValidatorDeregisterTransaction,
  buildValidatorRegisterTransaction,
  buildValidatorUnjailTransaction,
  bytesToHex,
  explainBoingRpcError,
  fetchSigningChainId,
  formatNativeAmount,
  getBoingValidators,
  hexToAccountId,
  hexToBytes,
  senderHexFromSecretKey,
  signValidatorRegistration,
  validateHex32,
  type AccountState,
  type BoingValidatorInfo,
  type BoingValidatorsReport,
  type TransactionInput,
} from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { openExternal } from "../../lib/openExternal";
import { shortHex } from "../../lib/format";
import { previewFirstStep, runSteps, walletErrorText, type TxStep, type WalletAccount } from "../../lib/wallet";
import type { PortalState } from "./TestnetView";
import { BOOTNODES, DISCORD_URL, GUIDE, GUIDE_URL, NODE_RELEASE, NODE_RELEASE_URL, OPERATOR_MANUAL_URL } from "./validatorGuide";

/** Rough fee headroom on top of the bond (about 1 BOING per transaction on testnet). */
const FEE_HEADROOM = 2n * 10n ** 18n;

function CodeBlock({ code }: { code: string }): React.ReactElement {
  const [copied, setCopied] = useState(false);
  return (
    <pre className="tn__code">
      <button
        type="button"
        className="tn__btn tn__copy"
        onClick={() =>
          void navigator.clipboard
            .writeText(code)
            .then(() => {
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            })
            .catch(() => {})
        }
      >
        {copied ? "Copied" : "Copy"}
      </button>
      {code}
    </pre>
  );
}

function amount(raw: string | bigint | undefined, decimals: number): string {
  if (raw == null) return "0";
  return formatNativeAmount(raw, decimals, { maxFractionDigits: 4 });
}

function statusBadge(v: BoingValidatorInfo): React.ReactElement {
  const cls = v.status === "active" ? "tn__badge tn__badge--ok" : v.status === "jailed" ? "tn__badge tn__badge--warn" : "tn__badge";
  return <span className={cls}>{v.status}</span>;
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

export function ValidatorsPanel({
  account,
  unlocked,
  portal,
  onOpenWallet,
  onOpenProfile,
  onOpenFaucet,
}: {
  account: WalletAccount | null;
  unlocked: boolean;
  portal: PortalState;
  onOpenWallet: () => void;
  onOpenProfile: () => void;
  onOpenFaucet: () => void;
}): React.ReactElement {
  const { client, networkInfo } = useChain();
  const decimals = networkInfo?.native_currency?.decimals ?? 18;
  const [report, setReport] = useState<BoingValidatorsReport | null>(null);
  const [reportError, setReportError] = useState<string | null>(null);
  const [acct, setAcct] = useState<AccountState | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const reload = useCallback(() => setReloadKey((k) => k + 1), []);

  useEffect(() => {
    let cancelled = false;
    setReportError(null);
    getBoingValidators(client)
      .then((r) => !cancelled && setReport(r))
      .catch((e: unknown) => !cancelled && setReportError(explainBoingRpcError(e)));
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

  // Registration form
  const [nodeKey, setNodeKey] = useState("");
  const [generated, setGenerated] = useState(false);
  const [nodeId, setNodeId] = useState<string | null>(null);
  const [fee, setFee] = useState<string | null>(null);
  const keyBytes = parseNodeKey(nodeKey);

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
    // keyBytes is derived from nodeKey
    // eslint-disable-next-line react-hooks/exhaustive-deps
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
  const nodeTaken = nodeId ? report?.validators.some((v) => v.id.toLowerCase() === nodeId.toLowerCase()) : false;

  const registerSteps = async (): Promise<TxStep[]> => {
    if (!account || !keyBytes) throw new Error("Enter a valid node key.");
    const chainId = await fetchSigningChainId(client);
    const { nodeIdHex, nodeSignature } = await signValidatorRegistration(account.address, keyBytes, { chainId });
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
    if (!account || !keyBytes || !enough) return;
    registerSteps()
      .then((steps) => previewFirstStep(client, account.address, steps))
      .then((f) => !cancelled && setFee(f))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nodeKey, account, enough, client]);

  const register = async () => {
    if (!account || !keyBytes) return;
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
        `Validator ${shortHex(nodeId ?? "")} registered with a ${amount(bond, decimals)} BOING bond. It joins the set at the next epoch, so keep the node online.`,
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

  const height = report?.height ?? 0;
  const pending = acct?.pending_unbond ? BigInt(acct.pending_unbond) : 0n;
  const unlockAt = acct?.unbond_unlock_height ?? null;
  const operatorRegistered = portal.account?.registered === true && (portal.account.role === "node_operator" || portal.account.tracks.includes("node_operator"));

  return (
    <div>
      <h3 className="tn__h3">Validators</h3>
      <p className="tn__muted" style={{ marginBottom: 16 }}>
        Anyone can validate the testnet: run a synced node, then register it here with a{" "}
        {amount(bond, decimals)} BOING bond from your Hub wallet. You join the set at the next epoch (every{" "}
        {report?.open?.epoch_len ?? 100} blocks). Missing more than 10% of your proposals jails you; the bond is kept
        and you can unjail after {report?.open?.jail_cooldown ?? 500} blocks.
      </p>

      {busy && <p className="tn__muted">{busy}</p>}
      {done && (
        <div className="tn__success" role="status">
          {done}
        </div>
      )}
      {error && <p className="tn__error">{error}</p>}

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
      <div className="tn__section">
        <h4 className="tn__h4">Register a validator</h4>
        {!account ? (
          <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet}>
            Set up a wallet first
          </button>
        ) : (
          <div className="tn__card">
            <p className="tn__muted tn__small">
              Your Hub account <strong>{account.label}</strong> is the owner: it pays and holds the bond and signs
              deregister, unjail and claim. The node key is separate; it only signs blocks and the proof below. It
              stays in memory and is cleared after registering.
            </p>
            {report && !registrationOpen && (
              <p className="tn__warn">Open registration isn't active on this network yet.</p>
            )}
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
              {generated && <CopyInline value={nodeKey} />}
            </div>
            {generated && (
              <p className="tn__warn tn__small">
                Save this key in a file only you can read (validator.env below) before registering. The Hub doesn't
                keep it, and your node needs it to sign blocks.
              </p>
            )}
            {nodeKey && !keyBytes && <p className="tn__error">The node key must be 64 hex characters.</p>}
            {nodeId && (
              <div className="tn__row">
                <span>Node id</span>
                <span className="tn__mono tn__small">{nodeId}</span>
                {nodeTaken && <span className="tn__badge tn__badge--warn">already registered</span>}
              </div>
            )}
            <div className="tn__row">
              <span>Bond</span>
              <strong>{amount(bond, decimals)} BOING</strong>
              <span className="tn__muted">
                balance {balance == null ? "…" : `${amount(balance, acct?.decimals ?? decimals)} BOING`}
              </span>
            </div>
            {balance != null && !enough && (
              <p className="tn__warn">
                You need the bond plus about 2 BOING for fees.{" "}
                <button type="button" className="tn__link" onClick={onOpenFaucet}>
                  Use the faucet
                </button>{" "}
                or ask for a top-up on{" "}
                <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
                  Discord
                </button>
                .
              </p>
            )}
            {fee && <p className="tn__muted tn__small">Network fee about {fee}.</p>}
            <div className="tn__actions">
              <button
                type="button"
                className="tn__btn tn__btn--primary"
                disabled={!keyBytes || !enough || !!nodeTaken || !!busy || (report != null && !registrationOpen)}
                onClick={() => void register()}
              >
                {unlocked ? "Sign and register" : "Unlock wallet to register"}
              </button>
            </div>
          </div>
        )}
        {account && !operatorRegistered && (
          <p className="tn__muted tn__small" style={{ marginTop: 8 }}>
            Also add the Node operator role and your node's multiaddr to your{" "}
            <button type="button" className="tn__link" onClick={onOpenProfile}>
              testnet profile
            </button>{" "}
            so your node shows on the operator leaderboard.
          </p>
        )}
      </div>

      {/* Network set */}
      <div className="tn__section">
        <div className="tn__row">
          <h4 className="tn__h4">Validator set</h4>
          <span className="tn__spacer" />
          <button type="button" className="tn__link" onClick={reload}>
            Refresh
          </button>
        </div>
        {reportError && <p className="tn__error">{reportError}</p>}
        {report && (
          <>
            <p className="tn__muted tn__small">
              {report.validators.filter((v) => v.in_set).length} in the set, quorum {report.quorum}, height{" "}
              {report.height.toLocaleString()}
              {report.open?.next_epoch_height != null && `, next epoch at ${report.open.next_epoch_height.toLocaleString()}`}.
            </p>
            <table className="tn__table">
              <thead>
                <tr>
                  <th>Node</th>
                  <th>Kind</th>
                  <th>Status</th>
                  <th className="tn__num">Uptime</th>
                  <th className="tn__num">Missed</th>
                  <th className="tn__num">Bond</th>
                </tr>
              </thead>
              <tbody>
                {report.validators.map((v) => {
                  const own = account && v.owner?.toLowerCase() === account.address.toLowerCase();
                  return (
                    <tr key={v.id} style={own ? { background: "rgba(80, 220, 140, 0.06)" } : undefined}>
                      <td className="tn__mono" title={v.id}>
                        {shortHex(v.id)}
                        {own && " (yours)"}
                      </td>
                      <td>{v.kind}</td>
                      <td>{statusBadge(v)}</td>
                      <td className="tn__num">{v.uptime_pct.toFixed(1)}%</td>
                      <td className="tn__num">
                        {v.missed_proposals}/{v.scheduled_proposals}
                      </td>
                      <td className="tn__num">{amount(v.bond, decimals)}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </>
        )}
      </div>

      {/* Guide */}
      <div className="tn__section">
        <h4 className="tn__h4">Run a validator node</h4>
        <ol className="tn__steps tn__muted">
          <li>
            <strong>Hardware.</strong> At least 2 vCPU, 2 GB RAM and a 10 GB SSD (4 vCPU, 4 GB and 50 GB recommended).
            Inbound TCP 4001 must be reachable; RPC 8545 can stay local.
          </li>
          <li>
            <strong>Get the node.</strong> Download{" "}
            <button type="button" className="tn__link" onClick={() => void openExternal(NODE_RELEASE_URL)}>
              {NODE_RELEASE}
            </button>{" "}
            or newer (Windows and macOS zips are on the same page), or build the Docker image.
            <CodeBlock code={GUIDE.getBinary} />
            <CodeBlock code={GUIDE.getDocker} />
          </li>
          <li>
            <strong>Sync from the bootnodes</strong> ({BOOTNODES.join(", ")}) and wait until your height matches the
            network.
            <CodeBlock code={GUIDE.syncBinary} />
            <CodeBlock code={GUIDE.syncDocker} />
          </li>
          <li>
            <strong>Run as a validator</strong> with your node key in validator.env, then register it above.
            <CodeBlock code={GUIDE.runValidator} />
          </li>
          <li>
            <strong>Monitor</strong> and keep it online. If it gets jailed, fix the node, wait out the cooldown and
            unjail above.
            <CodeBlock code={GUIDE.monitor} />
          </li>
        </ol>
        <p className="tn__muted tn__small">
          Full details in the{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(GUIDE_URL)}>
            validator guide
          </button>{" "}
          and the{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(OPERATOR_MANUAL_URL)}>
            Node Operator Manual (PDF)
          </button>
          . Questions go to the operators channel on{" "}
          <button type="button" className="tn__link" onClick={() => void openExternal(DISCORD_URL)}>
            Discord
          </button>
          .
        </p>
      </div>
    </div>
  );
}

function CopyInline({ value }: { value: string }): React.ReactElement {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="tn__link"
      onClick={() =>
        void navigator.clipboard
          .writeText(value)
          .then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1200);
          })
          .catch(() => {})
      }
    >
      {copied ? "Copied" : "Copy key"}
    </button>
  );
}
