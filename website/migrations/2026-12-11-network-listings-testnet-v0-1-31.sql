-- Move the node listings to testnet-v0.1.31 (required before block 210,000, when consensus v2 activates
-- on the public testnet). Same command flags as v0.1.30.
-- SHA-256 values checked against the release's SHA256SUMS and the GitHub asset digests (2026-12-11).
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.
--
-- Generated with: node scripts/network-listings-release-sql.mjs testnet-v0.1.31
INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.31/release-windows-x86_64.zip',
  'boing-node-windows-x86_64.exe --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '0bc3ae0c3e3aff23d3d5ea9cad024f431b290fd4c9789307c7f3f06ca6bd0f04',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-linux',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.31/release-linux-x86_64.zip',
  'boing-node-linux-x86_64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '4243bb8fb7094b05754933c481954dffbe5f1d8e49d06d831c8b23bb5298cd0b',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-macos',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.31/release-macos-aarch64.zip',
  'boing-node-macos-aarch64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '6526db92d1ddb19bf0dbbe084a23a3993c8183ef65683fb85f5ef58c379ca464',
  datetime('now')
);
