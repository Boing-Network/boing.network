-- Move the node listings to testnet-v0.1.30 (security fixes; same consensus rules as v0.1.28, which is
-- still the minimum before block 177,700). Same command flags as v0.1.29.
-- SHA-256 values checked against the release's SHA256SUMS and the GitHub asset digests (2026-12-10).
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.
--
-- Generated with: node scripts/network-listings-release-sql.mjs testnet-v0.1.30
INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.30/release-windows-x86_64.zip',
  'boing-node-windows-x86_64.exe --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '1396f72254d34426e47213dceaf183a28558091127b09e559559eb41e4a53d73',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-linux',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.30/release-linux-x86_64.zip',
  'boing-node-linux-x86_64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '44680b641433b3280dd45385119f8577d1a0bb650aea5e89e4560e0edbf4b5e3',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-macos',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.30/release-macos-aarch64.zip',
  'boing-node-macos-aarch64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  'cc9013e134930fad598c2adf8adf88e7331af1fb2a31177b58d9cf8c32cd9387',
  datetime('now')
);
