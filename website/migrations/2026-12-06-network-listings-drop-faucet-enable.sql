-- Remove `--faucet-enable` from the node command templates served by /api/networks (used by the
-- desktop Hub and the join pages to start a community node).
--
-- Why: the flag only turns on boing_faucetRequest on that node's own RPC. It is not needed to sync or
-- validate (the testnet genesis already includes the faucet account), and the faucet key is a public
-- constant, so a community node with it on lets anyone spend the shared faucet account through that
-- node, outside the public gateway's per-IP limits. The official faucet stays on the hosted node.
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.

UPDATE network_listings
SET node_command_template = replace(node_command_template, ' --faucet-enable', ''),
    updated_at = datetime('now')
WHERE node_command_template LIKE '% --faucet-enable%';
