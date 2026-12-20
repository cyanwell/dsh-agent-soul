// Compare the two CPU selectors with identical, reproducible, synthetic frames.
// Usage: node benchmarks/v4/cn-ecosystem/vctx-selection-ablation.mjs <trusted v4.3.2 checkout>
// Times cover only the selector, no model inference, disk, or context upload.
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';
import * as b from '../../../src/vctx/huanqi-math-packer.mjs';

if (!process.argv[2]) throw new Error('Pass the path to the matching 4.3.2 baseline checkout.');
const a = await import(pathToFileURL(resolve(process.argv[2], 'src/vctx/huanqi-math-packer.mjs')).href);
const fixtureSeed = 20261220;
let state=fixtureSeed;
const rand=n=>((state=(Math.imul(1664525,state)+1013904223)>>>0)>>>5)%n;
const sample=(n,fraction=false)=>Array.from({length:n},(_,i)=>({
 id:'id'+rand(n*2),ptr:'ptr'+i, text:'中文🙂'.repeat(100)+i,cost:100+rand(80),
 features:Array.from({length:8},()=>({key:String(rand(n)),weight:rand(12)/9,amount:fraction?rand(30)/20:1})),
 privateValue:rand(6)/5,prefixChurnCost:rand(9),temporalPenalty:rand(4)/4,
 expired:rand(25)===0,activeTool:rand(15)===0,
}));
const conf={lambdaRed:.2,lambdaCache:.1,lambdaTemp:.25,conflicts:Array.from({length:75},()=>['id'+rand(145),'id'+rand(110)]),prefixText:'标题\n'};
for(let r=0;r<250;r++){
 const list=sample(1+rand(40),r%2),bud=rand(170*list.length);
 const x=a.packJointContext(list,bud,conf),y=b.packJointContext(list,bud,conf);
 assert.deepEqual({...y,complexity:null},{...x,complexity:null});
}

const rows=[];
for(const [fn,sizes] of [['selectFramesToFoldToVctx',[32,64,128,192]],['packJointContext',[64,128,256,512]]]){
 for(const n of sizes){
 const f=fn.startsWith('s'),list=sample(n),budget=n*71;
 const run=api=>api[fn](list,budget,f?{preservePrefixCount:4}:conf);
 const x=run(a),y=run(b);
 assert.deepEqual({...y,complexity:null},{...x,complexity:null});
 const t={a:[],b:[]};
 const count=f&&n>128?11:21;
 for(let i=0;i<count;i++){
  for(const key of i%2?['a','b']:['b','a']){
    const start=performance.now();run(key==='a'?a:b);
    t[key].push(performance.now()-start);
  }
 }
 const metric=(key,p)=>t[key].slice().sort((x,y)=>x-y)[Math.ceil(p*t[key].length)-1];
 const row={fn,n,count,old50:metric('a',.5),new50:metric('b',.5),old95:metric('a',.95),new95:metric('b',.95),speedup:metric('a',.5)/metric('b',.5)};
 rows.push(row);
 }
}
console.log(JSON.stringify({seed:fixtureSeed, checkedJointSelections:250, unit:'ms', rows}, null, 2));
