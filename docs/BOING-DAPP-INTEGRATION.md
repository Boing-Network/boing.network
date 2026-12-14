# dApp integration — Boing native path

> 👋 **Everyday users:** install [Boing Express](https://boing.express) and click **Connect** on a Boing dApp. You do not need this file.  
> 🛠️ **Developers:** 32-byte account ids, `window.boing`, simulate then submit, `@boing-network/boing-sdk`. This is **not** MetaMask + Solidity ABI.  
> 🛰️ **Operators:** publish `BOING_CANONICAL_NATIVE_*` on the node so `boing_getNetworkInfo.end_user` is the source of pool/factory ids.

Short checklist for web apps that want **Boing L1** behavior without assuming a foreign L1 wallet stack (20-byte addresses + secp256k1 signing).

```mermaid
sequenceDiagram
  participant DApp
  participant Wallet as Boing Express
  participant Node as boing-node
  DApp->>Wallet: boing_requestAccounts
  Wallet-->>DApp: 32-byte AccountId
  DApp->>Wallet: boing_simulateContractCall / sign
  Wallet->>Node: boing_simulateTransaction
  Node-->>Wallet: suggested_access_list
  DApp->>Wallet: boing_sendTransaction
  Wallet->>Node: boing_submitTransaction
```

**Step-by-step guide (web apps and games):** [docs.boing.network/developers/build-a-game](https://docs.boing.network/developers/build-a-game/). **Starter:** [examples/boing-dapp-starter](../examples/boing-dapp-starter/). **Tutorial:** [examples/native-boing-tutorial](../examples/native-boing-tutorial/).

---

## 1. Discover the provider

- Prefer `window.boing` or EIP-6963 providers whose name/rdns contains Boing ([BOING-EXPRESS-WALLET.md](BOING-EXPRESS-WALLET.md)).
- `eth_requestAccounts` / `boing_requestAccounts` return **32-byte** account ids (`0x` + 64 hex chars). **`boing-sdk`:** **`isBoingNativeAccountIdHex(addr)`** returns true only for valid 32-byte ids — use in multi-wallet UIs to pick the **native Boing** deploy path vs **20-byte** EVM addresses.

---

## 2. Chain alignment

- Read `boing_chainId` (fallback `eth_chainId`). Boing testnet uses `0x1b01` (6913 decimal) in docs.
- For **HTTP JSON-RPC** (servers, scripts, headless dApps), call **`boing_getNetworkInfo`** — **`boing-sdk`** **`getNetworkInfo()`** — for optional numeric **`chain_id`** / **`chain_name`** (when the node sets **`BOING_CHAIN_ID`** / **`BOING_CHAIN_NAME`**), target block time, tip height/hash, and **`client_version`**. The payload includes **`rpc.not_available`** listing **chain-wide total stake** and **staking APY** as **not** provided on public RPC; use protocol metrics or indexers if you need them ([RPC-API-SPEC.md](RPC-API-SPEC.md) § **boing_getNetworkInfo**).
- Call `boing_switchChain` when the user must be on a specific network.

---

## 3. Read state

- Use JSON-RPC (`boing_getAccount`, `boing_getBalance`, blocks, proofs) via **`boing-sdk`** `createClient(url)`.
- Do **not** assume generic “browser provider + `getSigner()`” helpers built for 20-byte accounts work for native Boing `AccountId`s.

---

## 4. Simulate before send

- Build a **unsigned** transaction shape the wallet understands, or hex-encode a `SignedTransaction` with a placeholder signature only if your stack requires it — the supported path is:
  - **`boing_simulateTransaction`** with a valid signed tx hex from the wallet or SDK, **or**
  - Wallet **`boing_sendTransaction`** which signs and simulates internally ([BOING-EXPRESS-WALLET.md](BOING-EXPRESS-WALLET.md)).
- **Unsigned calldata simulation:** **`boing_simulateContractCall`** is implemented on current **`boing-node`** ([RPC-API-SPEC.md](RPC-API-SPEC.md)); **`boing-sdk`** **`simulateContractCall`**. Use **`probeBoingRpcCapabilities`** / **`boing_rpcSupportedMethods`** before wiring **`REACT_APP_BOING_RPC_UNSIGNED_SIMULATE_METHOD`** on older RPC endpoints. Roadmap: [PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md](PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md) §1.
- Use simulation’s `suggested_access_list` and merge with `mergeAccessListWithSimulation` / `accessListFromSimulation` in `boing-sdk` when building txs yourself.
- For **reference-style `ContractCall` calldata** (selector low byte + 32-byte words — Boing-defined, not Solidity ABI), `boing-sdk` exposes **`encodeBoingCallTyped`**, **`encodeBoingCallFromAbiArgs`**, and **`BoingReferenceCallDescriptors`** / **`encodeBoingCallFromDescriptor`** in `callAbi.ts` (same on-wire bytes as fixed-width helpers in `referenceToken.ts`, `referenceNft.ts`, and `nativeAmm.ts`). **Exception:** reference NFT **`mint_batch` (`0x06`)** is variable-length (`96+64n`, n≤500 on template v3) — use **`encodeReferenceMintBatchCalldata`** / **`encodeReferenceMintBatchCalldataHex`** only; do **not** encode it through `BoingReferenceCallDescriptors`. One wallet approval signs one consensus `ContractCall` (not JSON-RPC HTTP batching). Poll receipts with Express **`tx_id`** (`Transaction::id()`), not mempool `"ok"`.

### Native constant-product swap (Boing VM)

For **chain 6913** swaps against the **in-ledger** constant-product pool (not a foreign-chain router/factory deployment):

- **Accounts are 32-byte** Boing `AccountId`s (`0x` + 64 hex). Do not treat them as 20-byte contract addresses or feed them into tooling that assumes that shape.
- **Pool id:** Prefer **`fetchNativeDexIntegrationDefaults(client)`** from **`boing-sdk`** — it uses **`end_user.canonical_native_cp_pool`** from the node when set (**`BOING_CANONICAL_NATIVE_CP_POOL`**), else your overrides. Historical embedded **6913** constants apply only when network info is omitted (offline). A live RPC with null canonical fields means the hosted chain has not published a pool. See [RPC-API-SPEC.md](RPC-API-SPEC.md) § Native constant-product AMM and [OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md](OPS-CANONICAL-TESTNET-NATIVE-AMM-POOL.md) for rotations.
- Build **`contract_call`** with **`calldata`** per [NATIVE-AMM-CALLDATA.md](NATIVE-AMM-CALLDATA.md) and an explicit **`access_list`** (`read` / `write`: signer + pool for the current MVP bytecode).
- **Pre-flight:** either rely on **`boing_sendTransaction`** (wallet may simulate internally), or follow **boing.finance** / **`boing-sdk`** pattern: **`boing_signTransaction`** → **`boing_simulateTransaction`**; if **`access_list_covers_suggestion`** is `false`, merge **`suggested_access_list`** and **sign again** (users may see a second approval in the extension).
- **Reserves:** read pool storage via **`boing_getContractStorage`** using keys from the native AMM spec (`boing-sdk`: **`fetchNativeConstantProductReserves`**, **`NATIVE_CONSTANT_PRODUCT_RESERVE_A_KEY_HEX`**, **`NATIVE_CONSTANT_PRODUCT_RESERVE_B_KEY_HEX`**), or your indexer once the pool emits logs.
- **Regression reference:** `cargo test -p boing-node --test native_amm_rpc_happy_path` (deploy → add liquidity → swap over JSON-RPC).
- **Browser smoke:** [NATIVE-AMM-INTEGRATION-CHECKLIST.md](NATIVE-AMM-INTEGRATION-CHECKLIST.md) (Boing Express + boing.finance).

### Native DEX: defaults, directory logs, injected wallet

- **One discovery facade:** **`createNativeDexDiscovery(client, { overrides?, directoryBaseUrl?, useProcessEnvOverrides? })`** picks the best pool source (**L1 `boing_listDexPools` → HTTP Worker directory → none**), exposes **`collectAllPools`**, directory snapshot / resolve helpers, and merged defaults. Prefer this over calling the layered helpers directly. Env directory base: **`BOING_NATIVE_DEX_DIRECTORY_BASE_URL`** (also `VITE_` / `REACT_APP_` variants) via **`readNativeDexDirectoryBaseUrlFromProcessEnv`**.
- **TS starter:** [examples/boing-dapp-starter](../examples/boing-dapp-starter/) — `npm start` runs preflight + discovery against **`BOING_RPC_URL`** (default public testnet).
- **RPC-published addresses:** Operators can set **`BOING_CANONICAL_NATIVE_*`** on nodes so **`boing_getNetworkInfo`**.**`end_user`** carries pool, factory, multihop router, ledger routers v2/v3, LP vault, and LP share token ids (see [RPC-API-SPEC.md](RPC-API-SPEC.md) env table). Clients avoid hardcoding when pointed at that RPC ([RUNBOOK.md](RUNBOOK.md)).
- **One SDK merge:** **`mergeNativeDexIntegrationDefaults(networkInfo, overrides?)`** or **`fetchNativeDexIntegrationDefaults(client, overrides?)`** returns **`nativeCpPoolAccountHex`**, **`nativeDexFactoryAccountHex`**, **`nativeDexMultihopSwapRouterAccountHex`**, **`nativeDexLedgerRouterV2AccountHex`**, **`nativeDexLedgerRouterV3AccountHex`**, **`nativeAmmLpVaultAccountHex`**, **`nativeLpShareTokenAccountHex`**, each with a matching **`*Source`** (`rpc_end_user` | `sdk_testnet_embedded` | `override` | `none`) for UI badges and calldata builders. On chain **6913**, embedded fallbacks match [`scripts/canonical-testnet-dex-predicted.json`](../scripts/canonical-testnet-dex-predicted.json) when the node omits hints.
- **Process env overrides (CRA / Vite / Node):** **`buildNativeDexIntegrationOverridesFromProcessEnv()`** collects **`REACT_APP_*` / `VITE_*` / `BOING_*`** keys (pool, factory, **`REACT_APP_BOING_NATIVE_VM_SWAP_ROUTER`**, ledger v2/v3, vault, share) into a **`NativeDexIntegrationOverrides`** object — pass as the second argument to **`fetchNativeDexIntegrationDefaults`**.
- **Indexer-style `register_pair` scan:** **`fetchNativeDexFactoryRegisterLogs(client, { factoryAccountHex, fromBlock, toBlock })`** wraps chunked **`boing_getLogs`** + **`tryParseNativeDexFactoryRegisterRpcLogEntry`** ([NATIVE-DEX-FACTORY.md](NATIVE-DEX-FACTORY.md)).
- **Directory snapshot (Boing RPC only):** **`fetchNativeDexDirectorySnapshot(client, { overrides?, registerLogs?: { fromBlock, toBlock? } })`** returns merged defaults, factory **`pairs_count`** from storage when the factory is known, and optional parsed register logs for that block range. Use **`pickNativeDexPoolFromRegisterLogs(logs, tokenA, tokenB)`** or **`resolveNativeDexPoolForTokens(client, tokenA, tokenB, { kind: 'logs' | 'simulate' | 'auto', … })`** to map a token pair to a pool without any foreign-chain RPC ([NATIVE-DEX-FACTORY.md](NATIVE-DEX-FACTORY.md)). Indexers can use **`suggestNativeDexRegisterLogCatchUpRange({ headHeight, lastScannedBlockInclusive })`** to plan the next **`boing_getLogs`** chunk.
- **Materialized pool list (HTTP Worker, optional):** hosted **`GET /v1/directory/pools`** over the last indexer sync is **not** Boing JSON-RPC — use **`boing-sdk`** **`fetchNativeDexDirectoryMeta`**, **`fetchNativeDexDirectoryPoolsPage`**, **`collectAllNativeDexDirectoryPools`** ([`nativeDexDirectoryApi.ts`](../boing-sdk/src/nativeDexDirectoryApi.ts)). Point **`REACT_APP_BOING_NATIVE_DEX_DIRECTORY_BASE_URL`** (or equivalent) at that Worker **origin** when the Pools UI needs server-driven pagination; merge rows with full indexer stats by **`poolHex`** ([HANDOFF-DEPENDENT-PROJECTS.md](HANDOFF-DEPENDENT-PROJECTS.md) §2, [HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md](HANDOFF_NATIVE_DEX_DIRECTORY_R2_AND_CHAIN.md) §4, [RPC-API-SPEC.md](RPC-API-SPEC.md) § Native DEX directory). **LP positions, vault→pool without static env maps, and receipt-level history** are protocol/indexer work — [PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md](PROTOCOL_NATIVE_DEX_RPC_AND_INDEXING_ROADMAP.md) §2–§3.
- **Routing + quote aggregation (off-chain):** **`hydrateCpPoolVenuesFromRpc`**, **`rankDirectCpPools`**, **`findBestCpRoutes`** / **`findBestCpRoute`**, **`quoteCpEvenSplitAcrossDirectPools`**, and **`fetchCpRoutingFromDirectoryLogs`** (`nativeDexRouting.ts`) — constant-product math and path enumeration over Boing pools; not a CEX matching engine. Combine with **`encodeNativeDexSwap3RouterCalldata128`** / multihop encoders to submit the winning path ([BOING-NATIVE-DEX-CAPABILITY.md](BOING-NATIVE-DEX-CAPABILITY.md)).
- **Multihop router env naming:** **`CANONICAL_BOING_TESTNET_NATIVE_DEX_MULTIHOP_SWAP_ROUTER_HEX`** in **`boing-sdk`** is the same **`AccountId`** as **`REACT_APP_BOING_NATIVE_VM_SWAP_ROUTER`** (or equivalent) in **boing.finance** `contracts.js` — one constant, two names; document both in operator runbooks.
- **LP vault product gating:** **`fetchNativeAmmLpVaultProductReadiness`** (`nativeAmmLpVault.ts`) — see [NATIVE-AMM-LP-VAULT.md](NATIVE-AMM-LP-VAULT.md) § dApp readiness probe. Optional **`REACT_APP_*`** flag remains valid for forcing “coming soon” without RPC.
- **Friction copy + preflight:** **`formatBoingNativeDexNotEvmDisclaimer`**, **`describeNativeDexDefaultGaps`**, **`assertBoingNativeDexToolkitRpc`**, **`formatNativeDexToolkitPreflightForUi`**, **`buildNativeCpPoolSwapExpressTx`** (single-pool **`swap`**), **`buildNativeDexMultihopSwapExpressTxFromRoute128`** / **`buildNativeDexMultihopSwapExpressTxFromRoute160`** (optional **`includeVenueTokenAccounts`** for token **`CALL`** access lists), **`applyNativeDexMultihopSimulationToContractCallTx`** (widen lists after **`boing_simulateTransaction`**) (`nativeDexSeamless.ts`) bundle onboarding text, RPC capability checks, and one-shot **`contract_call`** payloads for **`boing_sendTransaction`**. Pair directory → routes: **`fetchCpRoutingFromDirectoryLogs`**, **`pickFirstMultihopCpRoute`**, **`uniqueSortedTokenHex32FromCpRoute`** (`nativeDexRouting.ts`).
- **Injected provider glue:** **`getInjectedEip1193Provider()`** (prefers **`window.boing`**, then **`window.ethereum`**), **`providerSupportsBoingNativeRpc`**, **`boingSendTransaction`**, **`requestAccounts`**, **`readChainIdHex`**, **`connectInjectedBoingWallet`**, **`mapInjectedProviderErrorToUiMessage`** — thin wrappers over **`boing_*`** / **`eth_*`** methods so multi-wallet UIs stay small. **`explainEthSendTransactionInsufficientForBoingNativeCall`** documents why generic **`eth_sendTransaction`**-only wallets are a poor fit for Boing **`contract_call`** (32-byte ids + access lists); prefer Boing Express or server-side **`boing-sdk`** signing.

---

## 5. Submit transactions

| Context | Recommended API |
|---------|-----------------|
| Browser + Boing Express | `provider.request({ method: 'boing_sendTransaction', params: [txObject] })` |
| Node / backend / tests | `boing-sdk`: `submitTransferWithSimulationRetry` / `submitContractCallWithSimulationRetry` / `submitDeployWithPurposeFlow`, or manual `signTransactionInput` → `submitTransaction(hex)` |
| Hardware / external signer | Build bincode per [BOING-SIGNED-TRANSACTION-ENCODING.md](BOING-SIGNED-TRANSACTION-ENCODING.md), sign Ed25519 over `signableTransactionHash` |

**Tutorial package (SDK + node only):** [examples/native-boing-tutorial](../examples/native-boing-tutorial/).

Contract deploys from dApps must use **purpose-bearing** deploy types (`contract_deploy_purpose` / `contract_deploy_meta`); bare `contract_deploy` is rejected from injection so QA declarations are explicit.

**`contract_deploy_meta` convenience:** Boing Express treats **`purpose_category` as optional** when **`asset_name` and/or `asset_symbol`** are set — it defaults to **`token`**. You still need an explicit `purpose_category` for metadata-free deploys (use `contract_deploy_purpose`) or when the category must differ (e.g. tooling with a display name). Other wallets may require the field; set it explicitly for maximum compatibility.

### Form parity with EVM deploy UIs

To avoid asking end users for **raw bytecode**, pin **ops-approved** native programs (fungible + NFT) and only expose **name / symbol / supply** (and similar) in the main flow. Use **`boing-sdk`** **`buildContractDeployMetaTx`** and **`resolveReferenceFungibleTemplateBytecodeHex`** (embedded default; optional env override `BOING_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX`, `VITE_…`, `REACT_APP_…`). For the **secured** fungible (`0xFD` init + runtime), use **`resolveReferenceFungibleSecuredTemplateBytecodeHex`** / **`buildReferenceFungibleSecuredDeployMetaTx`** and env **`BOING_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX`** (plus `VITE_` / `REACT_APP_` variants). Pass **`nativeTokenSecurity`** on that builder to encode enterprise toggles into init storage on-chain; add **`chainContext: { chainHeight }`** (from `boing_chainHeight`) and **`securedTemplateVersion: 'v3'`** when **`timelock`** is enabled (v3 needs Blake3 active: `hashedTemplatesDeployable`; the SDK refuses timelock on the v1/v2 runtime), and **`mintFirstTotalSupplyWei`** when using **`maxWalletPercentage`**. Full checklist: [BOING-CANONICAL-DEPLOY-ARTIFACTS.md](BOING-CANONICAL-DEPLOY-ARTIFACTS.md).

### One wizard, two backends (EVM vs native Boing)

Multi-chain launchers (same steps: **basics → network → review → deploy**) should **branch only at submit**:

| Wizard step | EVM (MetaMask-style) | Native Boing (Boing Express) |
|-------------|----------------------|------------------------------|
| **Network** | `eth_chainId` / CAIP id | `boing_chainId` or `eth_chainId`; **`isBoingTestnetChainId(...)`** in **`boing-sdk`** (`chainIds.ts`) matches **6913** / **`0x1b01`** ([TESTNET.md](TESTNET.md)). Prefer **`boing_getNetworkInfo`**.`chain_id` when you already use JSON-RPC. |
| **Token form** | Name, symbol, supply → factory/constructor | **Same visible fields** (no supply in pinned template’s first tx — admin **`mint_first`** after deploy per [BOING-REFERENCE-TOKEN.md](BOING-REFERENCE-TOKEN.md)). |
| **Build deploy payload** | ABI-encoded constructor + factory | **One call:** **`buildReferenceFungibleDeployMetaTx({ assetName, assetSymbol })`** — bundles **`resolveReferenceFungibleTemplateBytecodeHex`** + **`buildContractDeployMetaTx`**. **Secured** default: **`buildReferenceFungibleSecuredDeployMetaTx`**. NFT collections: **`buildReferenceNftCollectionDeployMetaTx`** (requires env or **`bytecodeHexOverride`**). |
| **Review / QA** | Simulation / gas | **`preflightContractDeployMetaWithUi(client, tx)`** or **`buildAndPreflightReferenceFungibleDeploy(client, { assetName, assetSymbol })`** — runs **`boing_qaCheck`** and returns **`{ qa, ui }`** with **`ui.headline`**, **`ui.detail`**, **`ui.readyToSign`**, **`ui.tone`** for banners and primary-button state. Lower-level: **`preflightContractDeployMetaQa`** + **`describeContractDeployMetaQaResponse(qa)`**. Handle **`unsure`** like pool acknowledgement ([QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md)). |
| **Submit** | `eth_sendTransaction` | **`boing_sendTransaction`** with the **`contract_deploy_meta`** object (no bincode in the browser). |

**Minimal browser sequence (fungible):**

```ts
import {
  buildAndPreflightReferenceFungibleDeploy,
  createClient,
} from '@boing-network/boing-sdk';

// Public RPC: set maxRetries (default 0). Cloudflare may return HTTP 429.
const client = createClient({
  baseUrl: rpcUrl,
  maxRetries: 3,
});
const { tx, ui } = await buildAndPreflightReferenceFungibleDeploy(client, {
  assetName: values.name,
  assetSymbol: values.symbol,
});

if (!ui.readyToSign) {
  // reject: show ui.headline + ui.detail (includes rule / message when present)
  return;
}
if (ui.tone === 'warning') {
  // unsure: explain community QA pool (ui.detail) before sign
}

await provider.request({ method: 'boing_sendTransaction', params: [tx] });
```

**Equivalent (manual build + preflight):** `buildReferenceFungibleDeployMetaTx` → `preflightContractDeployMetaWithUi(client, tx)` or `preflightContractDeployMetaQa` + `describeContractDeployMetaQaResponse`.

Keep **paste bytecode** / **description_hash** under **Advanced** only — same mental model as EVM “custom bytecode” toggles.

### Linked NFT collection ↔ fungible token (enforced)

Official pairs use the **on-chain** registry (not display-only metadata). On public testnet, pin registry AccountId **`0xf704485ad29f56bb6516ac822fcf9ca8fcb6c4266e22c9ed7f9c6908668655dd`** (v2; `CANONICAL_BOING_TESTNET_LINKED_NFT_TOKEN_REGISTRY_HEX`, or env `*_BOING_LINKED_NFT_TOKEN_REGISTRY`). Flow: deploy NFT + token with `0xFD` init code that runs **`claim_self`** (SDK **`buildLinkedNftTokenClaimSelfInitSnippetHex`**), so the creator is the claimer from the deploy tx → **`register_link`** (SDK **`buildLinkedNftTokenRegisterFlowTxs`** with `includeClaims: false`). `claim_asset` only works for the deployer recorded when v2 was deployed (assets that existed before). Selectors **`0xE0`–`0xE8`**, CREATE2 salt **`BOING_NFT_TOKEN_LINK_REG_V2`**, many-to-many and mutable. Full layout: [BOING-LINKED-NFT-TOKEN.md](BOING-LINKED-NFT-TOKEN.md).

### Builder attestation (on-chain signal)

Optional **builder signal** for a (collection, token) pair — separate registry and claimer state from companions. Companions remain project structure authority; attestation does not create or replace a companion edge. On public testnet, pin AccountId **`0x734077a9f926077d39e84ec278b77b7b600c840f7101809646d8797a6a9e1816`** (`CANONICAL_BOING_TESTNET_BUILDER_ATTESTATION_REGISTRY_HEX`, or env `*_BOING_BUILDER_ATTESTATION_REGISTRY`). Flow: prefer companions linked (app policy) → **`claim_asset`** on both sides of **this** registry → **`attest`** (SDK **`buildBuilderAttestationAttestFlowTxs`**). Selectors **`0xE0`–`0xE6`**, CREATE2 salt **`BOING_BUILDER_ATTEST_REG_V1`**. Soft wallet-signed JSON proofs are **not** network authority. Full layout: [BOING-BUILDER-ATTESTATION.md](BOING-BUILDER-ATTESTATION.md).

---

## 6. Auth / “login”

- Use **`boing_signMessage`** with params **`[message, address]`** (or the `personal_sign` alias). Boing Express signs **Ed25519(BLAKE3(message bytes))**: UTF-8 bytes for text, raw bytes for a `0x`-hex string. The result is `0x` + 128 hex. The account id is the Ed25519 public key, so the backend verifies with `ed25519.verify(sig, blake3(utf8(message)), hexToBytes(address))`.
- Put a single-use, short-lived server nonce in the message and mark it used on success. Reference implementation: `website/functions/api/portal/auth/nonce.js` + `sign-in.js` + `_lib/boingSignature.js`. Walkthrough with client and server code: [docs.boing.network/developers/build-a-game](https://docs.boing.network/developers/build-a-game/#3-sign-in-with-boing-prove-wallet-ownership).

---

## 7. Errors and UX

- **Locked wallet:** extension should return a clear error; dApp should prompt “Unlock Boing Express”.
- **User reject:** treat like any wallet rejection; do not show “wrong network” for a signing refusal.
- **QA / mempool / pool:** use numeric JSON-RPC `code` and structured `data` as in [BOING-RPC-ERROR-CODES-FOR-DAPPS.md](BOING-RPC-ERROR-CODES-FOR-DAPPS.md). In TypeScript, `explainBoingRpcError(e)` from `@boing-network/boing-sdk` gives short user-facing text.

---

## 8. Optional: EIP-6963 capability hints (track W3)

[EIP-6963](https://eips.ethereum.org/EIPS/eip-6963) `info` objects today include `uuid`, `name`, `rdns`, `icon`. Wallets **may** extend discovery with a **namespaced** vendor object (see the concrete `boing` example in [BOING-EXPRESS-WALLET.md](BOING-EXPRESS-WALLET.md#eip-6963-optional-multi-wallet-discovery)). Until that is widely adopted, probe with `boing_chainHeight` or read wallet docs. Prefer **not** calling signing RPCs with dummy payloads to detect support.

---

## References

- [boing-sdk README](../boing-sdk/README.md) — RPC client, `callAbi.ts`, calldata helpers, submit flows  
- [BOING-LINKED-NFT-TOKEN.md](BOING-LINKED-NFT-TOKEN.md) — enforced NFT↔token registry (live testnet AccountId)  
- [BOING-BUILDER-ATTESTATION.md](BOING-BUILDER-ATTESTATION.md) — on-chain builder attestation registry (live testnet AccountId)  
- [BOING-VM-CAPABILITY-PARITY-ROADMAP.md](BOING-VM-CAPABILITY-PARITY-ROADMAP.md) — Phase 1 tracks P / W / E  
- [RPC-API-SPEC.md](RPC-API-SPEC.md)  
- [QUALITY-ASSURANCE-NETWORK.md](QUALITY-ASSURANCE-NETWORK.md)  
- [BOING-RPC-ERROR-CODES-FOR-DAPPS.md](BOING-RPC-ERROR-CODES-FOR-DAPPS.md)  
