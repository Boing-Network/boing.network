import { boingSendTransaction } from '../src/walletProvider.js';
import { boingTxToExpressRequest } from '../src/nativeValue.js';
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { BoingClient } from '../src/client.js';
import { gameFrames, gameInstance, gameInventory } from '../src/game.js';
import { gameListing, verifyGameListing } from '../src/gameMarket.js';
import { bytesToHex } from '../src/hex.js';
import { DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX } from '../src/defaultHashedTemplatesBytecodeHex.js';

const hash=(n:number)=>'0x'+n.toString(16).padStart(2,'0').repeat(32);
const terms={collection:hash(17),seller:hash(34),tokenId:hash(51),price:10n**18n,lastHeight:100n};
const instance='6913:'+hash(1);
function client(reply:(input:any)=>unknown){
  return new BoingClient({baseUrl:'https://game.invalid/',fetch:async(_,init)=>{
    const body=JSON.parse(String(init!.body));
    return new Response(JSON.stringify(reply(body)),{headers:{'content-type':'application/json'}});
  }});
}
const reader=(change:(b:any)=>void=()=>{})=>client(({method,id,params})=>{
  const n=params?.[0]??0;
  const result=method==='boing_getNetworkInfo'?{chain_id:6913,finalized_height:3}:{
    header:{height:n,parent_hash:hash(n-1)},hash:hash(n),transactions:[{}],
    receipts:[{success:true,tx_index:0,block_height:n,tx_id:hash(10+n),logs:[]}]};
  change(result);
  return {id,jsonrpc:'2.0',result};
});
describe('game integrations',()=>{
  it('matches the bytecode and calldata executed by the Rust tests',()=>{
    const order=gameListing(terms);
    const fixture=readFileSync(new URL('../../crates/boing-execution/tests/game_sale.hex',import.meta.url),'utf8').trim().split(/\r?\n/);
    expect([order.bytecode,order.calldata].map(b=>bytesToHex(b).slice(2))).toEqual(fixture);
    expect(()=>gameListing({...terms,price:0n})).toThrow();
    expect(()=>gameListing({...terms,lastHeight:1n<<64n})).toThrow();
  });
  it('rejects a market whose actual bytecode differs from displayed terms',async()=>{
    const sale=gameListing(terms);
    const c=client(({id,params})=>({id,jsonrpc:'2.0',result:{bytecode:params[0]===terms.collection?
      DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX:bytesToHex(sale.bytecode)}}));
    await expect(verifyGameListing(c,hash(85),terms)).resolves.toMatchObject({value:terms.price});
    await expect(verifyGameListing(c,hash(85),{...terms,price:1n})).rejects.toThrow(/Unverified/);
  });
  it('keeps inventory in caller order across reversed, bounded batches',async()=>{
    let count=0;
    const c=client(rows=>{count++;return rows.map(({id}:any,i:number)=>({id,result:{value:hash(i+1)}})).reverse()});
    const result=await gameInventory(c,terms.collection,[hash(1),hash(2),hash(3)],5,2);
    expect(result.map(r=>r.owner)).toEqual([hash(1),hash(3),hash(1)]);
    expect(count).toBe(2);
  });
  it('rejects incomplete and duplicate batch responses',async()=>{
    for(const bad of [[],[{id:1},{id:1}]])await expect(gameInventory(client(()=>bad),hash(2),[hash(3)])).rejects.toThrow();
  });
  it('resumes after the last durable block even with older node responses',async()=>{
    expect(await gameInstance(reader())).toBe(instance);
    const first=await gameFrames(reader(),1,{follow:false}).next();
    expect(first.value.cursor.instance).toBe(instance);
    const heights=[];
    for await(const frame of gameFrames(reader(),first.value.cursor,{follow:false}))heights.push(frame.cursor.height);
    expect(heights).toEqual([2,3]);
  });
  it('stops on reset, broken ancestry, missing receipts or a bad saved hash',async()=>{
    const cursor={instance,height:1,hash:hash(1)};
    const changes=[(x:any)=>{if(x.chain_id)x.instance_id='6913:'+hash(9)},
      (x:any)=>{if(x.header?.height===2)x.header.parent_hash=hash(9)},
      (x:any)=>{if(x.header?.height===2)x.receipts=[null]},
      (x:any)=>{if(x.header?.height===1)x.hash=hash(9)}];
    for(const fn of changes)await expect(gameFrames(reader(fn),cursor).next()).rejects.toThrow();
  });
});
import {gameInventoryPage} from '../src/game.js';
import {deployGameListing,approveGameListing,buyGameListing} from '../src/gameMarket.js';
import {referenceNftV5OwnerStorageKey} from '../src/hashedStorageTemplates.js';

it('builds unsigned listing, per-token approval and exact-value buy with declared writes',async()=>{
  const market=hash(85),buyer=hash(68);
  const deployed=deployGameListing(terms,0n);
  expect(deployed.accessList.read).toHaveLength(2);
  expect(deployed.accessList.write).toEqual(deployed.accessList.read);
  expect(deployed.payload.kind).toBe('contractDeployWithPurpose');
  let revoked=false;
  const rpc=client(({id,method,params})=>{
    const [address,key]=params;
    const result=method==='boing_getNetworkInfo'?{head_height:90}:
      method==='boing_getContractCode'?{bytecode:address===market?
        bytesToHex(gameListing(terms).bytecode):DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX}:
      {value:address===market?hash(0):key===referenceNftV5OwnerStorageKey(terms.tokenId)?terms.seller:revoked?hash(0):market};
    return {id,jsonrpc:'2.0',result};
  });
  const approve=await approveGameListing(rpc,market,terms,1n);
  expect(approve.payload.kind).toBe('contractCall');
  const buy=await buyGameListing(rpc,market,terms,buyer,0n);
  expect(buy.payload).toMatchObject({kind:'contractCallWithValue',value:terms.price});
  expect(buy.accessList.write).toHaveLength(4);
  const request=boingTxToExpressRequest(buy);
  expect(request).toMatchObject({type:'contract_call',contract:market,value:terms.price.toString(),
    calldata:bytesToHex(gameListing(terms).calldata),access_list:{write:[buyer,market,terms.collection,terms.seller]}});
  const sent=await boingSendTransaction({request:async args=>{
    expect(args).toEqual({method:'boing_sendTransaction',params:[request]});
    return {tx_id:hash(99)};
  }},request);
  expect(sent).toBe(hash(99));
  revoked=true;
  await expect(buyGameListing(rpc,market,terms,buyer,0n)).rejects.toThrow(/approval/);
});

it('checks paginated indexer results against on-chain ownership',async()=>{
  const owner=hash(2),collection=hash(1),nextCursor=collection+':'+hash(5);
  const c=client(rows=>rows.map(({id}:any,i:number)=>({id,result:{value:i===0?owner:hash(0)}})));
  const result=await gameInventoryPage(c,{indexer:'https://index.invalid',owner,collection,
    fetch:async()=>new Response(JSON.stringify({owner,nextCursor,items:[4,5].map(i=>({owner,collection,tokenId:hash(i)})),indexer:{lastCommittedHeight:10}}))});
  expect(result.items.map(i=>i.tokenId)).toEqual([hash(4)]);
  expect(result.nextCursor).toBe(nextCursor);
});
import {verifyGameSettlement} from '../src/gameMarket.js';
it('binds the settlement to the deployed code, buyer, inclusion, network and sale log',async()=>{
  const market=hash(85),buyer=hash(68),txId=hash(9);
  const sale=gameListing(terms);
  const log={topics:[sale.topic],data:'0x'+[terms.collection,terms.seller,buyer,terms.tokenId]
    .map(s=>s.slice(2)).join('')+terms.price.toString(16).padStart(64,'0')};
  const receipt={success:true,finalized:true,contract:market,sender:buyer,block_hash:hash(12),tx_id:txId,
    attached_value:String(terms.price),block_height:12,tx_index:0,logs:[log]};
  let finalHeight:number|undefined=20;
  const inclusion={...receipt};
  const rpc=client(({id,method,params})=>({id,jsonrpc:'2.0',result:method==='boing_getNetworkInfo'?
    {instance_id:instance,chain_id:6913,finalized_height:finalHeight}:method==='boing_getContractCode'?
    {bytecode:params[0]===market?bytesToHex(sale.bytecode):DEFAULT_REFERENCE_NFT_V5_RUNTIME_BYTECODE_HEX}:
    method==='boing_getBlockByHeight'?{hash:hash(12),header:{height:12},receipts:[inclusion]}:receipt}));
  const verify=()=>verifyGameSettlement(rpc,instance,txId,market,terms,buyer);
  await expect(verify()).resolves.toEqual(receipt);
  finalHeight=undefined;
  await expect(verify()).rejects.toThrow();
  finalHeight=11;
  await expect(verify()).rejects.toThrow(/Unconfirmed/);
  finalHeight=20;
  inclusion.tx_index=1;
  await expect(verify()).rejects.toThrow(/inclusion/);
  inclusion.tx_index=0;
  inclusion.block_height=13;
  await expect(verify()).rejects.toThrow(/inclusion/);
  inclusion.block_height=12;
  await expect(verifyGameSettlement(rpc,instance,txId,market,terms,hash(66))).rejects.toThrow(/Unconfirmed/);
  await expect(verifyGameSettlement(rpc,'6913:'+hash(2),txId,market,terms,buyer)).rejects.toThrow(/Unconfirmed/);
  receipt.success=false;
  await expect(verify()).rejects.toThrow(/Unconfirmed/);
  receipt.success=true;
  log.data='0x';
  await expect(verify()).rejects.toThrow(/event mismatch/);
});
