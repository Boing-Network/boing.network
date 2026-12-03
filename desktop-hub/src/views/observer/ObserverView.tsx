import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { explainBoingRpcError, type Block } from "@boing-network/boing-sdk";
import { useChain } from "../../lib/chain";
import { classifySearch, normHex } from "../../lib/format";
import { ObserverOverview } from "./ObserverOverview";
import { BlockPage } from "./BlockPage";
import { TxPage } from "./TxPage";
import { AccountPage } from "./AccountPage";
import "./observer.css";

export type ObserverRoute =
  | { kind: "overview" }
  | { kind: "block"; height: number }
  | { kind: "blockHash"; hash: string }
  | { kind: "tx"; id: string }
  | { kind: "account"; address: string };

export type ObserverNavigate = (route: ObserverRoute) => void;

function sameRoute(a: ObserverRoute, b: ObserverRoute): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

type Props = {
  /** Route requested from elsewhere in the Hub (e.g. Wallet history → a transaction). */
  externalRoute?: ObserverRoute | null;
};

/** Built-in block explorer: overview, search, block, transaction and account screens. */
export function ObserverView({ externalRoute }: Props): React.ReactElement {
  const { client, networkError } = useChain();
  const [history, setHistory] = useState<ObserverRoute[]>([{ kind: "overview" }]);
  const route = history[history.length - 1];
  const [query, setQuery] = useState("");
  const [searchError, setSearchError] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);

  const navigate = useCallback<ObserverNavigate>((next) => {
    setSearchError(null);
    setHistory((prev) => (sameRoute(prev[prev.length - 1], next) ? prev : [...prev, next]));
  }, []);

  const back = useCallback(() => {
    setHistory((prev) => (prev.length > 1 ? prev.slice(0, -1) : prev));
  }, []);

  useEffect(() => {
    if (externalRoute) navigate(externalRoute);
  }, [externalRoute, navigate]);

  useEffect(() => {
    scrollRef.current?.scrollTo({ top: 0 });
  }, [route]);

  const onSearch = useCallback(
    async (e: FormEvent) => {
      e.preventDefault();
      const target = classifySearch(query);
      setSearchError(null);
      if (target.kind === "invalid") {
        setSearchError(target.reason);
        return;
      }
      if (target.kind === "block") {
        navigate({ kind: "block", height: target.height });
        return;
      }
      setSearching(true);
      try {
        if (target.kind === "name") {
          const record = await client.resolveName(target.name);
          if (!record) {
            setSearchError(`No account is registered as ${target.name}.`);
            return;
          }
          navigate({ kind: "account", address: normHex(record.target || record.owner) });
          return;
        }
        // 32-byte hex: a transaction id, a block hash, or an account.
        const receipt = await client.getTransactionReceipt(target.hex).catch(() => null);
        if (receipt) {
          navigate({ kind: "tx", id: target.hex });
          return;
        }
        const block: Block | null = await client.getBlockByHash(target.hex, false, false).catch(() => null);
        if (block) {
          navigate({ kind: "block", height: block.header.height });
          return;
        }
        navigate({ kind: "account", address: target.hex });
      } catch (err) {
        setSearchError(explainBoingRpcError(err));
      } finally {
        setSearching(false);
      }
    },
    [client, navigate, query],
  );

  let page: ReactNode;
  switch (route.kind) {
    case "overview":
      page = <ObserverOverview navigate={navigate} />;
      break;
    case "block":
      page = <BlockPage key={`h${route.height}`} height={route.height} navigate={navigate} />;
      break;
    case "blockHash":
      page = <BlockPage key={route.hash} hash={route.hash} navigate={navigate} />;
      break;
    case "tx":
      page = <TxPage key={route.id} txId={route.id} navigate={navigate} />;
      break;
    case "account":
      page = <AccountPage key={route.address} address={route.address} navigate={navigate} />;
      break;
  }

  return (
    <div className="observer" ref={scrollRef}>
      <header className="observer__bar">
        <div className="observer__nav">
          <button
            type="button"
            className="observer__btn"
            onClick={back}
            disabled={history.length <= 1}
            aria-label="Back"
            title="Back"
          >
            ←
          </button>
          <button
            type="button"
            className="observer__btn"
            onClick={() => navigate({ kind: "overview" })}
            disabled={route.kind === "overview"}
          >
            Overview
          </button>
        </div>
        <form className="observer__search" onSubmit={(e) => void onSearch(e)} role="search">
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Block height, transaction id, account or name.boing"
            aria-label="Search the chain"
            spellCheck={false}
            autoComplete="off"
          />
          <button type="submit" className="observer__btn observer__btn--primary" disabled={searching}>
            {searching ? "Searching…" : "Search"}
          </button>
        </form>
      </header>
      {searchError && (
        <p className="observer__error" role="alert">
          {searchError}
        </p>
      )}
      {networkError && route.kind === "overview" && (
        <p className="observer__error" role="alert">
          Can't reach the network: {networkError}
        </p>
      )}
      {page}
    </div>
  );
}
