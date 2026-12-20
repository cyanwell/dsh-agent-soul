// A second, prospective check. Lock the material before touching the next
// policy. New paragraphs do not imply new topics. Never bundle the corpora.
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync} from 'node:fs';
const [devPath,trainPath,firstPath,cmrcPath,secondPath,chinesePath]=process.argv.slice(2);
if(!chinesePath) throw Error('dev-v2.0.json train-v2.0.json transfer-plan.json cmrc2018_dev.json second.json chinese.json');
const hash=x=>createHash('sha256').update(x).digest('hex');
const input=file=>JSON.parse(readFileSync(file,'utf8'));
const seed='echo-44-prospective-gaps-v1';
const sort=(xs,key)=>xs.map(v=>[hash(seed+key(v)),v]).sort(([a],[b])=>a<b?-1:a>b?1:0).map(([,v])=>v);
const train=input(trainPath),first=input(firstPath),dev=input(devPath);
const id=p=>'article-'+hash(p.context).slice(0,18);
const title=a=>hash(a.title).slice(0,16);
const normalized=s=>hash(s.normalize('NFKC').toLowerCase().replace(/\s+/gu,' ').trim());
const sources=new Set(first.rows.map(r=>r.source));
const seen=new Set(),seenTitles=new Set(dev.data.map(title)),seenQ=new Set();
if(first.dataset!==hash(readFileSync(trainPath))||first.manifest!==hash(JSON.stringify(first.rows)))throw Error('unfrozen transfer');
for(const corpus of [dev,train]){
  for(const a of corpus.data)for(const p of a.paragraphs){
    if(corpus===dev||sources.has(id(p))){
      seen.add(normalized(p.context));
      for(const q of p.qas)seenQ.add(normalized(q.question));
    }
  }
}
const data=[],zh=[];
for(const a of train.data){
  if(seenTitles.has(title(a)))continue;
  let pairs=0;
  for(const p of sort(a.paragraphs,p=>p.context)){
    if(seen.has(normalized(p.context)))continue;
    const choices=[false,true].map(m=>sort(p.qas.filter(q=>q.is_impossible===m&&!seenQ.has(normalized(q.question))),q=>q.id)[0]);
    if(choices.some(x=>!x)||normalized(choices[0].question)===normalized(choices[1].question))continue;
    seen.add(normalized(p.context));
    for(const q of choices){
      seenQ.add(normalized(q.question));
      data.push({id:q.id,cluster:title(a),source:id(p),missing:q.is_impossible});
    }
    if(++pairs===2)break;
  }
}
for(const a of input(cmrcPath).data)for(const p of a.paragraphs)for(const q of p.qas){
  if(!q.answers.length)throw Error('missing CMRC answers');
  zh.push({id:q.id,cluster:title(a),source:id(p),missing:false});
}
function freeze(path,file,rows){
  if(new Set(rows.map(r=>r.id)).size!==rows.length)throw Error('duplicate ids');
  const header={seed,dataset:hash(readFileSync(file)),manifest:hash(JSON.stringify(rows)),
    count:rows.length,articles:new Set(rows.map(r=>r.cluster)).size,paragraphs:new Set(rows.map(r=>r.source)).size};
  writeFileSync(path,JSON.stringify({...header,rows},null,2)+'\n',{flag:'wx'});
  console.log(header);
}
freeze(secondPath,trainPath,data);
freeze(chinesePath,cmrcPath,zh);
