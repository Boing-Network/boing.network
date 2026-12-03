import { useCallback, useState } from "react";
import { explainBoingRpcError, type AccountState } from "@boing-network/boing-sdk";
import { useIsActive, usePolling } from "../../lib/activity";
import { useChain } from "../../lib/chain";
import { formatBoingAt } from "../../lib/format";
import { walletApi, walletErrorText, type WalletStatus } from "../../lib/wallet";
import { useWallet } from "../../lib/walletContext";
import type { ObserverRoute } from "../observer/ObserverView";
import { CopyButton } from "../observer/common";
import { SendPanel, type SendAsset } from "./SendPanel";
import { TokensPanel } from "./TokensPanel";
import { loadTokenHoldings } from "../../lib/tokens";
import { useAsync } from "../../hooks/useAsync";
import { ReceivePanel } from "./ReceivePanel";
import { HistoryPanel } from "./HistoryPanel";
import { WalletSettings } from "./WalletSettings";

const BALANCE_POLL_MS = 15_000;

type Tab = "send" | "tokens" | "receive" | "history" | "settings";

type Props = {
  status: WalletStatus;
  onStatus: (s: WalletStatus) => void;
  onLock: () => void;
  onRemoved: () => void;
  onOpenInObserver: (route: ObserverRoute) => void;
};

export function WalletDashboard({ status, onStatus, onLock, onRemoved, onOpenInObserver }: Props): React.ReactElement {
  const { client, networkInfo } = useChain();
  const { account: selectedAccount, selectAccount: select } = useWallet();
  const account = selectedAccount ?? status.accounts[0];
  const [tab, setTab] = useState<Tab>("send");
  const [state, setState] = useState<AccountState | null>(null);
  const [balanceError, setBalanceError] = useState<string | null>(null);
  const [accountError, setAccountError] = useState<string | null>(null);
  const [historyNonce, setHistoryNonce] = useState(0);
  const [tokensNonce, setTokensNonce] = useState(0);
  const [sendAsset, setSendAsset] = useState<SendAsset>("native");
  const address = account?.address;
  const tokens = useAsync(
    async () => ({ address, list: address ? await loadTokenHoldings(client, address) : [] }),
    [client, address, tokensNonce],
  );
  // Ignore a result left over from the previously selected account.
  const tokenList = tokens.data?.address === address ? tokens.data.list : undefined;

  const selectAccount = (index: number) => {
    select(index);
    setState(null);
    setSendAsset("native");
  };

  const loadBalance = useCallback(async () => {
    if (!account) return;
    try {
      setState(await client.getAccount(account.address));
      setBalanceError(null);
    } catch (e) {
      setBalanceError(explainBoingRpcError(e));
    }
  }, [client, account]);

  const active = useIsActive();
  const pollBalance = useCallback(() => void loadBalance(), [loadBalance]);
  usePolling(pollBalance, BALANCE_POLL_MS, active);

  if (!account) return <div className="wallet">No accounts.</div>;

  const head = networkInfo?.head_height ?? Number.MAX_SAFE_INTEGER;
  const fmt = (raw?: string, pre?: string) => pre ?? (raw != null ? formatBoingAt(raw, networkInfo, head) : "…");

  return (
    <div className="wallet">
      <header className="wallet__bar">
        <div className="wallet__account-picker">
          <select
            value={account.index}
            onChange={(e) => {
              const v = e.target.value;
              if (v === "add") {
                setAccountError(null);
                walletApi
                  .addAccount("")
                  .then((s) => {
                    onStatus(s);
                    selectAccount(s.accounts[s.accounts.length - 1].index);
                  })
                  .catch((err: unknown) => setAccountError(walletErrorText(err)));
              } else {
                selectAccount(Number(v));
              }
            }}
            aria-label="Account"
          >
            {status.accounts.map((a) => (
              <option key={a.index} value={a.index}>
                {a.label}
              </option>
            ))}
            {status.kind === "phrase" && <option value="add">+ Add account</option>}
          </select>
          <span className="wallet__mono wallet__address" title={account.address}>
            {account.address}
          </span>
          <CopyButton value={account.address} label="Copy address" />
        </div>
        <button type="button" className="wallet__btn" onClick={onLock}>
          Lock
        </button>
      </header>
      {accountError && <p className="wallet__error">{accountError}</p>}

      <section className="wallet__balance">
        <div>
          <div className="wallet__balance-label">Balance</div>
          <div className="wallet__balance-value">
            {state ? fmt(state.balance, state.balance_boing) : "…"} <span>BOING</span>
          </div>
          {state && state.stake !== "0" && (
            <div className="wallet__muted">Staked: {fmt(state.stake, state.stake_boing)} BOING</div>
          )}
          {balanceError && <div className="wallet__error">{balanceError}</div>}
        </div>
        <div className="wallet__balance-side">
          <div className="wallet__muted">{networkInfo?.chain_name ?? "Boing"}</div>
          <button
            type="button"
            className="wallet__link"
            onClick={() => onOpenInObserver({ kind: "account", address: account.address })}
          >
            View in Observer
          </button>
        </div>
      </section>

      <nav className="wallet__tabs" role="tablist">
        {(["send", "tokens", "receive", "history", "settings"] as Tab[]).map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            aria-selected={tab === t}
            className={`wallet__tab ${tab === t ? "active" : ""}`}
            onClick={() => setTab(t)}
          >
            {t[0].toUpperCase() + t.slice(1)}
          </button>
        ))}
      </nav>

      <div className="wallet__panel">
        {tab === "send" && (
          <SendPanel
            key={`${account.index}-${sendAsset}`}
            account={account}
            accountState={state}
            tokens={(tokenList ?? []).filter((t) => t.balance > 0n)}
            initialAsset={sendAsset}
            onSent={() => {
              void loadBalance();
              setHistoryNonce((n) => n + 1);
              setTokensNonce((n) => n + 1);
            }}
            onOpenInObserver={onOpenInObserver}
          />
        )}
        {tab === "tokens" && (
          <TokensPanel
            tokens={tokenList}
            loading={tokens.loading}
            error={tokens.error}
            onReload={() => setTokensNonce((n) => n + 1)}
            onSend={(id) => {
              setSendAsset(id);
              setTab("send");
            }}
            onOpenInObserver={onOpenInObserver}
          />
        )}
        {tab === "receive" && <ReceivePanel address={account.address} />}
        {tab === "history" && (
          <HistoryPanel
            key={`${account.index}-${historyNonce}`}
            address={account.address}
            onOpenInObserver={onOpenInObserver}
          />
        )}
        {tab === "settings" && (
          <WalletSettings status={status} account={account} onStatus={onStatus} onRemoved={onRemoved} />
        )}
      </div>
    </div>
  );
}
