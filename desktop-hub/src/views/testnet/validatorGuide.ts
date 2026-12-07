/**
 * Validator setup commands, mirrored from the website's operator guide
 * (website/src/pages/testnet/operators/validator.astro and website/src/config/testnet.ts).
 * Keep the release tag, bootnodes and consensus env in sync with those files and with the Hub's
 * built-in node runner (src-tauri/src/node_runner.rs: NODE_RELEASE, BOOTNODES, NODE_ENV).
 */
export const NODE_RELEASE = "testnet-v0.1.26";
export const NODE_RELEASE_URL = `https://github.com/Boing-Network/boing.network/releases/tag/${NODE_RELEASE}`;
/**
 * Official bootnodes (keep in sync with website/src/config/testnet.ts). Since 2026-12-06 a dedicated
 * bootnode at bootnode.boing.network; the old Fly address /ip4/169.155.48.188/tcp/4001 is dead.
 */
export const BOOTNODES: string[] = ["/dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA"];
/** True while no public bootnode is published. */
export const PEER_JOIN_PAUSED = BOOTNODES.length === 0;
export const PUBLIC_RPC = "https://testnet-rpc.boing.network/";
export const DISCORD_URL = "https://discord.gg/K3w9nbUw4N";
export const GUIDE_URL = "https://boing.network/testnet/operators/validator";
export const OPERATOR_MANUAL_URL = "https://boing.network/pdfs/BOING-NODE-OPERATOR-MANUAL.pdf";

const boot = BOOTNODES.length > 0 ? BOOTNODES.join(",") : "<bootnode-multiaddr>";

export const GUIDE = {
  getBinary: `curl -sSLO https://github.com/Boing-Network/boing.network/releases/download/${NODE_RELEASE}/release-linux-x86_64.zip
unzip release-linux-x86_64.zip && mv boing-node-linux-x86_64 boing-node && mv boing-linux-x86_64 boing && chmod +x boing-node boing`,
  getDocker: `git clone https://github.com/Boing-Network/boing.network && cd boing.network
docker build -t boing-node .`,
  syncBinary: `export BOING_VALIDATOR_SET=open BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
./boing-node --chain-id 6913 \\
  --data-dir ./boing-data \\
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \\
  --bootnodes ${boot} \\
  --rpc-port 8545`,
  syncDocker: `docker run -d --name boing-node --restart unless-stopped \\
  -p 4001:4001 -p 127.0.0.1:8545:8545 \\
  -v boing-data:/data \\
  -e BOING_CHAIN_ID=6913 -e BOING_VALIDATOR_SET=open -e BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400 \\
  -e BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640 \\
  -e BOING_BOOTNODES=${boot} \\
  boing-node`,
  runValidator: `# validator.env  (chmod 600; never commit or share)
BOING_CHAIN_ID=6913
BOING_VALIDATOR_SET=open
BOING_OPEN_VALIDATOR_ACTIVATION_HEIGHT=400
BOING_NAME_REGISTRY_ACTIVATION_HEIGHT=640
BOING_VALIDATOR_KEY=<32-byte node key hex>

set -a; . ./validator.env; set +a
./boing-node --validator --data-dir ./boing-data \\
  --p2p-listen /ip4/0.0.0.0/tcp/4001 \\
  --bootnodes ${boot} \\
  --rpc-port 8545`,
  monitor: `curl -fsS http://127.0.0.1:8545/live
curl -s -X POST http://127.0.0.1:8545 -H 'content-type: application/json' \\
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'`,
};
