# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) as applied before **1.0.0** (minor releases may include breaking TypeScript surface changes).

## [Unreleased]

## [0.9.0] - 2027-01-01

- Added governance proposal reads and operator actions, blob access lists, dual-key registration and aggregate verification RPCs.
- Added consensus V2 report encoding and exposed finality and activation heights in network info.
- Checked all node RPC names and shared payload examples against C# and Rust.


## [0.8.0] - 2026-12-22

### Game integration

- Added fixed-price reference V5 listings, approval and purchase builders, settlement verification, inventory batching, owner page checks, finalized replay and instance detection. See the [integration guide](../docs/GAME-INTEGRATION.md).
- Added optional receipt and network context and matched batch responses by request ID.

### Changed

- **Secured token timelock needs v3** — `referenceFungibleSecuredDeployBytecode` (and the `nativeTokenSecurity` builders) now throw when `FLAG_TRANSFER_UNLOCK` / `timelock` is used with any runtime other than secured v3: the v1/v2 runtimes apply the unlock check the wrong way round. New option `securedTemplateVersion: 'v2' | 'v3'` on `SecuredWizardBuildContext` and `buildReferenceFungibleSecuredDeployMetaTx` (v3 needs Blake3 active: `hashedTemplatesDeployable`). The secured v3 runtime constants changed with the template fix (transfers allowed from the unlock height).

### Added

- **Bridge hardening (testnet-v0.1.36)** — `buildBridgeSetAttestorTransaction` (tx 50: a validator registers the separate Ed25519 key that signs its bridge claims), `bridgeEscrowAccountHex()`, `BRIDGE_ESCROW_DOMAIN`, `PayloadVariant.BridgeSetAttestor` / `ReportLivenessV2`, and `client.getBridgeStatus()` (`boing_getBridgeStatus`: claim limits, today's usage, attestor per counting validator).
- **Multisig action hash** — `multisigActionHash(action)` and `MULTISIG_ACTION_HASH_DOMAIN`; `boing_getMultisig` proposals carry `action_hash`.

- **Interface registry v2 and builder attestation registry v2** — hashed-key registries (security review 2026-12): `buildInterfaceRegistryV2DeployMetaTx`, `predictInterfaceRegistryV2Create2Address`, `CANONICAL_BOING_TESTNET_INTERFACE_REGISTRY_V2_HEX` (predicted), `interfaceRegistryLayoutOfBytecode`; `fetchInterfaceRecord` and the interface key helpers take a layout (`'v1'` / `'v2'`); `buildBuilderAttestationRegistryV2DeployMetaTx`. Needs the Blake3 opcode.
- **Reference NFT collection v5** — v4 with hashed per-token and operator keys: `buildReferenceNftV5DeployMetaTx`, `isReferenceNftV5Bytecode`, `referenceNftV4LayoutOfBytecode`, `referenceNftV5{Owner,Metadata,Approved,Frozen,Operator}StorageKey`; `fetchReferenceNftV4Token` and `fetchReferenceNftV4IsApprovedForAll` take a layout (`4` or `5`). In v4 the holder of a token can create an unminted token with `approve` (v1–v3: `set_metadata_hash`). Needs the Blake3 opcode.
- **Hashed-key templates (security review 2026-12)** — `hashedStorageTemplates.ts`: bytecode for fungible v5, wBOING v2, secured fungible v3, LP share token v3, LP vault v4 and multi-token / soulbound items v2; key helpers (`fungibleV5BalanceStorageKeyHex`, `securedV3*StorageKeyHex`, `lpVaultV4ShareStorageKeyHex`, `multiTokenV2BalanceStorageKeyHex`, …); `buildBoingLpVaultV4DeployTransaction`; `hashedTemplatesDeployable(blake3Height, height)`. Older templates key per-account slots as `account ^ MASK`, so a transfer to a crafted recipient can write any other slot (allowances, admin, pool pointer, minter). All of these need the Blake3 opcode (public testnet 260,000).
- **Fungible token v5** — `BoingTokenVersion` gains `5`; `recommendedBoingTokenVersion(blake3Height, height)`; `getBoingTokenBalance` and `boingTokenBalanceStorageKeyForVersionHex` take a version.

### Changed

- **Breaking: `MultisigApprove` carries the action hash (testnet-v0.1.36, audit W-M1).** The `multisigApprove` payload needs `actionHash`, and `buildMultisigApproveTransaction` needs the proposal's `action`; the chain refuses an approval whose hash doesn't match the stored proposal. Multisig is not active on any network yet (testnet: 300,000).

- **Token deploys set the admin inside the deploy (audit 2026-12-13, M1).** v2/v4 tokens made the first caller admin, so `deployBoingToken` (deploy, then `mint_first` at nonce + 1) could be front-run by anyone calling the predictable token address first, who then minted the supply. `deployBoingToken`, `buildBoingTokenDeployTransaction` and `buildReferenceFungibleDeployMetaTx` now wrap v2/v4/v5 in a `0xFD` init that makes the deployer admin and, with `initialSupply`, mints it in the same transaction; `mintTx` is `null`. New: `boingTokenDeployBytecodeHex`, `BOING_TOKEN_DEPLOY_INIT_PREFIX_LEN`. Byte-identical to `boing token deploy` and Rust `reference_fungible_deploy_bytecode`.
- **Fungible v5 bytecode changed: no lazy admin.** The v5 runtime no longer makes the first caller admin; only the deploy init sets it. v5 was not deployable yet (Blake3 activates at 260,000), so no live token is affected.
- **Token template v3 is retired for new deploys** — `assertBoingTokenDeployable(3)` throws. v3 keeps XOR balance keys, so the allowance forgery (GHSA-rc7f-6m44-f4j9) works on it once Blake3 is live; deploy v5 instead.

- **Native vesting builder** — `buildVestingCreateTransaction`, `vestingEscrowAccountHex()` and `VESTING_ESCROW_DOMAIN` (default access list: sender + escrow).
- **Pool factory v2 for a real creator** — `nativeDexPoolFactoryV2BytecodeHexFor(creatorHex)` and an optional `creatorHex` on `predictNativeDexPoolFactoryV2Address`. `NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX` is built for the keyless `PROTOCOL_TREASURY`, which nobody can sign for, so a factory deployed from it can create no pools; deploy the build for the key that will call `create_pool` (mainnet beta: the genesis `treasury` key).
- **Payout queue batches and vesting** — `BoingPayoutQueue.batch(calls)` (native batch, up to 16 steps) and `vestingCreate({ beneficiaryHex, amount, firstUnlockTime, periodSecs, periodCount })`; `PayoutRequest` gains `kind: 'batch'` and `kind: 'vestingCreate'`. Used by the Quest Rewards payout job (`docs/QUEST-REWARDS.md`).

## [0.7.0] - 2026-12-03

### Changed

- **Fungible deploys default to reference fungible v4.** `BOING_TOKEN_DEFAULT_VERSION` is now `4` (`BoingTokenVersion` gains `4`), so `deployBoingToken`, `buildBoingTokenDeployTransaction` and `boingTokenBytecodeHex()` use v4, byte-identical to `boing token deploy` (new `tokenV4Deploy` vector). v4 keeps v2's selectors, balance and allowance layout, and every rejected call fails the transaction instead of `STOP`ping with nothing moved. Pass `version: 2` for the old behaviour.
- **Wallet deploy helpers no longer return the retired v1 template.** `resolveReferenceFungibleTemplateBytecodeHex()` (and so `buildReferenceFungibleDeployMetaTx`, `buildAndPreflightReferenceFungibleDeploy` and the linked NFT ↔ token pack when not secured) defaulted to v1, which has the self-transfer mint bug (audit #61 item 24). They now return `DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX`; `REFERENCE_FUNGIBLE_TEMPLATE_VERSION` is `'4'`. Env overrides still win.
- `TokenStandard` gains `'reference-fungible-v4'` (`boing_getTokenMetadata` / `boing_listTokens` on nodes with this release).

### Added

- **Payout queue for server wallets** — `createPayoutQueue` / `BoingPayoutQueue` (`payoutQueue.ts`): serializes transfers and contract calls from one key, hands out nonces in order, simulates first, keeps at most `maxPending` (default 4) txs waiting for inclusion, resyncs on `stale nonce`, backs off on the per-sender pending limits, and never burns a nonce on a failed job. `onSigned` (before submit, for crash recovery) and `onSubmitted` hooks; `waitForReceipt`, `resync()`, `onIdle()`. Helpers `isStaleNonceError` and `isPendingLimitError`.
- **Soulbound items template** (`boing.reference_soulbound_items.v1`): the multi-token layout with `transfer` / `transfer_batch` disabled, plus `burn(from, item_id, amount)` (holder discards, admin revokes) and `soulbound()`. `DEFAULT_REFERENCE_SOULBOUND_ITEMS_DEPLOY_BYTECODE_HEX` / `_RUNTIME_BYTECODE_HEX`, `buildReferenceSoulboundItemsDeployMetaTx`, `isReferenceSoulboundItemsBytecode`, `encodeMultiTokenBurnCalldata`, `encodeMultiTokenSoulboundCalldata`, `SELECTOR_MT_BURN`, `SELECTOR_MT_SOULBOUND`. `decodeMultiTokenCalldata` decodes `burn` / `soulbound`; `decodeMultiTokenTransferLog` adds `isBurn`. Matches `boing items deploy --soulbound` / `boing items burn`.
- **Staking reward pool reads** — `BoingClient.getStakingRewardPool()` and `getStakingRewardPoolSettlement(index)` with types `StakingRewardPoolResult`, `StakingRewardPoolValidator`, `StakingRewardPoolSettlement`, `StakingRewardPoolSettlementResult` and `StakingRewardPoolPayout`. See [BOING-STAKING-REWARD-POOL.md](../docs/BOING-STAKING-REWARD-POOL.md).
- **LP vault v3** — `boingLpVaultV3.ts`: the pairing (`pool`, `token_a`, `token_b`) is written by the deploy itself and there is no `configure`, which closes the v2 first-writer-wins front-run. `boingLpVaultV3DeployBytecode`, `buildBoingLpVaultV3DeployTransaction` (CREATE2, salt `BOING_LP_VAULT_V3`), `predictBoingLpVaultV3Address`, `isBoingLpVaultV3For`, `getBoingLpVaultV3State`, `BOING_LP_VAULT_V3_TOPIC_CREATED_HEX`, pinned `NATIVE_LP_VAULT_V3_INIT_TAIL_HEX`. Deposit / withdraw / transfer use the existing v2 helpers. See [NATIVE-LP-VAULT-V3.md](../docs/NATIVE-LP-VAULT-V3.md).

## [0.6.0] - 2026-12-01

Security review 2026-11 fixes (boing.network #201, #202). Breaking: `MainnetBetaPoolRejection` `'not_pool_v11'` is now `'not_pool_v12'`.

### Added

- **Native DEX v2** — `nativeDexV2.ts`: `predictNativeDexPoolFactoryV2Address`, `predictNativeDexV2PoolAddress` (order-independent per-pair CREATE2), `nativeDexV2PoolSaltHex`, `encodeNativeDexCreatePoolV2Calldata` (selector `0xC1`), `buildCreatePoolV2BatchCalls` / `buildCreatePoolV2BatchTransaction` (approve → `create_pool` → `add_liquidity` in one Batch), salts, topic and `NATIVE_CP_NO_FEE_ADMIN_HEX`. Pinned `NATIVE_CP_POOL_V12_BYTECODE_HEX` (pool v12, 100 bps on-chain fee cap), `NATIVE_DEX_POOL_FACTORY_V2_BYTECODE_HEX` and `DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX` (fungible v4: faults on every rejected call). See [NATIVE-DEX-FACTORY.md](../docs/NATIVE-DEX-FACTORY.md#v2-pool-factory-and-directory).

- **Declared per-tx gas limit** — `TransactionInput.gasLimit` (u64; `0`/omitted = network default). Signed with the `BOING_TX_GAS` domain (`TX_SIGNING_DOMAIN_GAS`, `signableTransactionHashFull`) and appended after the tip in the signed-tx encoding; `signingHashFor` / `signTransactionInput` pick it up automatically. `estimateGasLimit(client, tx)` / `withEstimatedGasLimit(client, tx)` read `suggested_gas_limit` from `boing_simulateTransaction` (no key needed) and return `null` / the tx unchanged on nodes or networks without support. With a limit, the sender only needs the fee for that much gas in its balance (mainnet up-front VM fee check) instead of the fee for the whole per-call budget. `withGasLimit`, `payloadRunsVm`; `SimulateResult.gas_limit_supported` / `suggested_gas_limit`; `transactionIdFromSignedTransactionHex` accepts the new layout. Golden vectors in `docs/fixtures/tx-signing-golden-vectors.json` cover it.

- **`assertCallEffect`** (`callEffect.ts`): waits for the receipt (`waitForReceipt`), requires `success: true`, then runs a state check, throwing `CallEffectError` with kind `timeout`, `reverted` or `no_effect` (a `STOP` that committed but changed nothing). `referenceNftOwnedBy(client, collection, tokenId, owner)` is a ready-made check for NFT transfers and mints.
- **Reference NFT collection template v4** — `referenceNftV4.ts`: faults on every failed check, logs every change, approvals, `transfer_admin`, metadata freezing and collection reads. Selectors `0x07`–`0x11` with encoders (`encodeReferenceNft{Approve,SetApprovalForAll,GetApproved,IsApprovedForAll,Admin,TransferAdmin,FreezeMetadata,FreezeAllMetadata,MetadataHash,TotalMinted,IsMetadataFrozen}Calldata`), `decodeReferenceNftV4Log`, `referenceNftV4OwnershipChanges`, slot keys, storage reads (`fetchReferenceNftV4Token`, `fetchReferenceNftV4CollectionInfo`, `fetchReferenceNftV4IsApprovedForAll`), pinned `DEFAULT_REFERENCE_NFT_V4_{DEPLOY,RUNTIME}_BYTECODE_HEX`, `isReferenceNftV4Bytecode`, `buildReferenceNftV4DeployMetaTx`. Opt-in: `resolveReferenceNftCollectionTemplateBytecodeHex` still returns v3. Regenerate hex with `npm run embed-nft-v4-hex`. See [BOING-REFERENCE-NFT.md](../docs/BOING-REFERENCE-NFT.md) § Template v4.

### Changed

- **Mainnet beta rails** require pool **v12**: `MAINNET_BETA_POOL_V12_CODE_HASH`; `MAINNET_BETA_POOL_V11_CODE_HASH` is deprecated.

## [0.5.41] - 2026-11-09

### Added

- **Reference multi-token (ERC-1155-style shared item types)** — `referenceMultiToken.ts`: selectors `0x20`–`0x29`, `MAX_REFERENCE_MULTI_TOKEN_BATCH` (**16**), calldata encoders (`encodeMultiToken{BalanceOf,Transfer,Mint,SetItemMetadata,MintBatch,TransferBatch,TotalSupply,ItemMetadata,TransferAdmin}Calldata`), `decodeMultiTokenCalldata`, `decodeMultiTokenTransferLog`, slot keys (`multiTokenBalanceStorageKey` / `multiTokenSupplyStorageKey` / `multiTokenMetadataStorageKey`), storage reads (`fetchMultiTokenBalance(s)`, `fetchMultiTokenItemInfo`), pinned `DEFAULT_REFERENCE_MULTI_TOKEN_{DEPLOY,RUNTIME}_BYTECODE_HEX`, `isReferenceMultiTokenBytecode`, `buildReferenceMultiTokenDeployMetaTx` (purpose `nft`). Regenerate hex with `npm run embed-multi-token-hex`. See [BOING-REFERENCE-MULTI-TOKEN.md](../docs/BOING-REFERENCE-MULTI-TOKEN.md).

## [0.5.40] - 2026-11-05

### Added

- **Create-and-seed factory** — `nativeDexCreateAndSeed.ts`: `encodeNativeDexCreateAndSeedCalldata`, `buildCreateAndSeedBatchCalls` / `buildCreateAndSeedBatchTransaction`, predictors, `NATIVE_DEX_CREATE_AND_SEED_BYTECODE_HEX`. One Express Batch: approve → CREATE2 pool + bind + register → `add_liquidity`. See [NATIVE-DEX-CREATE-AND-SEED.md](../docs/NATIVE-DEX-CREATE-AND-SEED.md).

## [0.5.39] - 2026-11-04

### Fixed

- **`boingSendTransaction`** — accept Boing Express **`{ tx_hash, tx_id }`** results (prefer **`tx_id`**) in addition to a bare hex string. Current Express returns an object; the helper previously threw `expected string tx hash`.
- **`SDK_VERSION`** — align exported constant with `package.json` (**0.5.39**; was stuck at **0.1.0**).
- **README** — linked NFT registry docs now point at the live **v2** canonical hex (`CANONICAL_BOING_TESTNET_LINKED_NFT_TOKEN_REGISTRY_HEX`), not retired v1.

## [0.5.38] - 2026-10-25

### Added

- **Phase 34 blob download ACL** — `PayloadVariant.GrantBlobDownload` (**34**) / `RevokeBlobDownload` (**35**); `grantBlobDownloadPayload` / `revokeBlobDownloadPayload`; `blobDownloadProofPreimage` / `signBlobDownloadProof` / `blobDownloadProofHeaders` for wallet-signed HTTP download. Docs: [HANDOFF_BLOB_DOWNLOAD_ACL.md](../docs/HANDOFF_BLOB_DOWNLOAD_ACL.md).

## [0.5.36] - 2026-10-24

### Added

- **L1 media blobs Phase 33** — `phase33DasSuccinctProofPlan`; `PHASE33_RESERVED_REAL_VERIFIER_WIRED` (**false**), `PHASE33_RESERVED_REAL_VERIFIER_BACKEND_NAMES` (`ipaV1` / `kzgV1` / `snarkV1`), `PHASE33_RESERVED_REAL_V1_IS_IMPLEMENTED` (**false**); honest NotWired stubs `phase33VerifyReservedRealV1Ipa` / `Kzg` / `Snark` / `phase33VerifyDasSuccinctProofReservedReal` (no fake crypto); independent of Phase 32 BLS committee flip; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **real verifier / flip `is_implemented` / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).
## [0.5.35] - 2026-10-24

### Added

- **L1 media blobs Phase 32** — `phase32DasSuccinctProofPlan`; `PHASE32_BLS_COMMITTEE_FLIP_ENV`; `phase32BlsCommitteeFlipActive` / `phase32CommitteeRequiresAttested` / `phase32CommitteeRequiresBlsAggregate`; `PHASE32_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED` (**true**), `PHASE32_BLS_LIVE_TX32_STILL_ED25519` (**true** compile-time default until flip); unset flip ⇒ identical to Phase 31 (multi-pin default Ed25519 **32**); when flip active and `|pinned|>1` require tx **33**; solo keeps Ed25519; slash registry stays **V5**; dual-key file stays BDKR v1; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **account-side binding / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.34] - 2026-10-24

### Added

- **L1 media blobs Phase 31** — `phase31DasSuccinctProofPlan`; `PHASE31_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED` (**true**), `PHASE31_BLS_LIVE_TX32_STILL_ED25519` (**true**); `phase31AdmitBlsAggregateResolveTx` succeeds; `encodeResolveSlashAppealBlsAggregate` submits consensus-admitted tx **33** (optional path); multi-pin **default** remains Ed25519 **32**; slash registry stays **V5**; dual-key file stays BDKR v1; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **flip cast / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.33] - 2026-10-24

### Added

- **L1 media blobs Phase 30** — `phase30DasSuccinctProofPlan`; `PHASE30_*` including `PHASE30_BLS_AGGREGATE_SELF_CONTAINED_WIRED` (**true**), `PHASE30_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED` (**false**); `phase30IdentitiesFromSelfContained`; `encodeResolveSlashAppealBlsAggregate` (tx **33**); JS self-contained verify / consensus admit throw (use Rust/`blst` + `boing_verifyBlsAggregateResolve` with `signerPubkeys`); live tx **32** stays Ed25519 verify-each; slash registry stays **V5**; dual-key file stays BDKR v1; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **consensus execute tx 33 / flip cast / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.32] - 2026-10-24

### Added

- **L1 media blobs Phase 29** — `phase29DasSuccinctProofPlan`; `PHASE29_*` including `PHASE29_RESOLVE_SLASH_APPEAL_BLS_AGGREGATE_TX_INDEX` (**33**), `PHASE29_BLS_AGGREGATE_SUBMIT_LIBRARY_WIRED` (**true**), `PHASE29_BLS_AGGREGATE_SUBMIT_CONSENSUS_WIRED` (**false**); `phase29EncodeSignerBitset` / `phase29DecodeSignerBitset`; JS aggregate-resolve verify / consensus admit throw (use Rust/`blst` + `boing_verifyBlsAggregateResolve`); live tx **32** stays Ed25519 verify-each; slash registry stays **V5**; dual-key file stays BDKR v1; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **consensus admit tx 33 / flip cast / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.31] - 2026-10-24

### Added

- **L1 media blobs Phase 28** — `phase28DasSuccinctProofPlan`; `PHASE28_*` including `PHASE28_BLS_POP_REQUIRED` (**true**), `PHASE28_BLS_POP_DOMAIN` / `PHASE28_BLS_POP_SIG_DST`; `phase28BlsPopPreimage` (BLAKE3); JS PoP sign/verify throw (use Rust/`blst` + `boing_registerBlsDualKey`); live tx **32** stays Ed25519 verify-each; slash registry stays **V5**; dual-key file stays BDKR v1; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **aggregate submit / flip cast / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.30] - 2026-10-24

### Added

- **L1 media blobs Phase 27** — `phase27DasSuccinctProofPlan`; `PHASE27_*` including `PHASE27_BLS_AGGREGATE_WIRED` (**true** for node library + RPC), `PHASE27_BLS_DUAL_KEY_REGISTRY_FILE`; dual-key validate helpers; JS aggregate/verify throw directing clients to `boing_verifyBlsAggregate` (no fake browser blst); live tx **32** stays Ed25519 verify-each; slash registry stays **V5**; host-local `bls_dual_key_registry.bin`; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **PoP / aggregate submit / flip cast / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.29] - 2026-10-24

### Added

- **L1 media blobs Phase 26** — `phase26DasSuccinctProofPlan`; `PHASE26_*` including `PHASE26_BLS_PUBLIC_KEY_G1_BYTES` (**48**), `PHASE26_BLS_SIGNATURE_G2_BYTES` (**96**), `PHASE26_BLS_AGGREGATE_WIRED` (**false**); dual-key validation + honest `NotWired` aggregate/verify stubs (no fake crypto); live tx **32** stays Ed25519 verify-each; registry stays **V5**; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **wire blst / dual-key V6 / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.28] - 2026-10-24

### Added

- **L1 media blobs Phase 25** — `phase25DasSuccinctProofPlan`; `PHASE25_*` aliases including `PHASE25_RESOLVED_APPEAL_RETENTION_BLOCKS` (**4096**); prune ancient Approved / Rejected slash appeals after `resolve_deadline + 4096` in block housekeeping; `listSlashRecords` / `reverifySlashAppealBallots` gain `includeResolved` (list default true; re-verify default false); registry stays **V5**; txs unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **true BLS / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.27] - 2026-10-24

### Added

- **L1 media blobs Phase 24** — `phase24DasSuccinctProofPlan`; `PHASE24_*` aliases including `PHASE24_TERMINAL_SERVE_CHALLENGE_RETENTION_BLOCKS` (**4096**); prune terminal Responded / settled FailedServe serve challenges after `deadline + 4096` in block housekeeping; `listBlobSampleServeChallenges` gains `status` / `includeTerminal`; client `getBlobSampleServeChallenge` → `boing_getBlobSampleServeChallenge`; slash appeals stay **V5**; txs unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **true BLS / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.26] - 2026-10-23

### Added

- **L1 media blobs Phase 23** — `phase23DasSuccinctProofPlan`; `PHASE23_*` aliases including `PHASE23_EXPIRED_APPEAL_RETENTION_BLOCKS` (**4096**); Expired slash appeals pruned after `resolve_deadline + 4096` in block housekeeping; `boing_listSlashRecords` / `boing_reverifySlashAppealBallots` gain `appealStatus` / `includeExpired` filters (re-verify defaults `includeExpired: false`); registry stays **V5** (row deletion only, no clear, no schema change); txs 30/31/32 unchanged; ballot V2 + re-verify from Phase 22 unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **true BLS / SNARK / serve-challenge TTL / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.25] - 2026-10-23

### Added

- **L1 media blobs Phase 22** — `phase22DasSuccinctProofPlan`; `PHASE22_*` aliases; `signSlashAppealResolveBallotV2` / dual-verify helpers; `encodeResolveSlashAppealAttestedV2`; client `reverifySlashAppealBallots` → `boing_reverifySlashAppealBallots`; new **32** ballots bind `pin_set_commitment` (dual-verify historical V1); registry stays **V5** (no clear, no schema change); txs 30/31/32 unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; Phase 19/20/21 policies unchanged; **true BLS / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.24] - 2026-10-22

### Added

- **L1 media blobs Phase 21** — `phase21DasSuccinctProofPlan`; `PHASE21_*` aliases including `PHASE21_RESOLVE_WINDOW_BLOCKS` (**1000**); SubmitSlashAppeal (**30**) stores `resolve_deadline` (submit height + window); Resolve (**31**/**32**) rejects after deadline (Pending → **Expired**, no vote / no restore); housekeeping expires stuck Pending (W=0 / incomplete); registry **V5** with V4/legacy load (no required clear; pre-V5 derives deadline from `slash.appeal_deadline`); txs 30/31/32 unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; Phase 19/20 W + attested policy unchanged; **true BLS / SNARK / 256 MiB still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.23] - 2026-10-22

### Added

- **L1 media blobs Phase 20** — `phase20DasSuccinctProofPlan`; `PHASE20_*` aliases; SubmitSlashAppeal (**30**) snapshots electorate W (+ pin-set commitment); Resolve (**31**/**32**) uses frozen W for ⌈2W/3⌉ (voter weight still at cast); registry **V4** with V3/legacy load (no required clear); txs 30/31/32 unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; Phase 19 committee attested policy unchanged; **true BLS / SNARK / 256 MiB / expiry still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.22] - 2026-10-22

### Added

- **L1 media blobs Phase 19** — `phase19DasSuccinctProofPlan`; `PHASE19_*` aliases; `phase19CommitteeRequiresAttested(pinnedLen)`; committee nets (`|pinned slash_appeal_resolvers| > 1`) **must** use `ResolveSlashAppealAttested` (**32**); unattested **31** rejected in that config; solo/unpinned/`|pinned|≤1` keep **31**; stake-weighted ⌈2W/3⌉ and registry V3 unchanged (no required clear); still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; **true BLS aggregate still later**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.21] - 2026-10-22

### Added

- **L1 media blobs Phase 18** — `phase18DasSuccinctProofPlan`; `PHASE18_*` aliases including `PHASE18_RESOLVE_SLASH_APPEAL_ATTESTED_TX_INDEX` (**32**); `encodeResolveSlashAppealAttested` carries domain-separated Ed25519 ballot (verify-each — not BLS); stake-weighted ⌈2W/3⌉ unchanged; registry V3 (no required clear); **31** retained unattested; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged; BLS aggregate still later. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.20] - 2026-10-22

### Added

- **L1 media blobs Phase 17** — `phase17DasSuccinctProofPlan`; `PHASE17_*` aliases including `PHASE17_RESOLVE_THRESHOLD_NUM` / `DEN` (⌈2W/3⌉); **ResolveSlashAppeal (31)** is stake-weighted quorum over pinned resolvers (weight = bonded stake at cast); versioned `slash_appeals_registry.bin` (no required clear); still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.19] - 2026-10-22

### Added

- **L1 media blobs Phase 16** — `phase16DasSuccinctProofPlan`; `PHASE16_*` aliases including `PHASE16_RESOLVE_THRESHOLD_NUM` / `DEN` (⌈2M/3⌉); **ResolveSlashAppeal (31)** is an N-of-M committee threshold vote (finalize restore only at quorum; M=1 still one-shot); payload index unchanged; still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.18] - 2026-10-22

### Added

- **L1 media blobs Phase 15** — `phase15DasSuccinctProofPlan`; `PHASE15_*` aliases; consensus book seeded for equivocation/liveness; stake restore via existing Submit/Resolve (**30**/**31**); still **16 MiB** default; ReservedRealV1 verify still rejects; admission height unchanged. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.17] - 2026-10-22

### Added

- **L1 media blobs Phase 14** — `phase14DasSuccinctProofPlan`; `PHASE14_*` aliases; `encodeSubmitSlashAppeal` / `encodeResolveSlashAppeal` (payload indices **30** / **31**); consensus FailedServe unburn via block replay; ReservedRealV1 verify still rejects; admission height unchanged; live Put/Announce stays **16 MiB** unless gated. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.16] - 2026-10-22

### Added

- **L1 media blobs Phase 13** — `phase13DasSuccinctProofPlan`; `PHASE13_*` aliases; FailedServe approved appeal restores provider **balance**; settle-receipt TTL; slash list filter notes. Live Put/Announce stays **16 MiB** unless gated. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.15] - 2026-10-21

### Added

- **L1 media blobs Phase 12** — `phase12DasSuccinctProofPlan`; `PHASE12_*` aliases; settle-before-challenge + FailedServe `slashId` / SlashRegistry audit notes. Challenge requires prior Settle. Live Put/Announce stays **16 MiB** unless gated. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.14] - 2026-10-21

### Added

- **L1 media blobs Phase 11** — `PHASE11_SERVE_CHALLENGE_BOND` / `PHASE11_FAILED_SERVE_PENALTY`; `blobSampleServeChallengeBondEscrowAccount`; `phase11DasSuccinctProofPlan`. Challenge escrows bond+penalty; FailedServe refunds bond and burns penalty; ReservedRealV1 envelope checks (verify still rejects). Live Put/Announce stays **16 MiB** unless gated. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.13] - 2026-10-21

### Added

- **L1 media blobs Phase 10** — `challengeBlobSampleServePayload` (28), `respondBlobSampleServePayload` (29); `phase10DasSuccinctProofPlan`; `PHASE10_SERVE_CHALLENGE_WINDOW_BLOCKS`. Serve-challenge path + ReservedRealV1 opaque DAS scaffolding (verify rejects). Live Put/Announce stays **16 MiB** unless gated. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.12] - 2026-10-21

### Added

- **L1 media blobs Phase 9** — `cancelBlobSampleOfferPayload` (27); `blobSampleAskEscrowAccount` / `dasLightClientSeedFromLeaderVrf`; `PHASE9_ACTIVATED_MAX_MEDIA_BLOB_BYTES`. Client: `getLeaderVrfOutput`, `listSmtBlobSampleOffers`. SMT-resident offers + ask escrow on the node; succinct DAS remains StubBlake3V0. Live Put/Announce stays **16 MiB** unless gated cap activation is set. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.11] - 2026-10-21

### Added

- **L1 media blobs Phase 8** — `quoteBlobSampleSettle`; `buildDasSuccinctProofStub` / `buildDasSuccinctProofStubVrf` / `verifyDasSuccinctProofStub` (StubBlake3V0 — **not** a SNARK); `PHASE8_ACTIVATED_MAX_MEDIA_BLOB_BYTES`. Client: `quoteBlobSampleSettle`, `verifyBlobDasSuccinctProof`; LC batch may pass optional `vrfOutput`. Live Put/Announce stays **16 MiB** unless gated Phase 7 cap activation is set. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.10] - 2026-10-21

### Added

- **L1 media blobs Phase 7** — `registerBlobSampleOfferPayload` (25), `settleBlobSampleMatchPayload` (26); `mediaBlobMaxBytesAt` / `PHASE7_ACTIVATED_MAX_MEDIA_BLOB_BYTES`; `dasLightClientSeedFromVrf`, `dasSuccinctCommitmentStub`. Live Put/Announce stays **16 MiB** unless the node enables gated Phase 7 cap activation. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.9] - 2026-10-21

### Added

- **L1 media blobs Phase 6** — `PHASE6_TARGET_MAX_MEDIA_BLOB_BYTES` (256 MiB design target, **not** live), `splitIntoLiveCapSegments` / `manifestFromSegmentBytes` / `segmentManifestId`, sample-offer match with expiry, `dasLightClientSeed` + indices. Client RPCs: `getBlobDasLightClientBatch`, `putBlobSampleOffer`, `listBlobSampleOffers`, `matchBlobSampleOffer` (node-local book). Live Put/Announce cap remains **16 MiB**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.8] - 2026-10-20

### Added

- **L1 media blobs Phase 5** — `renewMediaBlobPinPayload` (23), `payBlobSamplePayload` (24); RS parity constant; pin horizon hint. Network: Reed–Solomon recovery, renew/sample fee hooks. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.7] - 2026-10-20

### Changed

- **L1 media blobs Phase 4** — live cap **16 MiB** (`MAX_MEDIA_BLOB_BYTES`); prefer BlobAnnounce above `MAX_MEDIA_BLOB_INLINE_PREFER_BYTES` (1 MiB).

### Added

- `chunkMediaBlob` / `recoverMediaBlobXor` / `mediaBlobChunksMerkleRoot`; client `getBlobDasSample`. Forever pin fee is on-chain via `NetworkFeePolicy.blob_forever_pin_fee_per_kib` (see network docs).

## [0.5.6] - 2026-10-20

### Added

- **L1 media blobs Phase 3 scaffold** — `PHASE3_TARGET_MAX_MEDIA_BLOB_BYTES` (16 MiB, not live), `MEDIA_BLOB_DAS_CHUNK_BYTES`, `mediaBlobDasChunkCount`, `mediaBlobPinRentKibBlocks`; optional `BlockHeader.blobs_root`. Live cap remains **1 MiB**. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.5] - 2026-10-20

### Added

- **L1 media blobs Phase 2** — cap **1 MiB**; `blobAnnouncePayload` / `PayloadVariant.BlobAnnounce` (22); `tokenMetadataJsonWithBlobImage`; `extractBoingBlobUri` / `blobIdHexFromBoingUri`; `metadataHashWordToFetchUrls` prefers `boing://blob/0x…`. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md).

## [0.5.4] - 2026-10-20

### Added

- **L1 media blobs (MVP)** — `mediaBlob.ts` (`blobIdOf`, `putBlobPayload`, URI helpers, gas math), `PayloadVariant.PutBlob` (21) + `BlobRetentionVariant`, client `getMediaBlobParams` / `getBlobMeta` / `getBlob`. Docs: [BOING-L1-MEDIA-BLOBS.md](../docs/BOING-L1-MEDIA-BLOBS.md). Cap **256 KiB**; separate from interface SSTORE blobs.
- **Linked NFT↔token registry v2** (creator-only claims, `docs/BOING-LINKED-NFT-TOKEN.md`): `CANONICAL_BOING_TESTNET_LINKED_NFT_TOKEN_REGISTRY_HEX` now points to the v2 registry `0xf704485a…55dd` (v1 kept as `CANONICAL_BOING_TESTNET_LINKED_NFT_TOKEN_REGISTRY_V1_HEX`). New: `claim_self` / `get_asset_deployer` selectors and encoders, `buildLinkedNftTokenClaimSelfInitSnippetHex` (asset init code claims itself for the deploy tx sender), claimer / deployer storage keys, `LINKED_NFT_TOKEN_TOPIC_CLAIM_V2_HEX`, `LINKED_NFT_TOKEN_REGISTRY_CREATE2_SALT_V2_HEX`, `DEFAULT_LINKED_NFT_TOKEN_REGISTRY_V2_RUNTIME_BYTECODE_HEX`, `buildLinkedNftTokenRegistryV2DeployMetaTx`; `buildLinkedNftTokenRegisterFlowTxs({ includeClaims: false })` and `buildLinkedNftTokenProjectPack({ claimAtDeploy: true })` (`LINKED_NFT_TOKEN_PROJECT_PACK_SUBMIT_ORDER_CLAIM_AT_DEPLOY`). On v2 a `claim_asset` by anyone other than the recorded deployer fails.
- **Native value on contract calls** (testnet height 1150, `docs/NATIVE-VALUE-AND-WBOING.md`): `contractCallWithValue` payload (bincode variant 20) and batch step (`BatchCall` 2), `buildContractCallWithValueTransaction`, value steps in `buildBatchTransaction`, `BOING_TESTNET_NATIVE_VALUE_FROM`, `nativeValueActiveAt`.
- **wBOING** (`nativeValue.ts`): `WRAPPED_BOING_BYTECODE_HEX`, `encodeWboing*Calldata`, `buildWrapBoingTransaction`, `buildUnwrapBoingTransaction`, topics and supply key.
- **Pool v10** (u128 amounts for 18-decimal tokens): `NATIVE_CP_POOL_BYTECODE_HEX[10]`, `boingPoolU128Amounts`, quotes above u64. `planBoingNativeSwap` builds one atomic batch (wrap + approve + swap, or approve + swap + withdraw_all); `boingTxToExpressRequest` converts it for Boing Express.
- **Native BOING 18 decimals** (`nativeAmount.ts`): `BOING_DECIMALS`, `BASE_UNITS_PER_BOING`, `GAS_PRICE_BASE_UNITS`, bigint `formatBoing` / `parseBoing`, `formatUnits` / `parseUnits`, height-aware `nativeDecimalsAt` (testnet switches at 1050), `formatNativeAmount`, `boingToLedgerUnits`, `feeForGasBaseUnits`. Types: `native_currency` denomination fields, `*_boing` / `decimals` on `AccountBalance` / `AccountState`, `network_fee` on `SimulateResult`. See `docs/NATIVE-DENOMINATION.md`.
- **Breaking defaults:** `deployBoingToken` / `boingTokenBytecodeHex` now default to reference fungible **v2**, and the pool helpers default to pool **v8**. Pass `version: 1` / `version: 7` for the old behaviour.
- Reference fungible v2: `approveBoingToken`, `getBoingTokenAllowance`, `buildBoingTokenApproveTransaction`, `boingTokenAllowanceStorageKeyHex`, `encodeReference{Approve,TransferFrom,Allowance}Calldata`, `DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V2_BYTECODE_HEX`.
- Pool v8 (token-pulling custody): `boingPoolPullsTokens`, `encodeBoingPoolV8*Calldata`, `BoingPoolV8Options` (`tokenAHex`, `tokenBHex`, `noApprove`, `deadlineHeight`); add/swap send exact-amount approvals first and return them in `approvals`. Byte-identical to `boing pool` / `boing token` (`tests/fixtures/pool-cli-vectors.json`).
- Native AMM pool helpers mirroring the new `boing pool` CLI: `createBoingPool`, `addBoingPoolLiquidity`, `removeBoingPoolLiquidity`, `swapBoingPool` (slippage `minOut`), `quoteBoingPoolSwap`, `getBoingPoolState`, `getBoingPoolLpBalance`, unsigned builders, pure quote/LP math and `NATIVE_CP_POOL_BYTECODE_HEX` (v1..v7); byte-identical to the CLI (`tests/fixtures/pool-cli-vectors.json`). See `docs/NATIVE-AMM-CLI.md`.
- Token helpers mirroring `boing token`: `deployBoingToken`, `mintBoingToken`, `transferBoingToken`, `getBoingTokenBalance`, `boingTokenBytecodeHex` and unsigned builders; byte-identical to the CLI (cross-checked against CLI `--dry-run` vectors).

## [0.5.3] - 2026-10-13

### Added

- **Builder attestation (on-chain registry)** — bytecode + selectors `0xE0`–`0xE6` (dual asset-claimer separate from companions; revoke = recorded builder **or** dual claimer); SDK **`builderAttestationRegistry.ts`** (deploy / claim / attest / revoke / query), CREATE2 salt `BOING_BUILDER_ATTEST_REG_V1`, **`CANONICAL_BOING_TESTNET_BUILDER_ATTESTATION_REGISTRY_HEX`** (`0x734077a9…1816`), **`buildBuilderAttestationAttestFlowTxs`**. Docs: [BOING-BUILDER-ATTESTATION.md](../docs/BOING-BUILDER-ATTESTATION.md). Shipped via [PR #49](https://github.com/Boing-Network/boing.network/pull/49).

## [0.5.2] - 2026-10-10

### Added

- **`buildLinkedNftTokenProjectPack`** — thin dApp helper composing **`buildLinkedNftTokenPairDeploys`** + **`buildLinkedNftTokenRegisterFlowTxs`** (joint NFT+token CREATE2 deploys, then claim×2 + `register_link`). Defaults registry to canonical public testnet. Docs: [BOING-LINKED-NFT-TOKEN.md](../docs/BOING-LINKED-NFT-TOKEN.md).

## [0.5.1] - 2026-10-09

### Added

- **Linked NFT ↔ fungible token (enforced on-chain)** — registry bytecode + selectors `0xE0`–`0xE6` (dual asset-claimer auth, many-to-many, mutable unlink); SDK **`linkedNftTokenRegistry.ts`** (deploy / claim / register / unlink / query), CREATE2 salt predictor, **`buildLinkedNftTokenRegisterFlowTxs`**. Optional schema **`boing.linked_nft_token.v1`** + off-chain keys remain as **cache only** (`linkedNftToken.ts`). Docs: [BOING-LINKED-NFT-TOKEN.md](../docs/BOING-LINKED-NFT-TOKEN.md).
- **`ContractDeployMetaTxObject.create2_salt`** / **`buildContractDeployMetaTx({ create2SaltHex })`** for Express CREATE2 deploys.

## [0.5.0] - 2026-10-05

### Changed

- **`MAX_REFERENCE_NFT_MINT_BATCH`** raised **50 → 500** (template **v3** bytecode).
- **`REFERENCE_NFT_COLLECTION_TEMPLATE_VERSION`** is **`"3"`**; default embed ships v3 hex (artifact id still `boing.reference_nft_collection.v0`). Existing on-chain v2 collections keep n≤50 forever.

### Notes

- Full n=500 owner+metadata ≈ **33.3M** gas → nodes need **`GAS_PER_CONTRACT_CALL = 40_000_000`**. Fee ≈ **1587 BOING**. For 10k tokens: **20 × 500** txs (10k in one call is not practical — see [BOING-REFERENCE-NFT.md](../docs/BOING-REFERENCE-NFT.md)).
- FreshMint / Vercel: set new v3 hex env (prefer `BOING_REFERENCE_NFT_COLLECTION_TEMPLATE_V3_BYTECODE_HEX` or the shared resolver env) after Fly nodes redeploy with 40M gas.

## [0.4.0] - 2026-10-04

### Added

- **Reference NFT `mint_batch` encoders** — `SELECTOR_MINT_BATCH` (`0x06`), `MAX_REFERENCE_NFT_MINT_BATCH` (50), `encodeReferenceMintBatchCalldata` / `encodeReferenceMintBatchCalldataHex` (layout `96 + 64n`; all-zero metadata hashes skip on-chain `SSTORE`). FreshMint and other clients can drop local encoders.
- **Reference NFT collection template v2** — `REFERENCE_NFT_COLLECTION_TEMPLATE_VERSION` is `"2"`; default embed / resolvers ship the v2 deploy bytecode (artifact id still `boing.reference_nft_collection.v0`). Existing on-chain v1 collections stay immutable without `mint_batch`.

### Notes

- Large `mint_batch` calls need nodes with `GAS_PER_CONTRACT_CALL = 3_000_000` (measured n=50 owner+metadata ≈ 2.15M gas). Superseded by **0.5.0** / template v3 (40M / n=500).

## [0.3.1] - 2026-04-12

### Added

- **Universal deploy index helpers** — parse **`boing_getBlockByHeight`** transaction JSON, derive **`Transaction::id`** (`transactionIdFromUnsignedRpcTransaction`), and extract predicted contract addresses (`extractUniversalContractDeploymentsFromBlock` / `FromBlockJson`). See **`docs/HANDOFF_Universal_Contract_Deploy_Indexer.md`** and **`workers/deploy-registry-indexer`**.
- **`QaPoolItemSummary`** optional **`purpose_category`**, **`asset_name`**, **`asset_symbol`** from `boing_qaPoolList` (asset review fields for Unsure deploys).

## [0.3.0] - 2026-04-12

### Added

- **DEX discovery JSON-RPC helpers** on `BoingClient`: `listDexPoolsPage`, `listDexTokensPage`, `getDexToken` (`boing_listDexPools`, `boing_listDexTokens`, `boing_getDexToken`), including optional `factory`, `light` / `enrich`, and `includeDiagnostics`.
- **Types** `DexPoolListRow`, `DexPoolListPage`, `DexTokenListRow`, `DexTokenListPage`, `DexDiscoveryPoolDiagnostics`, `DexDiscoveryTokenDiagnostics` (exported from package root).
- **`buildNativeDexIndexerStatsForClient`**: merges `createdAtHeight`, `tokenADecimals`, and `tokenBDecimals` from `boing_listDexPools` into `NativeDexIndexerPoolRow` when the node supports discovery RPC.

### Changed

- **`DexPoolListRow`** now includes required **`tokenADecimals`** and **`tokenBDecimals`** (aligned with node; default **18** when the node has no decimals map).

### Breaking (TypeScript)

- Code that **constructs** `DexPoolListRow` literals must supply **`tokenADecimals`** and **`tokenBDecimals`**. Consumers that only **parse** RPC JSON from a current node are unchanged.

### Packaging

- **`package.json` `files`**: the published tarball includes **`dist/`**, **`README.md`**, and **`CHANGELOG.md`** only (smaller install; `prepublishOnly` still runs **`npm run build`**).
