-- Put the official bootnode back into the node command templates served by /api/networks
-- (shown to people starting a community node). Since 2026-12-06 the bootnode is the dedicated
-- non-validator node at bootnode.boing.network. Follows 2026-12-05-network-listings-drop-dead-bootnode.sql.
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.

-- 1. Drop the dead Fly address if any row still carries it.
UPDATE network_listings
SET node_command_template = replace(node_command_template, ' --bootnodes /ip4/169.155.48.188/tcp/4001', ''),
    updated_at = datetime('now')
WHERE node_command_template LIKE '%169.155.48.188%';

-- 2. Add the new bootnode right after --p2p-listen where no --bootnodes flag is present.
UPDATE network_listings
SET node_command_template = replace(
      node_command_template,
      ' --p2p-listen /ip4/0.0.0.0/tcp/4001 ',
      ' --p2p-listen /ip4/0.0.0.0/tcp/4001 --bootnodes /dns4/bootnode.boing.network/tcp/4001/p2p/12D3KooWNNdoidbKtwXe2aJDfB2eTAzZVsHJnSnas2YbisH5XKTA '
    ),
    updated_at = datetime('now')
WHERE node_command_template NOT LIKE '%--bootnodes%'
  AND node_command_template LIKE '% --p2p-listen /ip4/0.0.0.0/tcp/4001 %';
