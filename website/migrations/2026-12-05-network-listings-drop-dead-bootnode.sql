-- Remove the dead Fly bootnode (boing-testnet-1, /ip4/169.155.48.188/tcp/4001) from the node command
-- templates served by /api/networks (shown to people starting a community node). Peer joining is paused
-- until a new public bootnode is published; add `--bootnodes <multiaddr>` back then
-- (scripts/network-listings-release-sql.mjs with BOING_BOOTNODES set).
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.

UPDATE network_listings
SET node_command_template = replace(node_command_template, ' --bootnodes /ip4/169.155.48.188/tcp/4001', ''),
    updated_at = datetime('now')
WHERE node_command_template LIKE '%169.155.48.188%';
