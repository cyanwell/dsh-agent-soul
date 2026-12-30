// Experimental ERB1 codec. Explicit CPU-only lab path, never a release default.
// Immutable data on disk. Retirements affect only the in-memory validity view.
import {crc32} from 'node:zlib';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
import {buildIsotropyFrame,projectVector} from '../../../src/db/echo-isotropy.mjs';
import {FITNESS_TIERS,DEFAULT_FITNESS_CONFIG} from '../../../src/db/echo-fitness.mjs';

export const bits=Object.freeze({LOCK:1,AUTHORITY:2,DEAD:4,SUPERSEDED:8,NATIVE:16,LEXICAL:32});
export function eligibleTier(record){
 const cfg=DEFAULT_FITNESS_CONFIG;
 if(!record||record.superseded||record.revoked||record.fitness<cfg.demoteThreshold||record.missStreak>=cfg.demoteMissStreak)return 2;
 if(record.tier===FITNESS_TIERS.L0&&record.fitness>=cfg.l0KeepThreshold)return 0;
 if(record.tier===FITNESS_TIERS.L1)return 1;
 return 2;
}
export function fitSketch(docs,modelKey,seed=0x163b8c33){
 const dim=docs[0].length;
 assert(dim>=256 && (dim&(dim-1))===0 && modelKey);
 const frame=buildIsotropyFrame(docs,{maxSamples:2048,inputNormalized:true,source:'relay-lab',modelKey});
 assert(frame&&frame.mu.length===dim);
 const signs=new Float32Array(dim);
 let n=seed>>>0;
 for(let i=0;i<dim;i++){n=(Math.imul(n,1664525)+1013904223)>>>0;signs[i]=(n>>>31)?-1:1}
 const h=createHash('sha256').update('ERB1-center-whiten-fht-256/v1').update(modelKey);
 for(const x of [frame.mu,...frame.eigvecs,frame.alpha,signs])h.update(new Uint8Array(x.buffer,x.byteOffset,x.byteLength));
 const rotation=h.digest().readBigUInt64LE(0);
 return {rotation,encode(vec){
  assert(vec.length===dim);
  const projected=projectVector(vec,frame);
  let energy=0;
  for(let i=0;i<dim;i++){projected[i]*=signs[i];energy+=projected[i]*projected[i]}
  if(!Number.isFinite(energy)||energy<1e-8)throw Error('degenerate projection');
  for(let gap=1;gap<dim;gap*=2)for(let i=0;i<dim;i+=gap*2)for(let j=i;j<i+gap;j++){
    const a=projected[j],b=projected[j+gap];
    projected[j]=a+b;projected[j+gap]=a-b;
  }
  const result=new Uint32Array(8);
  for(let i=0;i<256;i++)if(projected[i]>0)result[i>>>5]|=(1<<(i&31));
  return result;
 }};
}
export function encode(rows,{tier,epoch,rotation,created=0n,pinned=0,mode=1}){
 assert([0,1,2].includes(tier)&&[1,2].includes(mode));
 assert(rows.length>0&&rows.length<=(tier===0?256:tier===1?2048:262144));
 assert(Number.isSafeInteger(pinned)&&pinned>=0&&pinned<=Math.min(rows.length,tier===0?64:0));
 assert(typeof epoch==='bigint'&&epoch>=0n&&epoch<1n<<64n&&typeof rotation==='bigint'&&rotation>0n&&rotation<1n<<64n);
 const cold=tier===2,stride=cold?32:64,count=rows.length;
 const out=Buffer.alloc(64+(cold?38:64)*count);
 out.write('ERB1');out.writeUInt16LE(1,4);out.writeUInt16LE(1+tier*256,6);
 out.writeUInt16LE(mode,8);out.writeUInt16LE(stride,10);out.writeUInt32LE(count,12);out.writeUInt32LE(pinned,16);
 out.writeBigUInt64LE(rotation,24);out.writeBigUInt64LE(epoch,32);out.writeBigUInt64LE(created,40);
 const seen=new Set();let removed=0;
 for(const [i,x]of rows.entries()){
  const flags=x.flags??0,offset=64+stride*i;
  assert(x.words instanceof Uint32Array&&x.words.length===8);
  assert(Number.isInteger(x.id)&&x.id>=0&&x.id<=0xffffffff&&!seen.has(x.id));seen.add(x.id);
  assert(Number.isInteger(flags)&&flags>=0&&flags<=63&&!!(flags&bits.LOCK)===(i<pinned));
  assert(!!(flags&bits.NATIVE)===(mode===2));
  if(flags&12)removed++;
  for(let j=0;j<8;j++)out.writeUInt32LE(x.words[j],offset+4*j);
  out.writeUInt32LE(x.id,cold?64+stride*count+4*i:offset+48);
  out.writeUInt16LE(flags,cold?64+(stride+4)*count+2*i:offset+52);
  if(!cold){
   for(let k=0;k<4;k++)out.writeUInt32LE(x.bloom?.[k]||0,offset+32+k*4);
   out.writeUInt16LE(Math.round(65535*(x.fitness??0)),offset+54);
   out.writeUInt32LE(x.fromDay??0,offset+56);
   out.writeUInt32LE(x.untilDay??0xffffffff,offset+60);
  }
 }
 out.writeUInt32LE(removed,20);out.writeUInt32LE(crc32(out.subarray(64)),48);
 return out;
}
function pop(x){
 x-=(x>>>1)&0x55555555;x=(x&0x33333333)+((x>>>2)&0x33333333);
 return Math.imul((x+(x>>>4))&0x0f0f0f0f,0x01010101)>>>24;
}
export function open(snapshot,{epoch,rotation,tier:expected}){
 const b=Buffer.from(snapshot);
 if(b.length<64||b.toString('ascii',0,4)!=='ERB1'||b.readUInt16LE(4)!==1||b[6]!==1||b.subarray(52,64).some(Boolean))throw Error('ERB1 header');
 const tier=b[7],mode=b.readUInt16LE(8),stride=b.readUInt16LE(10),count=b.readUInt32LE(12),cold=tier===2,pinned=b.readUInt32LE(16);
 if(tier!==expected||![0,1,2].includes(tier)||![1,2].includes(mode)||stride!==(cold?32:64)||!count||
   count>(tier===0?256:tier===1?2048:262144)||pinned>Math.min(tier===0?64:0,count)||b.length!==64+count*(cold?38:64))throw Error('ERB1 shape');
 if(!rotation||b.readBigUInt64LE(24)!==rotation||b.readBigUInt64LE(32)!==epoch)throw Error('ERB1 generation or frame mismatch');
 if(crc32(b.subarray(64))!==b.readUInt32LE(48))throw Error('ERB1 payload mismatch');
 const ids=new Uint32Array(count),state=new Uint16Array(new SharedArrayBuffer(count*2)),byId=new Map();
 let dead=0;
 for(let i=0;i<count;i++){
  const o=64+i*stride,id=b.readUInt32LE(cold?64+32*count+i*4:o+48);
  const flags=b.readUInt16LE(cold?64+36*count+i*2:o+52);
  if(flags>63||!!(flags&bits.LOCK)!==(i<pinned)||!!(flags&bits.NATIVE)!==(mode===2)||byId.has(id))throw Error('ERB1 invalid slot');
  if(flags&12)dead++;
  ids[i]=id;state[i]=flags;byId.set(id,i);
 }
 if(dead!==b.readUInt32LE(20))throw Error('ERB1 retirement count');
 // Normalize little-endian input once so the scan also works with unaligned views.
 const width=stride/4,words=new Uint32Array(width*count);
 for(let i=0;i<words.length;i++)words[i]=b.readUInt32LE(64+i*4);
 const live=(i,day)=>(Atomics.load(state,i)&(bits.DEAD|bits.SUPERSEDED|bits.LEXICAL))===0&&
   (cold||(words[i*width+14]<=day&&day<words[i*width+15]));
 return Object.freeze({tier,count,epoch,rotation,mode,
  retire(id){
    const i=byId.get(id);if(i==null)return false;
    const already=Atomics.or(state,i,bits.DEAD|bits.SUPERSEDED)&12;
    if(!already)dead++;return !already;
  },
  needsRebuild(){return dead/count>.15},
  query(query,{k=256,frame,revision,day=0,axes=15}={}){
   if(frame!==rotation||revision!==epoch)throw Error('query frame or generation mismatch');
   assert(query instanceof Uint32Array&&query.length===8&&Number.isInteger(k)&&k>0&&k<=256);
   if(!Number.isInteger(axes)||axes<1||axes>15||(mode===1&&axes!==15))throw Error('projection has no named axes');
   const bins=new Uint32Array(257),dist=new Uint16Array(count);
   for(let start=0;start<count;start+=65536){
    const end=Math.min(start+65536,count);
    for(let i=start;i<end;i++){
      if(!live(i,day)){dist[i]=257;continue}
      let d=0;const j=i*width;
      for(let a=0;a<8;a++)if(axes&(1<<(a>>>1)))d+=pop(words[j+a]^query[a]);
      dist[i]=d;bins[d]++;
    }
   }
   let threshold=0,sum=0;
   while(threshold<256&&sum+bins[threshold]<k){sum+=bins[threshold];threshold++}
   const shortlist=[];
   for(let i=0;i<count;i++)if(dist[i]<=threshold&&live(i,day))shortlist.push({id:ids[i],distance:dist[i]});
   return shortlist.sort((a,b)=>a.distance-b.distance||a.id-b.id).slice(0,k);
  }
 });
}
