import { useEffect, useState, type FormEvent } from "react";
import { useChain } from "../../lib/chain";
import { shortHex } from "../../lib/format";
import { openExternal } from "../../lib/openExternal";
import { listDapps, portalErrorText, registerDapp, type CommunityDapp } from "../../lib/portal";
import type { WalletAccount } from "../../lib/wallet";
import type { ObserverRoute } from "../observer/ObserverView";
import { CodeBlock, CopyText } from "./CodeBlock";
import type { PortalState } from "./TestnetView";

const SDK_PACKAGE = "@boing-network/boing-sdk@^0.7.0";
const DOCS = "https://github.com/Boing-Network/boing.network/blob/main/docs";

const RESOURCES: { label: string; hint: string; url: string }[] = [
  { label: "Quickstart", hint: "CLI, SDK and local dev", url: "https://boing.network/developers/quickstart" },
  { label: "RPC API", hint: "Every JSON-RPC method", url: `${DOCS}/RPC-API-SPEC.md` },
  { label: "Signed transaction encoding", hint: "Bincode layout and signing", url: `${DOCS}/BOING-SIGNED-TRANSACTION-ENCODING.md` },
  { label: "Canonical deploy artifacts", hint: "Pinned token bytecode for deploys", url: `${DOCS}/BOING-CANONICAL-DEPLOY-ARTIFACTS.md` },
  { label: "Reference token", hint: "Standard token contract layout", url: `${DOCS}/BOING-REFERENCE-TOKEN.md` },
  { label: "Reference NFT", hint: "Standard NFT contract layout", url: `${DOCS}/BOING-REFERENCE-NFT.md` },
  { label: "Linked NFT and token registry", hint: "On-chain NFT and token pairs", url: `${DOCS}/BOING-LINKED-NFT-TOKEN.md` },
  { label: "Builder attestation registry", hint: "On-chain builder signal", url: `${DOCS}/BOING-BUILDER-ATTESTATION.md` },
  { label: "Dependent projects handoff", hint: "DEX routing and wallet handoff", url: `${DOCS}/HANDOFF-DEPENDENT-PROJECTS.md` },
];

function snippet(rpcUrl: string): string {
  return `import { createClient } from "@boing-network/boing-sdk";

const client = createClient("${rpcUrl}");
const info = await client.getNetworkInfo();
console.log(info.chain_name, info.head_height);`;
}

export function DevelopersPanel({
  account,
  unlocked,
  portal,
  onOpenWallet,
  onOpenProfile,
  onOpenFaucet,
  onOpenInObserver,
}: {
  account: WalletAccount | null;
  unlocked: boolean;
  portal: PortalState;
  onOpenWallet: () => void;
  onOpenProfile: () => void;
  onOpenFaucet: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
}): React.ReactElement {
  const { client, rpcUrl, networkInfo } = useChain();
  const [dapps, setDapps] = useState<CommunityDapp[] | null>(null);
  const [dappsError, setDappsError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setDappsError(null);
    listDapps()
      .then((d) => !cancelled && setDapps(d))
      .catch((e: unknown) => !cancelled && setDappsError(portalErrorText(e)));
    return () => {
      cancelled = true;
    };
  }, [reloadKey]);

  const reg = portal.account?.registered === true ? portal.account : null;
  const isDeveloper = reg?.role === "developer";
  const myDapps = reg?.dapps ?? [];

  const [contract, setContract] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [codeCheck, setCodeCheck] = useState<"checking" | "contract" | "no-code" | null>(null);
  const contractValid = /^0x[0-9a-fA-F]{64}$/.test(contract.trim());

  useEffect(() => {
    setCodeCheck(null);
    if (!contractValid) return;
    let cancelled = false;
    setCodeCheck("checking");
    client
      .getContractCode(contract.trim())
      .then((c) => !cancelled && setCodeCheck(c ? "contract" : "no-code"))
      .catch(() => !cancelled && setCodeCheck(null));
    return () => {
      cancelled = true;
    };
  }, [client, contract, contractValid]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!account || !contractValid) return;
    if (!unlocked) {
      onOpenWallet();
      return;
    }
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const r = await registerDapp(account, contract, name);
      setDone(r.updated ? "dApp updated." : "dApp registered. It now shows in the community list.");
      setContract("");
      setName("");
      portal.reload();
      setReloadKey((k) => k + 1);
    } catch (err) {
      setError(portalErrorText(err));
    } finally {
      setBusy(false);
    }
  };

  const chainId = networkInfo?.chain_id;

  return (
    <div>
      <h3 className="tn__h3">Developers</h3>
      <p className="tn__muted" style={{ marginBottom: 16 }}>
        Build and deploy on the testnet with the Boing SDK, then register your contract so it shows in the community
        dApp list.
      </p>

      <div className="tn__section">
        <h4 className="tn__h4">Connect</h4>
        <div className="tn__card">
          <dl className="tn__details">
            <dt>RPC</dt>
            <dd>
              <span className="tn__mono">{rpcUrl}</span> <CopyText value={rpcUrl} />
            </dd>
            <dt>Chain id</dt>
            <dd>{chainId != null ? `${chainId} (0x${chainId.toString(16)})` : "…"}</dd>
            <dt>SDK</dt>
            <dd>
              <span className="tn__mono">{SDK_PACKAGE}</span>
            </dd>
            <dt>Gas</dt>
            <dd>
              <button type="button" className="tn__link" onClick={onOpenFaucet}>
                Get testnet BOING from the faucet
              </button>
            </dd>
          </dl>
          <CodeBlock code={`npm install ${SDK_PACKAGE}`} />
          <CodeBlock code={snippet(rpcUrl)} />
        </div>
      </div>

      <div className="tn__section">
        <h4 className="tn__h4">Your dApps</h4>
        {!account ? (
          <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet}>
            Set up a wallet first
          </button>
        ) : (
          <div className="tn__card">
            {myDapps.length > 0 && (
              <table className="tn__table" style={{ marginBottom: 12 }}>
                <thead>
                  <tr>
                    <th>Name</th>
                    <th>Contract</th>
                    <th>Registered</th>
                  </tr>
                </thead>
                <tbody>
                  {myDapps.map((d) => (
                    <tr key={d.contract_hex}>
                      <td>{d.name ?? "Untitled"}</td>
                      <td>
                        <button
                          type="button"
                          className="tn__link tn__mono"
                          onClick={() => onOpenInObserver({ kind: "account", address: d.contract_hex })}
                        >
                          {shortHex(d.contract_hex)}
                        </button>
                      </td>
                      <td>{new Date(d.registered_at).toLocaleDateString()}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {!isDeveloper ? (
              <p className="tn__muted">
                {reg ? "Your testnet profile's role isn't Developer." : "You don't have a testnet profile yet."} The
                portal only registers dApps for developer accounts.{" "}
                <button type="button" className="tn__link" onClick={onOpenProfile}>
                  {reg ? "Switch your role to Developer" : "Register as a developer"}
                </button>
              </p>
            ) : (
              <form onSubmit={(e) => void submit(e)}>
                <label className="tn__field">
                  <span>Contract address</span>
                  <input
                    className="tn__mono"
                    value={contract}
                    spellCheck={false}
                    placeholder="0x… (32-byte contract id)"
                    onChange={(e) => setContract(e.target.value)}
                  />
                </label>
                {contract && !contractValid && <p className="tn__error">Enter a 0x-prefixed 32-byte hex address.</p>}
                {codeCheck === "no-code" && (
                  <p className="tn__warn">No contract code at this address yet. Deploy it first, or check the address.</p>
                )}
                {codeCheck === "contract" && <p className="tn__muted tn__small">Contract found on chain.</p>}
                <label className="tn__field">
                  <span>Name (optional)</span>
                  <input value={name} maxLength={128} onChange={(e) => setName(e.target.value)} placeholder="My dApp" />
                </label>
                <div className="tn__actions">
                  <button type="submit" className="tn__btn tn__btn--primary" disabled={!contractValid || busy}>
                    {busy ? "Registering…" : unlocked ? "Sign and register" : "Unlock wallet to register"}
                  </button>
                </div>
              </form>
            )}
            {done && (
              <div className="tn__success" role="status" style={{ marginTop: 12 }}>
                {done}
              </div>
            )}
            {error && <p className="tn__error">{error}</p>}
          </div>
        )}
      </div>

      <div className="tn__section">
        <h4 className="tn__h4">Community dApps</h4>
        {dappsError && <p className="tn__error">{dappsError}</p>}
        {dapps && dapps.length === 0 && <p className="tn__muted">No dApps registered yet. Be the first.</p>}
        {dapps && dapps.length > 0 && (
          <table className="tn__table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Contract</th>
                <th>Owner</th>
                <th>Registered</th>
              </tr>
            </thead>
            <tbody>
              {dapps.map((d) => (
                <tr key={d.contract_hex}>
                  <td>{d.name ?? "Untitled"}</td>
                  <td>
                    <button
                      type="button"
                      className="tn__link tn__mono"
                      onClick={() => onOpenInObserver({ kind: "account", address: d.contract_hex })}
                    >
                      {shortHex(d.contract_hex)}
                    </button>
                  </td>
                  <td className="tn__mono">{d.owner_account_hex ? shortHex(d.owner_account_hex) : "—"}</td>
                  <td>{new Date(d.registered_at).toLocaleDateString()}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      <div className="tn__section">
        <h4 className="tn__h4">Resources</h4>
        <div className="tn__grid">
          {RESOURCES.map((r) => (
            <button key={r.url} type="button" className="tn__card tn__resource" onClick={() => void openExternal(r.url)}>
              <strong>{r.label}</strong>
              <span className="tn__muted tn__small">{r.hint}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

