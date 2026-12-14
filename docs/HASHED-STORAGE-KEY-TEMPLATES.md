# Hashed storage-key templates (December 2026)

Fixes GHSA-rc7f-6m44-f4j9, GHSA-2774-c9f3-w5xh and GHSA-93wf-cgv7-7rw6.

## The bug

The older templates store a per-account value at `account XOR MASK`. That map covers the whole 32-byte key space, so whoever picks the recipient of a transfer can make the credited slot land on any other slot of the contract:

| Template | What a crafted transfer can reach | Effect |
|---|---|---|
| Fungible v2 / v4 (and v3 after Blake3) | a victim's allowance | `transfer_from` drains the victim |
| wBOING v1 | a victim's allowance, the total supply | victim's wBOING destroyed; native BOING stranded |
| Secured token v1 / v2 | admin, pause flag | every balance frozen for good |
| LP vault v2 / v3 | pool pointer | all deposits stranded; withdrawals burn shares for nothing |
| LP share token v1 / v2 | minter | the pool can no longer mint shares |
| Multi-token / soulbound items v1 | an item's total supply or metadata word | supply and metadata corrupted |
| NFT collection v4 (`approve`), v1–v3 (`set_metadata_hash` by the holder) | the owner slot of another token id | the holder of any token creates a token the admin never minted, and can sell it |
| Interface registry v1 | another contract's interface hash and URI (via its neighbour `contract ^ d`) | explorers show attacker-chosen function names as "published by deployer" |
| Builder attestation registry v1 | any empty slot, e.g. a revoked record | forged attestations naming any builder |

Deployed bytecode cannot be changed, so existing contracts stay vulnerable. The fix is a new version of each template and a move to it.

## The new templates

Every per-account slot is `BLAKE3(pad32(tag) ‖ account …)`, with one tag per mapping. Configuration slots stay small fixed words, which no BLAKE3 output can hit in practice, and no two mappings share a tag. Selectors, calldata, return values, logs and configuration slots match the version each one replaces, so callers only need the new bytecode and, if they read storage directly, the new key helpers.

| New version | Replaces | Key helpers (Rust, `boing-execution`) | Tag |
|---|---|---|---|
| Fungible v5 | v2 / v3 / v4 (v4 semantics) | `ref_fungible_v5_balance_key`, `ref_fungible_v5_allowance_key` | `BOING_REF_FUNGIBLE_BAL_V5`, `BOING_REF_FUNGIBLE_ALW_V5` |
| wBOING v2 | wBOING v1 | fungible v5 keys | same as fungible v5 |
| Secured token v3 | secured v1 / v2 | `ref_sec_v3_balance_key`, `ref_sec_v3_deny_key`, `ref_sec_v3_cooldown_key` | `BOING_REF_SECURED_BAL_V3`, `…_DENY_V3`, `…_COOLDOWN_V3` |
| LP share token v3 | v1 / v2 | `lp_share_v3_balance_key` | `BOING_LP_SHARE_BAL_V3` |
| LP vault v4 | v2 / v3 (v3 deploy-time pairing) | `lp_vault_v4_share_key` | `BOING_LP_VAULT_SHARES_V4` |
| Multi-token v2, soulbound items v2 | v1 | `multi_token_v2_balance_storage_key` (`account ‖ item_id_word`) | `BOING_REFMT_BAL_V2` |
| NFT collection v5 | v1–v4 (v4 behaviour, same logs) | `ref_nft_v5_{owner,metadata,approved,frozen}_storage_key(token_id)`, `ref_nft_v5_operator_storage_key(owner, operator)` | `BOING_REFNFT_OWNER_V5`, `…_METADATA_V5`, `…_APPROVED_V5`, `…_FROZEN_V5`, `…_OPERATOR_V5` |
| Interface registry v2 | v1 (new CREATE2 address) | `interface_registry_v2_claimer_storage_key`, `interface_registry_v2_field_storage_key` | `BOING_IFACE_CLAIMER_V2`, `BOING_IFACE_FIELD_V2` (+ field byte) |
| Builder attestation registry v2 | v1 (new CREATE2 address) | `builder_attestation_v2_claimer_storage_key` | `BOING_ATT_CLAIMER_V2` |

Secured token v3 also changes one rule: with the transfer-unlock flag set, `transfer` is refused below the configured height and allowed from it on (the documented meaning of `SELECTOR_SET_TRANSFER_UNLOCK`). v1 / v2 keep their pinned bytecode, which applies that comparison the other way round, so do not rely on their transfer-unlock flag. v3 needs the Blake3 opcode and has not been deployable on any live chain before this change.

Fungible v5 also drops the lazy admin of v1–v4 (audit 2026-12-13, M1): the deploy's `0xFD` init sets admin = deployer and can mint the supply in the same transaction (`reference_fungible_deploy_bytecode`, SDK `boingTokenDeployBytecodeHex`). See [BOING-REFERENCE-TOKEN.md](BOING-REFERENCE-TOKEN.md#deploy-init-admin-and-supply-inside-the-deploy-v2-v4-v5).

All of them use the Blake3 opcode `0x20`, so they can be deployed only from the Blake3 activation height (public testnet **260,000**; mainnet not set yet). Deploy QA rejects them before that height.

## Rollout

1. **Now (no chain change):** stop offering the affected templates. The SDK, wallet, deploy UI and docs should point new deployments at the hashed versions from 260,000, and warn that the old ones are unsafe. Do not promote fungible v3 at 260,000: it still keys balances with XOR and is affected once Blake3 is live.
2. **Release:** ship these templates in the next node release, with SDK key helpers and bytecode exports (TypeScript twins of the helpers above) and RPC/indexer balance readers that know the new layouts. The SDK side is in `boing-sdk/src/hashedStorageTemplates.ts` (bytecode, key helpers, LP vault v4 deploy, `hashedTemplatesDeployable`), cross-checked against Rust by `tests/hashedStorageTemplates.test.ts` (vectors from `BOING_WRITE_POOL_VECTORS=1 cargo test -p boing-cli`). The SDK refuses fungible v3 deploys, and the node's token metadata and DEX discovery recognise fungible v5, secured v3 and wBOING v2.
3. **After 260,000:** deploy the new canonical wBOING, LP share token and LP vault, and switch `boing_getNetworkInfo.end_user` and the DEX directory to them.
4. **Migration:** for each live affected contract, holders move value to the new version (wBOING: `withdraw_all` then `deposit` on v2; LP vault: `withdraw` then `deposit`; fungible and secured tokens: the issuer deploys v5 / v3 and airdrops from a balance snapshot). Snapshot balances before announcing, because the old contracts can be griefed until holders leave.
