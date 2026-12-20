// Paired transport checks. Never let a newly recovered answer offset a lost
// old answer. Warnings stay visible in the original exposure denominator.
import {readFileSync} from 'node:fs';
const [left,right]=process.argv.slice(2);
if(!right)throw Error('echo-44-preservation.mjs reference.json candidate.json');
const read=f=>JSON.parse(readFileSync(f,'utf8'));
const before=read(left), after=read(right);
const same=(a,b)=>JSON.stringify(a)===JSON.stringify(b);
if(!same(before.policy,after.policy))throw Error('protocol drift');
const a=before.rows,b=after.rows;
if(a.length!==b.length||!a.length||a.length!==before.policy.n||new Set(a.map(r=>r.id)).size!==a.length)
  throw Error('missing or duplicate rows');
const stats={n:a.length,withPointers:0,changedPointers:0,changedScores:0,changedBodies:0,
  answerable:0,priorHits:0,currentHits:0,lostHits:0,newHits:0,omittedBodies:0,
  missing:0,priorExposure:0,currentExposure:0,newExposure:0,flaggedHits:0,flaggedMissing:0,
  missingFlag:0,advisoryRows:0};
const keys=row=>[row.id,row.cluster,row.source,row.missing];
for(const [i,x]of a.entries()){
  const y=b[i];
  if(!same(keys(x),keys(y)))throw Error('case order drift');
  for(const r of [x,y]){
    if(!r.source||!r.id||!Array.isArray(r.ptrs)||!Array.isArray(r.advisories)||
      !/^[0-9a-f]{64}$/u.test(r.deliveredDigest)||![r.received,r.correct,r.missing,r.flagged].every(t=>typeof t==='boolean')||
      r.correct&&(r.missing||!r.received)||r.ptrs.some(p=>p.length!==3||p[0]!==r.source||!p[1]))
      throw Error('incomplete evidence at row '+i);
  }
  stats.withPointers+=+(x.ptrs.length>0);
  stats.changedPointers+=+!same(x.ptrs.map(t=>t.slice(0,2)),y.ptrs.map(t=>t.slice(0,2)));
  stats.changedScores+=+!same(x.ptrs,y.ptrs);
  stats.changedBodies+=+(x.deliveredDigest!==y.deliveredDigest);
  stats.omittedBodies+=+(x.received&&!y.received);
  if(x.missing){
    stats.missing++;stats.priorExposure+=+x.received;stats.currentExposure+=+y.received;
    stats.newExposure+=+(!x.received&&y.received);
    stats.flaggedMissing+=+(y.received&&y.flagged);
  }else{
    stats.answerable++;stats.priorHits+=+x.correct;stats.currentHits+=+y.correct;
    stats.lostHits+=+(x.correct&&!y.correct);stats.newHits+=+(!x.correct&&y.correct);
    stats.flaggedHits+=+(y.correct&&y.flagged);
  }
  if(y.advisories.length){
    stats.advisoryRows++;
    if(!y.flagged)stats.missingFlag++;
  }
}
console.log(JSON.stringify(stats));
if(stats.changedPointers||stats.changedScores||stats.lostHits||stats.newExposure||stats.missingFlag)process.exitCode=1;
