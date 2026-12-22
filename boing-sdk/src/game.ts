import type { BoingClient } from './client.js';
import type { Block, ExecutionReceipt } from './types.js';
import { validateHex32 } from './hex.js';
import { referenceNftOwnerStorageKey, referenceNftMetadataStorageKey } from './referenceNft.js';
import { referenceNftV5OwnerStorageKey, referenceNftV5MetadataStorageKey } from './hashedStorageTemplates.js';

const hex=(s:string)=>validateHex32(s).toLowerCase();
type Reader=Pick<BoingClient,'getBlockByHeight'|'getNetworkInfo'>;

/** Known-id inventory lookup. Each page is an RPC batch, not an atomic snapshot. */
export async function gameInventory(client:Pick<BoingClient,'requestBatch'>, collection:string,
    ids:readonly string[], layout:4|5=5, pageSize=8) {
  if(![4,5].includes(layout)||!Number.isInteger(pageSize)||pageSize<1||pageSize>8) throw Error('Invalid inventory options');
  const address=hex(collection);
  const tokens=ids.map(hex);
  const keys=layout===5 ? [referenceNftV5OwnerStorageKey,referenceNftV5MetadataStorageKey] :
    [referenceNftOwnerStorageKey,referenceNftMetadataStorageKey];
  const result:{tokenId:string;owner:string|null;metadataHash:string|null}[]=[];
  for(let i=0;i<tokens.length;i+=pageSize){
    const page=tokens.slice(i,i+pageSize);
    const rows=await client.requestBatch(page.flatMap(token=>keys.map(key=>({
      method:'boing_getContractStorage',params:[address,key(token)]
    }))));
    if(rows.length!==page.length*2)throw Error('Incomplete inventory batch');
    const values=rows.map(row=>{
      if(row.error)throw Error('Inventory lookup failed: '+row.error.message);
      const value=hex((row.result as {value:string}).value);
      return /^0x0{64}$/.test(value)?null:value;
    });
    page.forEach((tokenId,n)=>result.push({tokenId,owner:values[2*n],metadataHash:values[2*n+1]}));
  }
  return result;
}

export class GameHistoryError extends Error {}
export interface GameCursor { instance:string; height:number; hash:string }
export interface GameFrame { cursor:GameCursor; block:Block; receipts:ExecutionReceipt[] }

export async function gameInstance(client:Reader, info?:Awaited<ReturnType<Reader['getNetworkInfo']>>) {
  const net=info??await client.getNetworkInfo();
  if(!Number.isSafeInteger(net.chain_id)||net.chain_id==null||!Number.isSafeInteger(net.finalized_height)||net.finalized_height<1)
    throw new GameHistoryError('Waiting for identified chain and first block');
  if(net.instance_id!=null){
    if(!net.instance_id.startsWith(net.chain_id+':0x')||!/^\d+:0x[0-9a-f]{64}$/.test(net.instance_id))
      throw new GameHistoryError('Invalid network instance');
    return net.instance_id;
  }
  const first=await client.getBlockByHeight(1,false,false);
  if(!first?.hash||first.header.height!==1) throw new GameHistoryError('First block unavailable');
  return net.chain_id+':'+hex(first.hash);
}

export async function* gameFrames(client:Reader, start:number|GameCursor,
    options:{signal?:AbortSignal;pollMs?:number;follow?:boolean}={}):AsyncGenerator<GameFrame> {
  let prior=typeof start==='number'?undefined:{...start};
  let next=typeof start==='number'?start:start.height+1;
  const delay=options.pollMs??3000;
  if(!Number.isSafeInteger(next)||next<1||!Number.isFinite(delay)||delay<100)throw Error('Invalid replay options');
  let instance=prior?.instance;
  let validated=false;
  while(!options.signal?.aborted){
    const info=await client.getNetworkInfo();
    const current=await gameInstance(client,info);
    instance??=current;
    if(current!==instance||!Number.isSafeInteger(info.finalized_height)||info.finalized_height<next-1)
      throw new GameHistoryError('Chain reset or endpoint behind checkpoint');
    if(prior&&!validated){
      const anchor=await client.getBlockByHeight(prior.height,false,false);
      if(!anchor?.hash||anchor.header.height!==prior.height||hex(anchor.hash)!==hex(prior.hash))
        throw new GameHistoryError('Checkpoint mismatch');
      validated=true;
    }
    while(next<=info.finalized_height){
      if(options.signal?.aborted)return;
      const block=await client.getBlockByHeight(next,true,false);
      if(!block?.hash||block.header.height!==next||!block.receipts||block.receipts.length!==block.transactions.length)
        throw new GameHistoryError('Incomplete block '+next);
      if(prior&&hex(block.header.parent_hash)!==hex(prior.hash)) throw new GameHistoryError('Broken ancestry');
      if(next===1&&instance!==info.chain_id+':'+hex(block.hash)) throw new GameHistoryError('Instance mismatch');
      const receipts=block.receipts.map((r,i)=>{
        if(!r||r.block_height!==next||r.tx_index!==i||typeof r.success!=='boolean'||!Array.isArray(r.logs))
          throw new GameHistoryError('Missing or misplaced receipt at '+next);
        hex(r.tx_id);
        return r;
      });
      prior={height:next,hash:hex(block.hash),instance};
      if(options.signal?.aborted)return;
      yield {cursor:{...prior},block,receipts};
      next++;
    }
    if(options.follow===false||options.signal?.aborted)return;
    await new Promise<void>(resolve=>{
      const done=()=>{clearTimeout(timer);options.signal?.removeEventListener('abort',done);resolve();};
      const timer=setTimeout(done,delay);
      options.signal?.addEventListener('abort',done,{once:true});
    });
  }
}

/** Discover inventory via the existing NFT owner indexer and confirm each page on-chain.
 * An indexer can lag and omit recent items. Always recheck ownership before settlement.
 */
export async function gameInventoryPage(client:Pick<BoingClient,'requestBatch'>, input:{
  indexer:string; owner:string; collection:string; cursor?:string; limit?:number;
  layout?:4|5; fetch?:typeof fetch; signal?:AbortSignal
}) {
  const {cursor,limit=32}=input;
  const owner=hex(input.owner),collection=hex(input.collection);
  if(!Number.isInteger(limit)||limit<1||limit>100)throw Error('Invalid page limit');
  const url=new URL(input.indexer.replace(/\/+$/,'')+'/v1/nfts/by-owner');
  const checkCursor=(key:string)=>{
    const parts=key.split(':');
    if(parts.length!==2||hex(parts[0])!==collection)throw Error('Invalid collection cursor');
    hex(parts[1]);
  };
  if(cursor){checkCursor(cursor);url.searchParams.set('cursor',cursor);}
  url.searchParams.set('limit',String(limit));
  url.searchParams.set('collection',collection);
  url.searchParams.set('owner',owner);
  const res=await (input.fetch??fetch)(url,{signal:input.signal});
  if(!res.ok)throw Error('Inventory indexer HTTP '+res.status);
  const page=await res.json() as {
    owner:string;items:{collection:string;tokenId:string;owner:string}[];nextCursor:string|null;
    indexer:{chainId:string;lastCommittedHeight:number;lastCommittedBlockHash:string|null};
  };
  if(hex(page.owner)!==owner||!Array.isArray(page.items)||page.items.length>limit||
    page.items.some(i=>hex(i.owner)!==owner||hex(i.collection)!==collection))throw Error('Wrong inventory page');
  if(page.nextCursor!==null){
    checkCursor(page.nextCursor);
    if(page.nextCursor===cursor)throw Error('Repeated inventory cursor');
  }
  const items=await gameInventory(client,collection,page.items.map(i=>i.tokenId),input.layout);
  return {items:items.filter(i=>i.owner===owner),nextCursor:page.nextCursor,indexer:page.indexer};
}
