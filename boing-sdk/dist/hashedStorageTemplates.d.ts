import type { TransactionInput } from './bincode.js';
export { DEFAULT_REFERENCE_FUNGIBLE_TEMPLATE_V5_BYTECODE_HEX, WRAPPED_BOING_V2_BYTECODE_HEX, DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_RUNTIME_BYTECODE_HEX, DEFAULT_REFERENCE_FUNGIBLE_SECURED_V3_PINNED_DEPLOY_BYTECODE_HEX, NATIVE_LP_SHARE_TOKEN_V3_BYTECODE_HEX, NATIVE_LP_VAULT_V4_INIT_TAIL_HEX, NATIVE_LP_VAULT_V4_CREATE2_SALT_HEX, REFERENCE_MULTI_TOKEN_V2_DEPLOY_BYTECODE_HEX, REFERENCE_SOULBOUND_ITEMS_V2_DEPLOY_BYTECODE_HEX, DEFAULT_REFERENCE_NFT_V5_DEPLOY_BYTECODE_HEX, DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX, } from './defaultHashedTemplatesBytecodeHex.js';
/** ASCII tag left-aligned in a zero-padded 32-byte word (`hashed_keys::tag_word`). */
export declare function hashedKeyTagWord(tag: string): Uint8Array;
/** `BLAKE3(tag_word ‖ parts[0] ‖ parts[1] …)` as 0x-hex (`hashed_keys::hashed_key`). */
export declare function hashedStorageKeyHex(tag: string, parts: Uint8Array[]): string;
export declare const REF_FUNGIBLE_V5_BALANCE_TAG = "BOING_REF_FUNGIBLE_BAL_V5";
export declare const REF_FUNGIBLE_V5_ALLOWANCE_TAG = "BOING_REF_FUNGIBLE_ALW_V5";
export declare const REF_SECURED_V3_BALANCE_TAG = "BOING_REF_SECURED_BAL_V3";
export declare const REF_SECURED_V3_DENY_TAG = "BOING_REF_SECURED_DENY_V3";
export declare const REF_SECURED_V3_COOLDOWN_TAG = "BOING_REF_SECURED_COOLDOWN_V3";
export declare const LP_SHARE_V3_BALANCE_TAG = "BOING_LP_SHARE_BAL_V3";
export declare const LP_VAULT_V4_SHARE_TAG = "BOING_LP_VAULT_SHARES_V4";
export declare const REF_MT_V2_BALANCE_TAG = "BOING_REFMT_BAL_V2";
export declare const REF_NFT_V5_OWNER_TAG = "BOING_REFNFT_OWNER_V5";
export declare const REF_NFT_V5_METADATA_TAG = "BOING_REFNFT_METADATA_V5";
export declare const REF_NFT_V5_APPROVED_TAG = "BOING_REFNFT_APPROVED_V5";
export declare const REF_NFT_V5_FROZEN_TAG = "BOING_REFNFT_FROZEN_V5";
export declare const REF_NFT_V5_OPERATOR_TAG = "BOING_REFNFT_OPERATOR_V5";
/** Fungible v5 and wBOING v2 balance slot. */
export declare const fungibleV5BalanceStorageKeyHex: (holderHex: string) => string;
/** Fungible v5 and wBOING v2 `allowance[owner][spender]` slot. */
export declare const fungibleV5AllowanceStorageKeyHex: (ownerHex: string, spenderHex: string) => string;
/** Secured token v3 balance slot. */
export declare const securedV3BalanceStorageKeyHex: (holderHex: string) => string;
/** Secured token v3 denylist slot. */
export declare const securedV3DenyStorageKeyHex: (holderHex: string) => string;
/** Secured token v3 cooldown slot. */
export declare const securedV3CooldownStorageKeyHex: (holderHex: string) => string;
/** LP share token v3 balance slot. */
export declare const lpShareV3BalanceStorageKeyHex: (holderHex: string) => string;
/** LP vault v4 share slot. */
export declare const lpVaultV4ShareStorageKeyHex: (holderHex: string) => string;
/** Multi-token / soulbound items v2 balance slot (`item_id` as a big-endian u64 word). */
export declare function multiTokenV2BalanceStorageKeyHex(accountHex: string, itemId: bigint): string;
/** Reference NFT v5 owner slot of `tokenId`. */
export declare const referenceNftV5OwnerStorageKey: (tokenIdHex32: string) => string;
/** Reference NFT v5 metadata slot of `tokenId`. */
export declare const referenceNftV5MetadataStorageKey: (tokenIdHex32: string) => string;
/** Reference NFT v5 approval slot of `tokenId`. */
export declare const referenceNftV5ApprovedStorageKey: (tokenIdHex32: string) => string;
/** Reference NFT v5 per-token freeze slot of `tokenId`. */
export declare const referenceNftV5FrozenStorageKey: (tokenIdHex32: string) => string;
/** Reference NFT v5 operator slot of `(owner, operator)`. */
export declare const referenceNftV5OperatorStorageKey: (ownerHex32: string, operatorHex32: string) => string;
/** Same bytes as `NATIVE_LP_VAULT_V4_CREATE2_SALT`. */
export declare const BOING_LP_VAULT_V4_CREATE2_SALT: Uint8Array;
export type BoingLpVaultV4Pairing = {
    poolHex: string;
    tokenAHex: string;
    tokenBHex: string;
};
/** LP vault v4 deploy payload, same layout as v3: `0xfd ‖ 0x7f pool ‖ 0x7f token_a ‖ 0x7f token_b ‖ tail`. */
export declare function boingLpVaultV4DeployBytecode(p: BoingLpVaultV4Pairing): Uint8Array;
/** v4 vault address for `deployerHex` (unique per deployer and pairing). */
export declare function predictBoingLpVaultV4Address(deployerHex: string, p: BoingLpVaultV4Pairing): string;
/** CREATE2 deploy of an LP vault v4 paired at deploy time. Needs the Blake3 opcode. */
export declare function buildBoingLpVaultV4DeployTransaction(input: BoingLpVaultV4Pairing & {
    nonce: bigint;
    senderHex: string;
}): {
    tx: TransactionInput;
    vaultHex: string;
};
/**
 * `true` once the hashed templates can deploy: the chain has activated the Blake3 opcode at or below
 * `currentHeight`. Pass `boing_getNetworkInfo`'s `blake3_opcode_activation_height` (null = not scheduled).
 */
export declare function hashedTemplatesDeployable(blake3ActivationHeight: bigint | number | null | undefined, currentHeight: bigint | number): boolean;
//# sourceMappingURL=hashedStorageTemplates.d.ts.map