import { useEffect, useState } from "react";
import { boingOpenRegistrationOpen, getBoingValidators, type BoingValidatorsReport } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { formatBoingAt, shortHex } from "../../lib/format";
import { ROLE_LABELS } from "../../lib/portal";
import type { WalletAccount } from "../../lib/wallet";
import type { PortalState, TestnetTab } from "./TestnetView";
import { TIER_LABELS, type PassportProfile } from "../../lib/passport";

export function OverviewPanel({
  account,
  portal,
  passport,
  onTab,
  onOpenWallet,
}: {
  account: WalletAccount | null;
  portal: PortalState;
  passport: PassportProfile | null;
  onTab: (t: TestnetTab) => void;
  onOpenWallet: () => void;
}): React.ReactElement {
  const { client, networkInfo, networkError } = useChain();
  const [validators, setValidators] = useState<BoingValidatorsReport | null>(null);
  const [balance, setBalance] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    getBoingValidators(client)
      .then((r) => !cancelled && setValidators(r))
      .catch(() => !cancelled && setValidators(null));
    return () => {
      cancelled = true;
    };
  }, [client]);

  useEffect(() => {
    if (!account) return;
    let cancelled = false;
    client
      .getAccount(account.address)
      .then((a) => !cancelled && setBalance(a.balance))
      .catch(() => !cancelled && setBalance(null));
    return () => {
      cancelled = true;
    };
  }, [client, account]);

  const head = networkInfo?.head_height ?? Number.MAX_SAFE_INTEGER;
  const active = validators?.validators.filter((v) => v.in_set).length;
  const reg = portal.account;

  return (
    <div>
      <section className="tn__section">
        <h3 className="tn__h3">Network</h3>
        {networkError && <p className="tn__error">{networkError}</p>}
        <div className="tn__grid">
          <Stat label="Block height" value={networkInfo ? networkInfo.head_height.toLocaleString() : "…"} />
          <Stat
            label="Validators in the set"
            value={validators ? `${active} of ${validators.validator_count}` : "…"}
          />
          <Stat
            label="Validator registration"
            value={validators ? (boingOpenRegistrationOpen(validators) ? "Open" : "Closed") : "…"}
          />
          <Stat label="Block time" value={networkInfo ? `~${networkInfo.target_block_time_secs ?? "?"} s` : "…"} />
        </div>
      </section>

      <section className="tn__section">
        <h3 className="tn__h3">Your account</h3>
        {!account ? (
          <div className="tn__card">
            <p className="tn__muted">Set up the Hub wallet to get testnet BOING and register for the testnet.</p>
            <div>
              <button type="button" className="tn__btn tn__btn--primary" onClick={onOpenWallet}>
                Open Wallet
              </button>
            </div>
          </div>
        ) : (
          <div className="tn__card">
            <div className="tn__row">
              <strong>{account.label}</strong>
              <span className="tn__mono tn__muted">{shortHex(account.address)}</span>
              <span className="tn__spacer" />
              <span>{balance != null ? `${formatBoingAt(balance, networkInfo, head)} BOING` : "…"}</span>
            </div>
            <div className="tn__row">
              {portal.loading && !reg ? (
                <span className="tn__muted">Checking registration…</span>
              ) : reg?.registered ? (
                <>
                  <span className="tn__badge tn__badge--ok">Registered</span>
                  {reg.tracks.map((t) => {
                    const tier = passport?.tracks.find((x) => x.track === t)?.tier;
                    return (
                      <span key={t} className="tn__badge">
                        {ROLE_LABELS[t] ?? t}
                        {tier && tier !== "none" ? ` · ${TIER_LABELS[tier]}` : ""}
                      </span>
                    );
                  })}
                </>
              ) : reg ? (
                <span className="tn__badge tn__badge--warn">Not registered yet</span>
              ) : null}
            </div>
            {portal.error && <p className="tn__error">{portal.error}</p>}
            <div className="tn__row">
              <button type="button" className="tn__btn" onClick={() => onTab("faucet")}>
                Get testnet BOING
              </button>
              {reg?.registered && (
                <button type="button" className="tn__btn" onClick={() => onTab("quests")}>
                  Quests
                </button>
              )}
              <button type="button" className="tn__btn tn__btn--primary" onClick={() => onTab("profile")}>
                {reg?.registered ? "Edit profile" : "Register"}
              </button>
            </div>
          </div>
        )}
      </section>

      <section className="tn__section">
        <h3 className="tn__h3">How the testnet works</h3>
        <ol className="tn__steps tn__muted">
          <li>Get free testnet BOING from the faucet. It has no value and the testnet may be reset.</li>
          <li>Register as a community user, validator or developer. You can join more than one track later.</li>
          <li>
            Use the network: send, swap and add liquidity in Wallet and Finance, run a validator, or deploy a dApp. Your
            activity earns Passport badges and tiers.
          </li>
        </ol>
      </section>
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="tn__stat">
      <div className="tn__stat-label">{label}</div>
      <div className="tn__stat-value">{value}</div>
    </div>
  );
}
