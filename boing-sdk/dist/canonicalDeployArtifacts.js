/**
 * Versioning + tx-object helpers for **pinned** native Boing deploys (form-parity with EVM apps).
 *
 * See `docs/BOING-CANONICAL-DEPLOY-ARTIFACTS.md`. **Fungible** and **NFT collection** templates ship a
 * pinned default in this package (`DEFAULT_REFERENCE_*`); env vars still override when set.
 */
import { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX } from './defaultNativeDexV2BytecodeHex.js';
import { DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX } from './defaultReferenceFungibleSecuredTemplateBytecodeHex.js';
import { DEFAULT_REFERENCE_NFT_COLLECTION_TEMPLATE_BYTECODE_HEX } from './defaultReferenceNftCollectionTemplateBytecodeHex.js';
import { descriptionHashHexFromNativeTokenSecurity, } from './nativeTokenSecurity.js';
import { buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity } from './referenceFungibleSecuredDeployBytecode.js';
import { boingTokenBytecodeHex, boingTokenDeployBytecodeHex } from './boingToken.js';
/** Logical id for the fungible template line item (docs + telemetry). */
export const REFERENCE_FUNGIBLE_TEMPLATE_ARTIFACT_ID = 'boing.reference_fungible.v0';
/**
 * Template version of the pinned default (`resolveReferenceFungibleTemplateBytecodeHex`). Bump when the
 * default pinned hex in this package changes. `'4'`: reference fungible v4 (v2 layout with approve /
 * transfer_from; every rejected call fails the transaction). Up to 0.6.0 the default was the retired
 * v1 template (self-transfer mint bug, audit #61 item 24).
 */
export const REFERENCE_FUNGIBLE_TEMPLATE_VERSION = '4';
/** Logical id for the secured fungible template (`0xFD` init + runtime toggles). */
export const REFERENCE_FUNGIBLE_SECURED_TEMPLATE_ARTIFACT_ID = 'boing.reference_fungible_secured.v0';
/** Bump when default pinned secured hex in this package changes. */
export const REFERENCE_FUNGIBLE_SECURED_TEMPLATE_VERSION = '2';
/** Logical id for the NFT collection template. */
export const REFERENCE_NFT_COLLECTION_TEMPLATE_ARTIFACT_ID = 'boing.reference_nft_collection.v0';
/** Matches `reference_nft_collection_template_bytecode()` in `boing-execution` (regenerate via `dump_reference_token_artifacts`). */
export const REFERENCE_NFT_COLLECTION_TEMPLATE_VERSION = '3';
const DEFAULT_NFT_COLLECTION_ENV_KEYS = [
    'BOING_REFERENCE_NFT_COLLECTION_TEMPLATE_BYTECODE_HEX',
    'VITE_BOING_REFERENCE_NFT_COLLECTION_TEMPLATE_BYTECODE_HEX',
    'REACT_APP_BOING_REFERENCE_NFT_COLLECTION_TEMPLATE_BYTECODE_HEX',
];
const DEFAULT_FUNGIBLE_ENV_KEYS = [
    'BOING_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX',
    'VITE_BOING_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX',
    'REACT_APP_BOING_REFERENCE_FUNGIBLE_TEMPLATE_BYTECODE_HEX',
];
const DEFAULT_FUNGIBLE_SECURED_ENV_KEYS = [
    'BOING_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX',
    'VITE_BOING_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX',
    'REACT_APP_BOING_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX',
];
function readProcessEnv(name) {
    try {
        const proc = globalThis.process;
        if (proc?.env && typeof proc.env[name] === 'string') {
            const v = proc.env[name]?.trim();
            return v || undefined;
        }
    }
    catch {
        /* ignore */
    }
    return undefined;
}
/**
 * Normalize hex for wallet RPC payloads (`0x` prefix). Use for deploy bytecode or `description_hash`.
 */
export function ensure0xHex(hex) {
    const t = hex.trim();
    if (!t) {
        throw new Error('ensure0xHex: empty hex');
    }
    const prefixed = t.startsWith('0x') || t.startsWith('0X') ? t : `0x${t}`;
    return prefixed;
}
/**
 * Resolve pinned fungible template bytecode: explicit override → known env keys → embedded default
 * (`DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX`, reference fungible v4).
 */
export function resolveReferenceFungibleTemplateBytecodeHex(opts) {
    if (opts?.explicitHex?.trim()) {
        return ensure0xHex(opts.explicitHex);
    }
    for (const k of DEFAULT_FUNGIBLE_ENV_KEYS) {
        const v = readProcessEnv(k);
        if (v)
            return ensure0xHex(v);
    }
    if (opts?.extraEnvKeys) {
        for (const k of opts.extraEnvKeys) {
            const v = readProcessEnv(k);
            if (v)
                return ensure0xHex(v);
        }
    }
    return ensure0xHex(DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V4_BYTECODE_HEX);
}
/**
 * Resolve pinned **secured** fungible deploy bytecode (`0xFD` init + runtime): explicit → env → embedded default.
 */
export function resolveReferenceFungibleSecuredTemplateBytecodeHex(opts) {
    if (opts?.explicitHex?.trim()) {
        return ensure0xHex(opts.explicitHex);
    }
    for (const k of DEFAULT_FUNGIBLE_SECURED_ENV_KEYS) {
        const v = readProcessEnv(k);
        if (v)
            return ensure0xHex(v);
    }
    if (opts?.extraEnvKeys) {
        for (const k of opts.extraEnvKeys) {
            const v = readProcessEnv(k);
            if (v)
                return ensure0xHex(v);
        }
    }
    return ensure0xHex(DEFAULT_REFERENCE_FUNGIBLE_SECURED_TEMPLATE_BYTECODE_HEX);
}
/**
 * Resolve pinned **reference NFT collection** template bytecode (explicit → env → embedded default,
 * same pattern as {@link resolveReferenceFungibleTemplateBytecodeHex}).
 */
export function resolveReferenceNftCollectionTemplateBytecodeHex(opts) {
    if (opts?.explicitHex?.trim()) {
        return ensure0xHex(opts.explicitHex);
    }
    for (const k of DEFAULT_NFT_COLLECTION_ENV_KEYS) {
        const v = readProcessEnv(k);
        if (v)
            return ensure0xHex(v);
    }
    if (opts?.extraEnvKeys) {
        for (const k of opts.extraEnvKeys) {
            const v = readProcessEnv(k);
            if (v)
                return ensure0xHex(v);
        }
    }
    return ensure0xHex(DEFAULT_REFERENCE_NFT_COLLECTION_TEMPLATE_BYTECODE_HEX);
}
/**
 * Build a **`contract_deploy_meta`** object for `boing_sendTransaction` / `boing_signTransaction`.
 */
export function buildContractDeployMetaTx(input) {
    const name = input.assetName.trim();
    const sym = input.assetSymbol.trim().toUpperCase();
    if (!name) {
        throw new Error('buildContractDeployMetaTx: assetName required');
    }
    if (!sym) {
        throw new Error('buildContractDeployMetaTx: assetSymbol required');
    }
    const bytecode = ensure0xHex(input.bytecodeHex);
    const purpose_category = (input.purposeCategory ?? 'token').trim();
    const out = {
        type: 'contract_deploy_meta',
        bytecode,
        purpose_category,
        asset_name: name,
        asset_symbol: sym,
    };
    const dh = input.descriptionHashHex?.trim();
    if (dh) {
        out.description_hash = ensure0xHex(dh);
    }
    const salt = input.create2SaltHex?.trim();
    if (salt) {
        out.create2_salt = ensure0xHex(salt);
    }
    return out;
}
/** Reference fungible version whose runtime is exactly `hex`, if it is v2, v4 or v5. */
function referenceFungibleVersionOfRuntime(hex) {
    const h = ensure0xHex(hex).toLowerCase();
    for (const v of [4, 5, 2]) {
        if (boingTokenBytecodeHex(v) === h)
            return v;
    }
    return null;
}
/**
 * **One call** for wizard-style **Deploy token** on Boing: resolve pinned fungible bytecode + build **`contract_deploy_meta`**.
 * Pass the result to **`boing_sendTransaction`** / **`boing_signTransaction`** (Boing Express).
 */
export function buildReferenceFungibleDeployMetaTx(input) {
    let bytecodeHex = input.bytecodeHexOverride?.trim()
        ? ensure0xHex(input.bytecodeHexOverride)
        : resolveReferenceFungibleTemplateBytecodeHex({ extraEnvKeys: input.extraEnvKeys });
    // A bare v2/v4/v5 runtime would make whoever calls the new token first its admin (v2/v4), or leave it
    // with no admin (v5). Wrap it in the init that makes the deployer admin inside the deploy (audit
    // 2026-12-13, M1). Other bytecode (custom overrides, env pins of other templates) is deployed as given.
    const version = input.bytecodeHexOverride?.trim() ? null : referenceFungibleVersionOfRuntime(bytecodeHex);
    if (version != null) {
        bytecodeHex = boingTokenDeployBytecodeHex({
            version,
            initialSupply: input.initialSupply ?? 0n,
            mintToHex: input.mintToHex ?? null,
        });
    }
    else if ((input.initialSupply ?? 0n) > 0n) {
        throw new Error('initialSupply needs the pinned reference fungible template (no bytecodeHexOverride)');
    }
    const explicitDh = input.descriptionHashHex?.trim();
    const securityDh = !explicitDh && input.nativeTokenSecurity
        ? descriptionHashHexFromNativeTokenSecurity(input.nativeTokenSecurity)
        : undefined;
    return buildContractDeployMetaTx({
        bytecodeHex,
        assetName: input.assetName,
        assetSymbol: input.assetSymbol,
        purposeCategory: input.purposeCategory,
        descriptionHashHex: explicitDh || securityDh,
    });
}
/**
 * Same as {@link buildReferenceFungibleDeployMetaTx} but uses the secured fungible template.
 * When **`nativeTokenSecurity`** is passed, bytecode is built so wizard toggles map to on-chain
 * `reference_fungible_secured` init storage (not only `description_hash`). When omitted, uses the
 * pinned default secured template (flags off).
 */
export function buildReferenceFungibleSecuredDeployMetaTx(input) {
    const bytecodeHex = input.bytecodeHexOverride?.trim()
        ? ensure0xHex(input.bytecodeHexOverride)
        : input.nativeTokenSecurity !== undefined
            ? buildReferenceFungibleSecuredDeployBytecodeHexFromNativeTokenSecurity(input.nativeTokenSecurity, {
                chainHeight: input.chainContext?.chainHeight,
                mintFirstTotalSupplyWei: input.mintFirstTotalSupplyWei,
                securedTemplateVersion: input.securedTemplateVersion,
            })
            : resolveReferenceFungibleSecuredTemplateBytecodeHex({ extraEnvKeys: input.extraEnvKeys });
    const explicitDh = input.descriptionHashHex?.trim();
    const securityDh = !explicitDh && input.nativeTokenSecurity
        ? descriptionHashHexFromNativeTokenSecurity(input.nativeTokenSecurity)
        : undefined;
    return buildContractDeployMetaTx({
        bytecodeHex,
        assetName: input.assetName,
        assetSymbol: input.assetSymbol,
        purposeCategory: input.purposeCategory,
        descriptionHashHex: explicitDh || securityDh,
    });
}
/**
 * **One call** for **native NFT collection** deploy meta tx. Bytecode: **`bytecodeHexOverride`** if set,
 * else env keys (see {@link resolveReferenceNftCollectionTemplateBytecodeHex}), else the SDK embedded default.
 */
export function buildReferenceNftCollectionDeployMetaTx(input) {
    const bytecodeHex = input.bytecodeHexOverride?.trim()
        ? ensure0xHex(input.bytecodeHexOverride)
        : resolveReferenceNftCollectionTemplateBytecodeHex({ extraEnvKeys: input.extraEnvKeys });
    return buildContractDeployMetaTx({
        bytecodeHex,
        assetName: input.collectionName,
        assetSymbol: input.collectionSymbol,
        purposeCategory: input.purposeCategory ?? 'nft',
        descriptionHashHex: input.descriptionHashHex,
    });
}
const DEFAULT_NATIVE_AMM_POOL_ENV_KEYS = [
    'BOING_NATIVE_AMM_BYTECODE_HEX',
    'VITE_BOING_NATIVE_AMM_BYTECODE_HEX',
    'REACT_APP_BOING_NATIVE_AMM_BYTECODE_HEX',
];
/**
 * Resolve **native constant-product pool** bytecode from override or env (same keys as
 * [examples/native-boing-tutorial](../examples/native-boing-tutorial/) **`BOING_NATIVE_AMM_BYTECODE_HEX`**).
 */
export function resolveNativeConstantProductPoolBytecodeHex(opts) {
    if (opts?.explicitHex?.trim()) {
        return ensure0xHex(opts.explicitHex);
    }
    for (const k of DEFAULT_NATIVE_AMM_POOL_ENV_KEYS) {
        const v = readProcessEnv(k);
        if (v)
            return ensure0xHex(v);
    }
    if (opts?.extraEnvKeys) {
        for (const k of opts.extraEnvKeys) {
            const v = readProcessEnv(k);
            if (v)
                return ensure0xHex(v);
        }
    }
    return undefined;
}
/**
 * **One call** for **native CP pool** **`contract_deploy_meta`**: pinned bytecode from env or override,
 * **`purpose_category`** default **`dapp`**, then the same Express shape as token/NFT deploys.
 */
export function buildNativeConstantProductPoolDeployMetaTx(input) {
    const bytecodeHex = input.bytecodeHexOverride?.trim()
        ? ensure0xHex(input.bytecodeHexOverride)
        : resolveNativeConstantProductPoolBytecodeHex({ extraEnvKeys: input.extraEnvKeys });
    if (!bytecodeHex) {
        throw new Error('buildNativeConstantProductPoolDeployMetaTx: no pool bytecode — set BOING_NATIVE_AMM_BYTECODE_HEX (or VITE_/REACT_APP_ variant), or pass bytecodeHexOverride');
    }
    const name = (input.poolLabel ?? 'Native CP Pool').trim();
    const sym = (input.poolSymbol ?? 'POOL').trim().toUpperCase();
    if (!name) {
        throw new Error('buildNativeConstantProductPoolDeployMetaTx: poolLabel required when set to empty');
    }
    if (!sym) {
        throw new Error('buildNativeConstantProductPoolDeployMetaTx: poolSymbol required when set to empty');
    }
    return buildContractDeployMetaTx({
        bytecodeHex,
        assetName: name,
        assetSymbol: sym,
        purposeCategory: input.purposeCategory ?? 'dapp',
        descriptionHashHex: input.descriptionHashHex,
    });
}
