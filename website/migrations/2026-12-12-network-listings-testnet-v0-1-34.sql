-- Move the node listings to testnet-v0.1.34 (anchor rotation at block 225,000, required upgrade).
-- SHA-256 values checked against the release's SHA256SUMS (2026-12-12).
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.
--
-- Generated with: node scripts/network-listings-release-sql.mjs testnet-v0.1.34

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.34/release-windows-x86_64.zip',
  'boing-node-windows-x86_64.exe --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  'f7b294ee9f7e58a5cbbf09ea3c5bf3802b0b6978d1049fdfdaf9d56884ad3458',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-linux',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.34/release-linux-x86_64.zip',
  'boing-node-linux-x86_64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  'dabe6e53b7aa0355286ac9a4c1fa6c834f9da0846758e28ceb794b0515073d52',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-macos',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.34/release-macos-aarch64.zip',
  'boing-node-macos-aarch64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  'ca2b3b00472784d45458b2022b3e3fd8905b4ee58fab4ce9e9fc6eeb2321f834',
  datetime('now')
);
