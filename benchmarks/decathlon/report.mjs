// Build an offline, single-file season + dual-track 3,000 report.
// Only sealed fictional S1 sources and sanitized decathlon-3000-summary.json metadata are bundled.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {grade} from './score.mjs';
import {checkSeals} from './replay.mjs';
const here=path.dirname(fileURLToPath(import.meta.url));
const read=relative=>fs.readFileSync(path.join(here,relative),'utf8').replaceAll('\r','');
export function report({include3000=true}={}){
 const {rows}=checkSeals();
 const data=grade(path.join(here,'records/luna-s1.jsonl'));
 const script=read('fixtures/island.jsonl').trim().split('\n').map(JSON.parse);
 const notes=JSON.parse(read('judge/season-notes.json'));
 const scored=new Set(data.tracks.flatMap(t=>t.items.map(q=>q.turn)));
 assert.ok(Object.keys(notes).every(n=>scored.has(Number(n))));
 data.notes=notes;
 data.conversation=script.map((q,i)=>({turn:q.turn,session:q.night,query:q.text,answer:rows[i].text,
   base:rows[i].base,extra:rows[i].extra,recent:rows[i].recent,promptHash:rows[i].digest}));
 const summaryPath=path.join(here,'decathlon-3000-summary.json');
 if(include3000 && fs.existsSync(summaryPath)){
   data.decathlon3000=JSON.parse(read('decathlon-3000-summary.json'));
 }
 return read('report/view.html').replace('/*@style*/',()=>read('report/report.css'))
  .replace('/*@client*/',()=>read('report/report.js'))
  .replace('/*@payload*/',()=>JSON.stringify(data).replaceAll('<','\\u003c').replaceAll('>','\\u003e').replaceAll('&','\\u0026'));
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 if(!process.argv[2])throw new Error('Supply an output file or directory');
 const target=path.resolve(process.argv[2]);
 const out=target.toLowerCase().endsWith('.html')?target:path.join(target,'index.html');
 fs.mkdirSync(path.dirname(out),{recursive:true});
 fs.writeFileSync(out,report());
 console.log('Season 01 + v4.0 3,000 Dual-Track · '+fs.statSync(out).size+' bytes -> '+out);
}
