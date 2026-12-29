import {pathToFileURL} from 'node:url';
import path from 'node:path';
import fs from 'node:fs';
import assert from 'node:assert/strict';
import {DatabaseSync} from 'node:sqlite';
const root=path.resolve(path.dirname((await import('node:url')).fileURLToPath(import.meta.url)),'../..');
const target=process.argv[2];
const load=s=>import(pathToFileURL(path.join(root,'src','memory',s)));
const {createProofSupportIndex}=await load('echo-proof.mjs');
const {createColdSweepCursor}=await load('echo-cold-review.mjs');
let seed=229881;
const roll=n=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed%n};
const report={fixture:'structural/1',checks:0,stores:0,trialCount:100};
const perf=x=>+(performance.now()-x).toFixed(3);
for(let trial=0;trial<report.trialCount;trial++){
 const defs=new Map(),names=Array.from({length:12},(_,i)=>'R'+i);
 for(let i=0;i<60;i++){
   const ps=Array.from({length:1+roll(3)},()=>[...new Set(Array.from({length:1+roll(3)},()=>names[roll(names.length)]))]);
   defs.set('C'+i,ps);names.push('C'+i);
 }
 const psi=createProofSupportIndex(defs);report.stores++;
 const dead=new Set();
 for(let j=0;j<15;j++){
   const r=names[roll(j<8?12:names.length)];
   dead.add(r);psi.invalidate(r);
   const disabled=new Set(dead);
   for(const [claim,proofs]of defs){
     const expect=disabled.has(claim)?[]:proofs.filter(p=>p.every(x=>!disabled.has(x)));
     if(!expect.length)disabled.add(claim);
     assert.deepEqual(psi.surviving(claim),expect);
     assert.equal(psi.isSupported(claim),expect.length>0);report.checks++;
   }
 }
}
const n=50000,defs=new Map();
// 100 conditions, each shared by 499 downstream tasks. Every fifth task
// has its own backup; unrelated groups must retain their original proof.
for(let group=0;group<100;group++){
  const condition='condition:'+group;
  defs.set(condition,[['statement:'+group]]);
  for(let j=0;j<499;j++){
    const key='task:'+group+':'+j;
    defs.set(key,j%5===0?[[condition,'intent:'+group],['backup:'+key]]:[[condition,'intent:'+group]]);
  }
}
let start=performance.now();
const views=createProofSupportIndex(defs);
const build=perf(start);
start=performance.now();
const impact=views.invalidate('statement:33');
const changeMs=perf(start);
const total=Object.keys(impact).length,others=Object.values(impact).filter(x=>x==='other-proof').length;
assert.equal(total,500);assert.equal(others,100);
assert.equal(views.snapshot().reviewClaims,400);
assert.equal(views.isSupported('task:35:55'),true);
assert.equal(views.isSupported('task:33:5'),true);
assert.deepEqual(views.invalidate('statement:33'),{});
report.selective={nodes:n,proofChanges:total,backup:others,needReview:total-others,unaffected:n-total,buildMs:build,changeMs};
const db=new DatabaseSync(':memory:');
try {
 db.exec("CREATE TABLE echo_index_sources(echo_source_id TEXT PRIMARY KEY, state TEXT, generation INTEGER, namespace TEXT, source_sha256 TEXT, source_version TEXT, words_count INTEGER);CREATE TABLE echo_words(echo_source_id TEXT, word_ord INTEGER, session TEXT, seq INTEGER, role TEXT, truncated INTEGER, content_class TEXT,PRIMARY KEY(echo_source_id,word_ord));INSERT INTO echo_index_sources VALUES('u','committed',2,'v4log','v2','v4-self-live',50000)");
 db.exec('BEGIN');
 const stmt=db.prepare("INSERT INTO echo_words VALUES('u',?,'sample',?,'user',0,'dialogue')");
 for(let i=1;i<=n;i++)stmt.run(i,i);
 db.exec('COMMIT');
 let opens=0;
 const take=db.prepare("SELECT seq FROM echo_words WHERE echo_source_id='u' AND word_ord=?");
 const store={db,echoOpen(ptr,{echoSourceId}){
    if(echoSourceId!=='u')throw Error('scope');
    const k=Number(ptr.split('=').pop());
    if(!take.get(k))throw Error('missing');
    opens++;
    return {ok:true,kind:'word',ptr,source:{echoSourceId:'u'},word:{kind:'say',role:'user',seq:k,session:'sample',text:'单元测试，第 '+k+' 张记录'}};
 }};
 const cursor=createColdSweepCursor(store,{sourceId:'u',batchSize:32});
 const times=[];
 let first=0,last=0,count=0,rounds=0,max=0,view;
 do{
    const t=performance.now();
    view=cursor.step();times.push(perf(t));
    assert.equal(view.ok,true);assert.equal(view.automaticPush,false);assert.ok(view.examined<=32);
    max=Math.max(max,view.examined);rounds++;
    for(const x of view.refs){
      const k=Number(x.id.split('=').pop());
      if(!first)first=k;
      assert.equal(k,last+1);last=k;
      count++;
    }
    assert.ok(rounds<=n);
 }while(view.state==='pending');
 assert.equal(view.state,'covered');assert.equal(count,n);assert.equal(opens,n);assert.equal(view.total,n);
 db.exec("UPDATE echo_index_sources SET generation=3 WHERE echo_source_id='u'");
 assert.equal(cursor.step().state,'invalidated');
 report.cold={n,verified:count,opens,rounds,first,last,maxPerStep:max,limit:32,pages:view.page,
   stepP95Ms:times.sort((a,b)=>a-b)[Math.ceil(times.length*.95)-1],invalidatedAfterRevision:true};
}finally{db.close()}
if(target)fs.writeFileSync(path.resolve(target),JSON.stringify(report,null,2)+'\n');
console.log(JSON.stringify(report));
