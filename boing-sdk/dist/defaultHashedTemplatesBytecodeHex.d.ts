/** Reference fungible v5: v4 semantics, hashed balance + allowance keys (fixes GHSA-rc7f-6m44-f4j9). */
export declare const DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX: `0x${string}`;
/** wBOING v2: wBOING with fungible v5 keys. */
export declare const WRAPPED_BOING_V2_BYTECODE_HEX: `0x${string}`;
/** Secured fungible v3 runtime (fixes GHSA-2774-c9f3-w5xh). */
export declare const DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX: `0x${string}`;
/** Secured fungible v3 deploy payload with the pinned default config. */
export declare const DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_PINNED_DEPLOY_BYTECODE_HEX: `0x${string}`;
/** LP share token v3 (hashed balances; fixes the minter-overwrite variant of GHSA-93wf-cgv7-7rw6). */
export declare const NATIVE_LP_SHARE_TOKEN_V3_BYTECODE_HEX: `0x${string}`;
/** LP vault v4 init tail: deploy payload = `0xfd || 0x7f pool || 0x7f token_a || 0x7f token_b || tail` (fixes GHSA-93wf-cgv7-7rw6). */
export declare const NATIVE_LP_VAULT_V4_INIT_TAIL_HEX: `0x${string}`;
/** CREATE2 salt for LP vault v4. */
export declare const NATIVE_LP_VAULT_V4_CREATE2_SALT_HEX: `0x${string}`;
/** Multi-token v2 deploy payload (hashed balance keys). */
export declare const REFERENCE_MULTI_TOKEN_V2_DEPLOY_BYTECODE_HEX: `0x${string}`;
/** Soulbound items v2 deploy payload (hashed balance keys). */
export declare const REFERENCE_SOULBOUND_ITEMS_V2_DEPLOY_BYTECODE_HEX: `0x${string}`;
/** Reference NFT collection v5 deploy payload (`0xFD` init: admin = deployer; hashed per-token keys). */
export declare const DEFAULT_REFERENCE_NFT_V5_DEPLOY_BYTECODE_HEX: `0x${string}`;
/** Reference NFT collection v5 installed runtime (identity for indexers / explorers). */
export declare const DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX: `0x${string}`;
/** Interface registry v2 (hashed claimer and record keys; CREATE2 salt `BOING_INTERFACE_REGISTRY_V2`). */
export declare const DEFAULT_INTERFACE_REGISTRY_V2_BYTECODE_HEX: `0x${string}`;
/** Builder attestation registry v2 (hashed claimer keys; CREATE2 salt `BOING_BUILDER_ATTEST_REG_V2`). */
export declare const DEFAULT_BUILDER_ATTESTATION_REGISTRY_V2_BYTECODE_HEX: `0x${string}`;
//# sourceMappingURL=defaultHashedTemplatesBytecodeHex.d.ts.map