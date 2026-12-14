-- Move the node listings to testnet-v0.1.37 (required before block 260,000; consensus v2 at 280,000; multisig and bridge at 300,000; supersedes v0.1.36).
-- SHA-256 values checked against the release's SHA256SUMS (2026-12-14).
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.
--
-- Generated with: node scripts/network-listings-release-sql.mjs testnet-v0.1.37

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.37/release-windows-x86_64.zip',
  'boing-node-windows-x86_64.exe --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  'e233aa22b50411a9c143974ca80898b3cd774afff80b2237641c34bf96cb1361',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-linux',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.37/release-linux-x86_64.zip',
  'boing-node-linux-x86_64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '2aaa40d59ffb92ff11e50226bb322df10bd83429efbbdef2559b6f91cd0a0b9f',
  datetime('now')
);

INSERT OR REPLACE INTO network_listings (id, node_download_url, node_command_template, node_binary_sha256, updated_at)
VALUES (
  'boing-devnet-macos',
  'https://github.com/Boing-Network/boing.network/releases/download/testnet-v0.1.37/release-macos-aarch64.zip',
  'boing-node-macos-aarch64 --chain-id 6913 --data-dir {dataDir} --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA --rpc-port 8545 --validator-set open --open-validator-activation-height 400 --name-registry-activation-height 640',
  '1f98bcf4514e7fa996556b08d80cfb068a85678d164afed89cadba9fc7588782',
  datetime('now')
);
