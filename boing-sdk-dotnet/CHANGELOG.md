# Changelog — BoingNetwork.Sdk (C#)

## [0.1.0] — 2026-12-03

First release.

- `BoingKey`: Ed25519 keys (public key = address), Boing Express–compatible message signing and sign-in verification.
- Transaction encoding and chain-bound signing (v2, priority-tip and gas-limit domains) for transfers, contract calls, calls with value, atomic batches (up to 16) and template deploys; tx ids. Tested against the Rust golden vectors.
- `BoingRpcClient`: account, simulate, duplicate-safe submit, receipts, contract storage, `.boing` names, and `CallAsync` for any method.
- `BoingSender`: ordered sends from one key (simulation first, mempool limits, stale-nonce resync, `OnSigned` crash-recovery hook) and `DeployTemplateAsync`.
- Templates: fungible v4, multi-token, soulbound items, NFT v4 (pinned bytecode, same as the TypeScript SDK and CLI).
- `ReferenceItems` / `ReferenceToken`: calldata, storage keys and balance reads.
