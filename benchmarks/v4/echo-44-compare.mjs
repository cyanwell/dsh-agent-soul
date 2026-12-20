// Paired by question. Resample whole source articles, never individual turns.
import { readFileSync } from 'node:fs';
const read = f=>JSON.parse(readFileSync(f,'utf8'));
const [before,after]=process.argv.slice(2).map(read);
if(JSON.stringify(before.policy)!==JSON.stringify(after.policy))throw Error('unpaired protocol');
const a=new Map(before.rows.map(r=>[r.id,r])),b=new Map(after.rows.map(r=>[r.id,r]));
if(a.size!==before.policy.n||b.size!==a.size||before.rows.length!==a.size||after.rows.length!==a.size)
  throw Error('incomplete or duplicated cases');
const quantile=(xs,p)=>[...xs].sort((x,y)=>x-y)[Math.ceil(xs.length*p)-1];
let seed=4417;
const index=n=>Math.floor(n*((seed=(Math.imul(1664525,seed)+1013904223)>>>0)/4294967296));
function score(missing,metric){
  const groups=new Map(),t=[0,0,0,0,0];
  for(const r of a.values()){
    const other=b.get(r.id);
    if(!other || other.missing!==r.missing||other.cluster!==r.cluster||other.source!==r.source)throw Error('pair mismatch');
    if(missing!==r.missing)continue;
    const u=+r[metric],v=+other[metric];
    if(![0,1].includes(u)||![0,1].includes(v))throw Error('non-binary outcome');
    const g=groups.get(r.cluster)??[0,0];
    g[0]+=v-u;g[1]++;groups.set(r.cluster,g);
    t[0]+=u;t[1]+=v;t[2]++;t[3]+=+(u>v);t[4]+=+(v>u);
  }
  const pairs=[...groups.values()],samples=[];
  for(let sample=0;sample<10000;sample++){
    let total=0,n=0;
    for(let j=0;j<pairs.length;j++){
      const [d,c]=pairs[index(pairs.length)];
      total+=d;n+=c;
    }
    samples.push(total/n);
  }
  return {before:t[0],after:t[1],n:t[2],lost:t[3],gained:t[4],clusters:pairs.length,
    difference:(t[1]-t[0])/t[2],interval:[quantile(samples,.025),quantile(samples,.975)]};
}
const describe = rows=>({
  hints:rows.filter(r=>r.hint).length, bodyChars:rows.reduce((a,r)=>a+r.bodyChars,0),
  median:quantile(rows.map(r=>r.ms),.5),p95:quantile(rows.map(r=>r.ms),.95)
});
console.log(JSON.stringify({T:score(false,'correct'),F:score(true,'received'),before:describe(before.rows),after:describe(after.rows)},null,2));
