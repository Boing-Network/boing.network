-- Prefix the node command templates served by /api/networks with BOING_CHAIN_ID=6913.
--
-- Why: the testnet preset (genesis allocations, historical fee rules, anchor validator) only activates
-- from the BOING_CHAIN_ID environment variable; there is no --chain-id flag. Without it a fresh node
-- connects to the bootnode but stays at height 0 ("does not chain to our tip"). Verified 2026-12-06 with
-- release testnet-v0.1.24: with the variable set it syncs with matching hashes and state roots.
-- Also runs the binary from the current folder (.\ / ./), which PowerShell and POSIX shells need.
-- Windows template is PowerShell; Linux/macOS are POSIX shells.
--
-- Apply to the live boing-network-db on our own server (the local SQLite copy), not to cloud D1.
-- Take a backup first. Safe to run more than once.

UPDATE network_listings
SET node_command_template = '$env:BOING_CHAIN_ID=''6913''; .\' || node_command_template,
    updated_at = datetime('now')
WHERE node_command_template LIKE 'boing-node-windows-x86_64.exe %';

UPDATE network_listings
SET node_command_template = 'BOING_CHAIN_ID=6913 ./' || node_command_template,
    updated_at = datetime('now')
WHERE node_command_template LIKE 'boing-node-linux-x86_64 %'
   OR node_command_template LIKE 'boing-node-macos-aarch64 %';
