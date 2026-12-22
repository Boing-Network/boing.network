import type { BoingClient } from './client.js';
export interface GameListing {
    collection: string;
    seller: string;
    tokenId: string;
    price: bigint;
    lastHeight: bigint;
}
/** One immutable offer per deployment. Only use with verified V5 reference collections. */
export declare function gameListing(order: GameListing): {
    bytecode: Uint8Array<ArrayBuffer>;
    calldata: Uint8Array<ArrayBuffer>;
    value: bigint;
    topic: string;
};
/** Both seller and buyer must check the deployed bytes against independently chosen terms. */
export declare function verifyGameListing(client: Pick<BoingClient, 'getContractCode'>, market: string, order: GameListing): Promise<{
    bytecode: Uint8Array<ArrayBuffer>;
    calldata: Uint8Array<ArrayBuffer>;
    value: bigint;
    topic: string;
}>;
/** Build unsigned transactions. The caller is responsible for network choice, fees and signing. */
export declare function deployGameListing(order: GameListing, nonce: bigint): import("./bincode.js").TransactionInput;
type MarketReader = Pick<BoingClient, 'getContractCode' | 'getContractStorage' | 'getNetworkInfo'>;
export declare function approveGameListing(client: MarketReader, market: string, order: GameListing, nonce: bigint): Promise<import("./bincode.js").TransactionInput>;
export declare function buyGameListing(client: MarketReader, market: string, order: GameListing, buyer: string, nonce: bigint): Promise<import("./bincode.js").TransactionInput>;
/** Match the final sale log and outer transaction on a trusted node, never an unscoped log alone. */
export declare function verifyGameSettlement(client: Pick<BoingClient, 'getTransactionReceipt' | 'getContractCode' | 'getBlockByHeight' | 'getNetworkInfo'>, expectedInstance: string, txId: string, market: string, order: GameListing, buyer: string): Promise<import("./types.js").ExecutionReceipt>;
export {};
//# sourceMappingURL=gameMarket.d.ts.map