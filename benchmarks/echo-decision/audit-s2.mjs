// Historical diagnostic only. No imports from the AGS runtime or a model provider.
// node audit-s2.mjs <decathlon-s2> <empty-output-directory>
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
const [src, dest] = process.argv.slice(2);
assert(src && dest, 'Expected decathlon-s2 and an empty output directory');
const raw = (name) => readFileSync(path.join(src,name));
const hash = name => createHash('sha256').update(raw(name)).digest('hex');
const json = name => JSON.parse(raw(name).toString('utf8'));
const rows = name => raw(name).toString('utf8').trim().split(/\r?\n/).map(line => JSON.parse(line));
const boardFile='standings/board.json';
assert.equal(hash(boardFile),'acb0d019649c45e1d0087e94f56438d6f2fb3dd8f9b41e5b3d6b494334ed6693');
const board=json(boardFile);
const listing=raw('SHA256SUMS.txt').toString().split(/\r?\n/).map(line=>line.split(' *'));
const inputs=Object.fromEntries([boardFile,'index.json','documents.jsonl','queries.jsonl','judge.jsonl'].map(name=>{
  const sha=hash(name);
  if(name!==boardFile) assert.equal(sha,listing.find(x=>x[1]===name)?.[0],name);
  return [name,sha];
}));
const mapping=new Map(rows('documents.jsonl').map(d=>[d.id,d]));
const q=rows('queries.jsonl'), key=new Map(rows('judge.jsonl').map(r=>[r.id,r]));
const N=q.length, index=json('index.json').entries;
assert.equal(N,10000); assert.equal(key.size,N); assert.equal(index.length,N);
assert.equal(new Set(q.map(r=>r.id)).size,N);
const tasks=q.map(({id,scope},k)=>{
  const r=key.get(id), [qid,d,l,room]=index[k];
  assert.deepEqual([qid,d,l,room],[id,r.dimension,r.lang,1+Math.floor(k/100)]);
  const groups=[r.required,...(r.alternatives||[])].map(g=>{
    assert(g.length);
    return g.map(e=>{const x=mapping.get(e);assert.equal(x.scope,scope);return x.order});
  });
  return {dimlang:d+'-'+l,room:scope,roomdim:scope+'-'+d,groups,hold:r.unanswerable};
});
const groups=['dimlang','room','roomdim'].map((field,k)=>{
  const blocks=new Map();
  const indices=tasks.map(t=>{if(!blocks.has(t[field])) blocks.set(t[field],blocks.size);return blocks.get(t[field])});
  const count=new Int32Array(blocks.size);
  for(const i of indices) count[i]++;
  assert.equal(blocks.size,[20,100,1000][k]);
  // 2N is divisible by each cell size; all arithmetic through numerator is exact.
  for(const c of count) assert.equal((2*N)%c,0);
  return {field,count,indices};
});
const summarize=(arr,fn)=>{
  const s=arr.map(fn).sort((a,b)=>a-b);
  return {mean:s.reduce((a,b)=>a+b,0)/s.length,median:(s[s.length/2-1]+s[s.length/2])/2,
    min:s[0],max:s.at(-1),positive:s.filter(x=>x>0).length,negative:s.filter(x=>x<0).length,zero:s.filter(x=>x===0).length};
};
const summary={protocol:board.protocol,version:board.version,n:N,missingQuestions:tasks.filter(t=>t.hold).length,
    cells:groups.map(({field,count})=>[field,count.length,Math.min(...count),Math.max(...count)]),
    unit:'probability, not percent',ranking:false,modelAnswers:false,lanes:{}};
const systems=board.systems.filter(s=>s.group==='main').map(s=>s.id).sort();
assert.equal(systems.length,25);assert.equal(new Set(systems).size,25);
const all=[],directed=[];
for(const lane of ['shared','local']){
  const atlas=systems.map(id=>{
    assert(/^[a-zA-Z0-9_-]+$/.test(id));
    const t=board.lanes[lane].trials.find(r=>r.id===id);
    assert.equal(t.audit.url,lane+'/'+id+'.json');
    const file='standings/'+t.audit.url;
    assert.equal(hash(file),t.audit.sha256);inputs[file]=t.audit.sha256;
    const log=json(file);assert.equal(log.length,N);
    const bit=new Uint8Array(N), ord=[], sorted=[], totals=groups.map(g=>new Int32Array(g.count.length));
    let total=0,empty=0;
    for(let k=0;k<N;k++){
      const [pos,flag]=log[k];
      assert(Array.isArray(pos)&&pos.length<=board.maxOriginals&&pos.every(i=>Number.isInteger(i)&&i>=1&&i<=150));
      const full=tasks[k].groups.some(part=>part.every(v=>pos.includes(v)));
      assert.equal(Number(full),flag,[lane,id,k].join('/'));
      if(full){
        bit[k]=1;total++;
        groups.forEach(({indices},j)=>{totals[j][indices[k]]++});
      }
      if(!pos.length)empty++;
      ord.push(pos.join('.'));sorted.push([...new Set(pos)].sort((a,b)=>a-b).join('.'));
    }
    assert.equal(t.proof,total);assert.equal(t.empty,empty);
    return {id,bit,ord,sorted,totals,total};
  });
  const pairs=[];
  for(let i=0;i<atlas.length;i++)for(let j=i+1;j<atlas.length;j++){
    const a=atlas[i],b=atlas[j];
    let n11=0,eqOrd=0,eqSet=0,eqEmpty=0;
    for(let k=0;k<N;k++){
      n11+=a.bit[k]&b.bit[k];eqOrd+=Number(a.ord[k]===b.ord[k]);
      eqSet+=Number(a.sorted[k]===b.sorted[k]);eqEmpty+=Number(!a.ord[k]&&!b.ord[k]);
    }
    const dx=N*n11-a.total*b.total, cov=dx/(N*N);
    const pair={lane,a:a.id,b:b.id,n:N,n11,n10:a.total-n11,n01:b.total-n11,n00:N-a.total-b.total+n11,
      eqOrd,eqSet,eqEmpty,probBoth:n11/N,indBoth:a.total*b.total/(N*N),
      any:(a.total+b.total-n11)/N,indAny:1-((N-a.total)*(N-b.total))/(N*N),deltaNumerator:dx,cov,abs:Math.abs(cov)};
    for(const [u,g] of groups.entries()){
      let joint=0;
      for(let k=0;k<g.count.length;k++) joint+=a.totals[u][k]*b.totals[u][k]*((2*N)/g.count[k]);
      const w=N*n11-joint/2, between=joint/2-a.total*b.total;
      assert(Number.isSafeInteger(joint));assert.equal(w+between,dx);
      pair[g.field+'Within']=w/(N*N);pair[g.field+'Between']=between/(N*N);
    }
    all.push(pair);pairs.push(pair);
    for(const [primary,extra] of [[a,b],[b,a]]){
      directed.push({lane,primary:primary.id,extra:extra.id,extraWhole:(extra.total-n11)/N,
        predicted:(N-primary.total)*extra.total/(N*N),signedError:cov,
        switchLength:Math.abs(cov),normalizedRegret:cov*cov/2});
    }
  }
  assert.equal(pairs.length,300);
  const measures=Object.keys(pairs[0]).slice(4).filter(x=>!x.startsWith('n')&&x!=='deltaNumerator');
  const values=Object.fromEntries(measures.map(k=>[k,summarize(pairs,row=>row[k])]));
  for(const k of ['eqOrd','eqSet','eqEmpty']) values[k]=summarize(pairs,row=>row[k]/N);
  const extremum=fn=>{const v=Math.max(...pairs.map(fn));return pairs.filter(row=>fn(row)===v).map(p=>[p.a,p.b,p.cov])};
  summary.lanes[lane]={pairs:pairs.length,verifiedLists:atlas.length*N,values,
    maxSigned:extremum(r=>r.cov),minSigned:extremum(r=>-r.cov),maxAbs:extremum(r=>r.abs),
    directed:600,increment:summarize(directed.filter(d=>d.lane===lane),r=>r.extraWhole),
    normalizedRegret:summarize(pairs,r=>r.cov*r.cov/2)};
}
mkdirSync(dest,{recursive:true});assert.equal(readdirSync(dest).length,0,'Never overwrite earlier analysis');
function save(name,body){writeFileSync(path.join(dest,name),body,{encoding:'utf8',flag:'wx'})}
function csv(name,table){const fields=Object.keys(table[0]);
  save(name,[fields.join(','),...table.map(r=>fields.map(k=>r[k]).join(','))].join('\n')+'\n');}
csv('pairs.csv',all);csv('directed.csv',directed);
save('summary.json',JSON.stringify(summary,null,2)+'\n');save('inputs.json',JSON.stringify(inputs,null,2)+'\n');
console.log(JSON.stringify({lanes:Object.keys(summary.lanes),rows:all.length,directed:directed.length,
    verified:Object.values(summary.lanes).reduce((s,l)=>s+l.verifiedLists,0)}));
