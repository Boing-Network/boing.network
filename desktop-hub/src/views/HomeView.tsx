import type { HubView } from "../config";

const CARDS: { id: HubView; title: string; description: string; operator?: boolean }[] = [
  {
    id: "observer",
    title: "Observer",
    description: "Block explorer — browse blocks, transactions, and accounts on Boing Network.",
  },
  {
    id: "express",
    title: "Wallet",
    description: "Built-in wallet — create or import accounts, send and receive BOING. Keys stay in your system keychain.",
  },
  {
    id: "finance",
    title: "Finance",
    description: "DEX & DeFi — swap, liquidity, bridge, and portfolio on Boing.",
  },
  {
    id: "network",
    title: "Testnet",
    description:
      "Public testnet portal — register, faucet, quests, validator leaderboard, and developer resources. Quest progress is participation tracking only.",
  },
  {
    id: "validator",
    title: "Validator",
    description:
      "Run a testnet validator from the Hub with one click, register it, and follow its uptime, blocks and the mainnet reward rules.",
  },
  {
    id: "qa",
    title: "QA operator",
    description:
      "Run the governance QA pool from the hub: list pending deploys, vote, and paste updated registry / pool JSON. Optional operator token when the RPC node requires it.",
    operator: true,
  },
];

type Props = { onNavigate: (view: HubView) => void; lastUsedAppId: HubView | null };

export function HomeView({ onNavigate, lastUsedAppId }: Props) {
  return (
    <div className="home-root">
      <div className="home">
        <header className="home-header">
          <div className="home-kicker">Desktop hub</div>
          <h1 className="home-title">Boing Network Hub</h1>
          <p className="home-lead">
            One place for the Boing ecosystem: explore the chain, use the same wallet as the Chrome extension, trade
            on Boing Finance, and join the public testnet — all inside this desktop app.
          </p>
        </header>

        <aside className="home-notice" aria-label="Network status">
          <p className="home-notice-title">Mainnet beta is coming</p>
          <p className="home-notice-body">
            Boing is running as a public testnet (chain 6913). Mainnet beta (chain 6914) is postponed while security
            fixes continue, and no date is set. The testnet may be reset before then. Testnet BOING and quest progress are
            participation tracking only, with no guaranteed airdrop or mainnet claim, and no TGE date is set.
          </p>
        </aside>

        <div className="home-cards">
          {CARDS.filter((c) => !c.operator).map((card, index) => renderCard(card, index))}
        </div>

        <h2 className="home-section-title">For node operators</h2>
        <div className="home-cards">
          {CARDS.filter((c) => c.operator).map((card, index) => renderCard(card, index + 4))}
        </div>
      </div>
    </div>
  );

  function renderCard(card: (typeof CARDS)[number], index: number) {
    return (
      <div
        key={card.id}
        className={`home-card ${lastUsedAppId === card.id ? "home-card-last-used" : ""}`}
        style={{ animationDelay: `${80 + index * 55}ms` }}
        role="button"
        tabIndex={0}
        onClick={() => onNavigate(card.id)}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onNavigate(card.id);
          }
        }}
      >
        <div className="home-card-head">
          <h3>{card.title}</h3>
          {lastUsedAppId === card.id && (
            <span className="home-card-badge" aria-label="Last used app">
              Last used
            </span>
          )}
        </div>
        <p>{card.description}</p>
      </div>
    );
  }
}
