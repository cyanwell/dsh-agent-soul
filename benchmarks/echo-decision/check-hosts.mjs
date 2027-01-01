// node check-hosts.mjs <agent-soul-kernel> <echo-decision> <empty-directory>
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync, readdirSync } from 'node:fs';
import { resolve, join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const names=['shared','withdraw','screen','gaps','adaptive','regret','bounds'];
const [host,standalone,out]=process.argv.slice(2);
assert(host&&standalone&&out);
mkdirSync(out,{recursive:true});assert.equal(readdirSync(out).length,0);
const fixtures=resolve(dirname(fileURLToPath(import.meta.url)),'../../native/echo-decision/fixtures');
const env={};for(const key of ['SystemRoot','WINDIR'])if(process.env[key])env[key]=process.env[key];
function run(exe,args,input){
  const result=spawnSync(resolve(exe),args,{shell:false,windowsHide:true,env,input,
    cwd:resolve(out),timeout:30000,maxBuffer:524289,encoding:'utf8'});
  assert.equal(result.status,0,result.error?.code??result.stderr);
  assert.equal(result.stderr,'');
  const reply=JSON.parse(result.stdout);
  assert(reply.ok&&reply.shadow&&!reply.grantsPermission&&!reply.applied&&!reply.automaticDelivery);
  return reply;
}
const done={};
for(const name of names){
  const data=readFileSync(join(fixtures,name+'.json'));
  const a=run(host,['--echo-decision'],data),b=run(standalone,[],data);
  assert.deepEqual(a,b);done[name]=a;
}
assert.equal(readdirSync(out).length,0);
const r=done.regret.report;
const pair=r.candidates.find(q=>q.first==='both'), safe=r.candidates.find(q=>q.first==='reserve');
assert.equal(pair.independent,4); assert.equal(safe.independent,8);
assert.equal(r.optimalRegion.fromPpm.numerator,80000);
assert.equal(r.optimalRegion.fromPpm.denominator,1);
assert.equal(r.optimalRegion.throughPpm.numerator,200000);
for(let k=0;k<=200;k++){
  const expected=k/10;
  for(const [entry,truth] of [[pair,expected],[safe,8]]){
    const ratio=(k*1000-entry.lowerPpm)/(entry.upperPpm-entry.lowerPpm);
    const v=entry.atLower*(1-ratio)+entry.atUpper*ratio;
    assert(Math.abs(v-truth)<1e-10);
  }
}
for(const [name,res] of Object.entries(done))
  writeFileSync(join(out,name+'.json'),JSON.stringify(res,null,2)+'\n',{flag:'wx'});
console.log('PASS: seven desktop/standalone replies, no implicit files, 201 exact-grid scenario comparisons.');
