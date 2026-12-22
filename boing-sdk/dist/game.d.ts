import type { BoingClient } from './client.js';
import type { Block, ExecutionReceipt } from './types.js';
type Reader = Pick<BoingClient, 'getBlockByHeight' | 'getNetworkInfo'>;
/** Known-id inventory lookup. Each page is an RPC batch, not an atomic snapshot. */
export declare function gameInventory(client: Pick<BoingClient, 'requestBatch'>, collection: string, ids: readonly string[], layout?: 4 | 5, pageSize?: number): Promise<{
    tokenId: string;
    owner: string | null;
    metadataHash: string | null;
}[]>;
export declare class GameHistoryError extends Error {
}
export interface GameCursor {
    instance: string;
    height: number;
    hash: string;
}
export interface GameFrame {
    cursor: GameCursor;
    block: Block;
    receipts: ExecutionReceipt[];
}
export declare function gameInstance(client: Reader, info?: Awaited<ReturnType<Reader['getNetworkInfo']>>): Promise<string>;
export declare function gameFrames(client: Reader, start: number | GameCursor, options?: {
    signal?: AbortSignal;
    pollMs?: number;
    follow?: boolean;
}): AsyncGenerator<GameFrame>;
/** Discover inventory via the existing NFT owner indexer and confirm each page on-chain.
 * An indexer can lag and omit recent items. Always recheck ownership before settlement.
 */
export declare function gameInventoryPage(client: Pick<BoingClient, 'requestBatch'>, input: {
    indexer: string;
    owner: string;
    collection: string;
    cursor?: string;
    limit?: number;
    layout?: 4 | 5;
    fetch?: typeof fetch;
    signal?: AbortSignal;
}): Promise<{
    items: {
        tokenId: string;
        owner: string | null;
        metadataHash: string | null;
    }[];
    nextCursor: string | null;
    indexer: {
        chainId: string;
        lastCommittedHeight: number;
        lastCommittedBlockHash: string | null;
    };
}>;
export {};
//# sourceMappingURL=game.d.ts.map