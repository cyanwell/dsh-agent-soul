// Material left unseen after the first two policy checks. Use every eligible
// new paragraph in the remaining original dev data and the CMRC trial file.
// This is not a fresh domain. Report the two strata separately.
import {readFileSync,writeFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
const [dev,prior,cmrc,trial,outEn,outZh]=process.argv.slice(2);
if(!outZh)throw Error('dev-v2.0.json original-280.json cmrc2018_dev.json cmrc2018_trial.json fresh-en.json fresh-zh.json');
const read=f=>JSON.parse(readFileSync(f,'utf8'));
const sha=s=>createHash('sha256').update(s).digest('hex');
const seed='echo-44-final-text-holdout-v1';
const ordered=qs=>qs.slice().sort((a,b)=>sha(seed+a.id).localeCompare(sha(seed+b.id)));
const key=s=>sha(s.normalize('NFKC').toLowerCase().replace(/\s+/gu,' ').trim());
const ptr=p=>'article-'+sha(p.context).slice(0,18);
const used=new Set(read(prior).rows.map(r=>r.source));
if(used.size!==140)throw Error('wrong baseline');
const oldTexts=new Set(),oldQuestions=new Set();
for(const file of [dev,cmrc]) for(const a of read(file).data)for(const p of a.paragraphs){
  if(file===dev&&!used.has(ptr(p)))continue;
  oldTexts.add(key(p.context));
  p.qas.forEach(q=>oldQuestions.add(key(q.question)));
}
for(const [path,out] of [[dev,outEn],[trial,outZh]]){
  const rows=[];
  for(const a of read(path).data)for(const p of a.paragraphs){
    if(oldTexts.has(key(p.context)))continue;
    const fresh=p.qas.filter(q=>!oldQuestions.has(key(q.question)));
    const selected=path===dev?[false,true].map(flag=>ordered(fresh.filter(q=>q.is_impossible===flag))[0]):fresh;
    if(!selected.length||selected.includes(undefined))continue;
    oldTexts.add(key(p.context));
    for(const q of selected){
      oldQuestions.add(key(q.question));
      rows.push({id:q.id,cluster:sha(a.title).slice(0,16),source:ptr(p),missing:q.is_impossible??false});
    }
  }
  if(new Set(rows.map(r=>r.id)).size!==rows.length)throw Error('duplicate questions');
  const header={seed,dataset:sha(readFileSync(path)),manifest:sha(JSON.stringify(rows)),count:rows.length,
    articles:new Set(rows.map(r=>r.cluster)).size,paragraphs:new Set(rows.map(r=>r.source)).size};
  writeFileSync(out,JSON.stringify({...header,rows},null,2)+'\n',{flag:'wx'});
  console.log(header);
}
