/**
 * What the status monitor checks. Every entry is probed from Cloudflare's edge on each cron tick,
 * so the monitor keeps reporting when our own server (validator, RPC, websites) is down.
 *
 * Kinds:
 *   rpc    – JSON-RPC `boing_health` on the public endpoint (HTTP status + `ok` + chain id).
 *   chain  – chain head from the `rpc` check; reports when the last new block was seen. Blocks are
 *            only produced when there are transactions, so a quiet chain is not an outage.
 *   faucet – the faucet account still holds enough BOING to pay out a claim (read through the RPC).
 *   tcp    – a TCP connection to a P2P port opens (the bootnode).
 *   http   – a GET returns 2xx/3xx.
 */
export type CheckKind = "rpc" | "chain" | "faucet" | "tcp" | "http";

export interface CheckDef {
  id: string;
  name: string;
  group: string;
  description: string;
  /** Link shown on the status page. */
  link?: string;
  kind: CheckKind;
  /** http/rpc: URL to probe. tcp: host:port. */
  target?: string;
  /** If true, an outage here makes the overall status a "major outage". */
  core?: boolean;
}

export const GROUPS = ["Boing Testnet", "Websites", "boing.finance"] as const;

export const CHECKS: CheckDef[] = [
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
