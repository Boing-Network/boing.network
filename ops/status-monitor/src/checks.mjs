/**
 * What the status monitor checks on every tick.
 *
 * Kinds:
 *   rpc    – JSON-RPC `boing_health` (HTTP status + `ok` + chain id). The check with id "rpc" is
 *            the primary one: the chain and faucet checks read through it.
 *   chain  – chain head from the primary RPC; reports when a new block was last seen. Blocks are
 *            only produced when there are transactions, so a quiet chain is not an outage.
 *   faucet – the faucet account still holds enough BOING to pay out a claim (read through the RPC).
 *   tcp    – a TCP connection to a P2P port opens (the bootnode).
 *   http   – a GET returns 2xx/3xx.
 *
 * @typedef {"rpc"|"chain"|"faucet"|"tcp"|"http"} CheckKind
 * @typedef {{ id: string, name: string, group: string, description: string, link?: string,
 *             kind: CheckKind, target?: string, core?: boolean }} CheckDef
 */

export const GROUPS = ["Boing Testnet", "Websites", "boing.finance"];

/** @type {CheckDef[]} */
export const CHECKS = [
  {
    id: "rpc",
    name: "Public RPC",
    group: "Boing Testnet",
    description: "testnet-rpc.boing.network answers JSON-RPC for chain 6913",
    link: "https://testnet-rpc.boing.network/",
    kind: "rpc",
    target: "https://testnet-rpc.boing.network/",
    core: true,
  },
  {
    id: "blocks",
    name: "Chain head",
    group: "Boing Testnet",
    description: "Latest block height. Blocks are produced only when there are transactions",
    link: "https://boing.observer",
    kind: "chain",
    core: true,
  },
  {
    id: "bootnode",
    name: "Bootnode",
    group: "Boing Testnet",
    description: "bootnode.boing.network accepts P2P connections on port 4001",
    kind: "tcp",
    target: "bootnode.boing.network:4001",
  },
  {
    id: "faucet",
    name: "Faucet",
    group: "Boing Testnet",
    description: "The faucet account can pay out a 20 BOING claim",
    link: "https://boing.network/faucet",
    kind: "faucet",
  },
  {
    id: "boing-network",
    name: "boing.network",
    group: "Websites",
    description: "Project website, faucet page and node downloads",
    link: "https://boing.network",
    kind: "http",
    target: "https://boing.network/",
  },
  {
    id: "docs",
    name: "Docs",
    group: "Websites",
    description: "docs.boing.network",
    link: "https://docs.boing.network",
    kind: "http",
    target: "https://docs.boing.network/",
  },
  {
    id: "explorer",
    name: "Explorer",
    group: "Websites",
    description: "boing.observer for blocks, accounts and DEX discovery",
    link: "https://boing.observer",
    kind: "http",
    target: "https://boing.observer/",
  },
  {
    id: "wallet",
    name: "Boing Express",
    group: "Websites",
    description: "boing.express wallet site",
    link: "https://boing.express",
    kind: "http",
    target: "https://boing.express/",
  },
  {
    id: "finance-app",
    name: "boing.finance app",
    group: "boing.finance",
    description: "Swap, pools, staking and vesting app",
    link: "https://boing.finance",
    kind: "http",
    target: "https://boing.finance/",
  },
  {
    id: "finance-rpc",
    name: "boing.finance RPC proxy",
    group: "boing.finance",
    description: "The app's own path to the testnet (balances, staking, swaps)",
    kind: "rpc",
    target: "https://boing.finance/api/boing-rpc",
  },
  {
    id: "finance-api",
    name: "boing.finance API",
    group: "boing.finance",
    description: "Aggregator, analytics and points API",
    kind: "http",
    target: "https://boing-api-prod.nico-chikuji.workers.dev/api/aggregator/bridge-config",
  },
  {
    id: "dex-directory",
    name: "Native DEX directory",
    group: "boing.finance",
    description: "Pool and token directory behind the Pools page",
    kind: "http",
    target: "https://boing-native-dex-indexer.nico-chikuji.workers.dev/v1/directory/pools?limit=1",
  },
];
