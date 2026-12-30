// Offline protocol parity. The application uses plain JS and has no Python
// dependency. Only the development gate runs the reference implementation.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {evaluateTrialBlocks} from '../../src/harness/wanwo-trials.mjs';

const source=fileURLToPath(new URL('trials.py', import.meta.url));
function python(flag, payload){
  const result=spawnSync(process.env.PYTHON||'python',['-I','-B','-X','utf8',source,flag],{
    windowsHide:true,encoding:'utf8',timeout:30000,input:payload && JSON.stringify(payload),
  });
  if(result.error)throw result.error;
  assert.equal(result.status,0,result.stderr.slice(-700));
  return JSON.parse(result.stdout);
}
const self=python('--selftest');
assert(self.ok&&self.selftestPassed>=24);
const strong={S:.25,h:0,D_F:.25,D_T:.25,I:.25,A:.25,J:.25,J_plus:.25,A_K:.25};
function series(n,change=()=>({})){
  return Array.from({length:n},(_,i)=>({cluster:'family-'+i,...strong,...change(i)}));
}
const groups=[
  series(1),series(84),series(85),series(120),series(120,()=>({h:.2})),
  series(120,()=>({D_F:-.1})),series(120,()=>({I:-.05})),
  series(120,()=>({J_plus:-.04})), series(240,i=>({S:i%6?0.35:-0.5})),
  series(85).map((b,i)=>i?b:{cluster:b.cluster,infra_missing:true}),
];
const refs=python('--compare',groups);
assert.equal(refs.length,groups.length);
let comparisons=0;
for(const [i,blocks] of groups.entries()){
  const app=evaluateTrialBlocks({blocks});
  assert.equal(app.highestPassedGate,refs[i].highestPassedGate);
  assert.equal(app.status,'provisional');
  for(const gate of app.gates){
    const py=refs[i].gates[gate.id];
    assert.equal(gate.passed,py.passed);
    for(const [key,metric] of Object.entries(gate.metrics)){
      const expected=py[key==='h'?'neg_h':key];
      assert(Math.abs(metric.logE-expected.log_e)<1e-9);
      assert.equal(metric.passed,expected.passed);
      comparisons++;
    }
  }
}
console.log(JSON.stringify({ok:true,tests:self.selftestPassed,sets:groups.length,comparisons,applied:false}));
