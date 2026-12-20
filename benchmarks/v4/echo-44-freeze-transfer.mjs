import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync} from 'node:fs';
const [devFile,transferFile,output]=process.argv.slice(2);
if(!output)throw Error('use: node echo-44-freeze-transfer.mjs dev-v2.0.json train-v2.0.json transfer-plan.json');
const digest=s=>createHash('sha256').update(s).digest('hex');
const parse=f=>JSON.parse(readFileSync(f,'utf8'));
const dev=parse(devFile);
const raw=readFileSync(transferFile);
const titles=new Set(dev.data.map(x=>x.title)),known=new Set(dev.data.flatMap(a=>a.paragraphs.map(p=>digest(p.context))));
const seed='as44-evidence-transfer-v1';
const ordered=(xs,key)=>xs.map(o=>[digest(seed+key(o)),o]).sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0).map(x=>x[1]);
const rows=[],seen=new Set();
for (const a of JSON.parse(raw).data){
  if(titles.has(a.title))continue;
  const eligible=a.paragraphs.filter(p=>!known.has(digest(p.context))&&!seen.has(digest(p.context))&&[false,true].every(m=>p.qas.some(q=>q.is_impossible===m)));
  if(!eligible.length)continue;
  const p=ordered(eligible,x=>x.context)[0];
  seen.add(digest(p.context));
  for(const missing of [false,true]){
    const q=ordered(p.qas.filter(x=>x.is_impossible===missing),x=>x.id)[0];
    rows.push({id:q.id,cluster:digest(a.title).slice(0,16),source:'article-'+digest(p.context).slice(0,18),missing});
  }
}
const plan={seed,dataset:digest(raw),count:rows.length,articles:seen.size,manifest:digest(JSON.stringify(rows)),protocol:digest(readFileSync(new URL(import.meta.url))),rows};
if(rows.length<200||new Set(rows.map(r=>r.id)).size!==rows.length)throw Error('bad split');
writeFileSync(output,JSON.stringify(plan,null,2)+'\n',{flag:'wx'});
const {rows:_,...header}=plan;console.log(header);
