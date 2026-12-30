import assert from 'node:assert/strict';
import test from 'node:test';
import {sync} from '../tools/wanwo/sync.mjs';
import {changeImpact,previewWork,traceActions} from '../tools/preview-workbench.mjs';
import {impact,area,clickSites} from '../tools/workbench/inventory.mjs';

test('Impact traversal terminates on cycles and points to affected tests',()=>{
  const report={files:[
    {file:'src/memory/terms.mjs',imports:['src/memory/chain.mjs']},
    {file:'src/memory/chain.mjs',imports:['src/memory/terms.mjs']},
    {file:'test/source.test.mjs',imports:['src/memory/chain.mjs']},
    {file:'test/not-related.test.mjs',imports:[]},
  ]};
  const result=impact(report,['src/memory/terms.mjs']);
  assert.equal(result.reachable,3);
  assert.deepEqual(result.tests,['test/source.test.mjs']);
  assert.ok(changeImpact(['src/memory/terms.mjs'],report).lanes.includes('memory'));
  assert.deepEqual(changeImpact(['contracts/theme-bindings.v1.json'],report).lanes,['mobile','native','web']);
  assert.equal(area('native/experimental/pet-v2/pet_app.rs'),'experimental');
  assert.equal(area('native/agent-soul-desktop/src/main.rs'),'desktop');
});
test('The app workflow projection is generated from the portable reference',()=>{
  const x=sync();assert.ok(x.ok);
  assert.deepEqual([x.protocol,x.nodeCount,x.edgeCount,x.modules,x.groups],['V9.1',50,73,18,7]);
});
test('UI inventory locates imported shorthand, alias and class listeners without counting comments',()=>{
  const hits=clickSites([{file:'panel.js',text:[
    "const $=name=>document.getElementById('oc-'+name);",
    "const apply=$('apply');",
    "apply.onclick=send;",
    "$('close').onclick=$('cancel').onclick=close;",
    "box.querySelector('.custom').addEventListener('click',onClick);",
    "// $('fake').onclick=noop",
    "const btn=document.getElementById('run');",
    "btn.addEventListener('click',run);",
    "if (event.target.closest('#toggle')) toggle();",
  ].join('\n')}]);
  assert.equal(hits.get('#oc-apply').line,3);
  assert.equal(hits.get('#oc-cancel').file,'panel.js');
  assert.equal(hits.get('.custom').line,5);
  assert(!hits.has('#oc-fake'));
  // The listener is on line 8. Line 7 only declares the variable.
  assert.equal(hits.get('#run').line,8);
  assert.equal(hits.get('#toggle').delegated,true);
});
test('Strict release mode reports anonymous skips and unfinished tests instead of passing on exit code alone',async t=>{
  const fs=await import('node:fs');
  const path=await import('node:path');
  const os=await import('node:os');
  const {spawnSync}=await import('node:child_process');
  const {fileURLToPath}=await import('node:url');
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'as-gate-sample-'));
  t.after(()=>fs.rmSync(root,{recursive:true,force:true,maxRetries:3}));
  fs.mkdirSync(path.join(root,'test'));
  const gate=fileURLToPath(new URL('../tools/release/test-gate.mjs',import.meta.url));
  const use=(name,source)=>fs.writeFileSync(path.join(root,'test',name+'.test.mjs'),
    "import test from 'node:test';\n"+source);
  const check=()=>{
    const env={...process.env,AGENT_SOUL_PUBLIC_CHECKOUT:'0',TEST_GATE_PROGRESS:'0'};
    delete env.NODE_TEST_CONTEXT;
    const r=spawnSync(process.execPath,[gate,'--require-all'],{cwd:root,env,encoding:'utf8',timeout:45000,windowsHide:true});
    if(r.error)throw r.error;
    return {status:r.status,stats:JSON.parse(r.stdout.split('\n')[0])};
  };
  use('first',"test('done',()=>{});");
  const first=check();
  assert.equal(first.status,0);assert.equal(first.stats.counts.pass,1);
  use('another',"test.skip('a',()=>{}); test.todo('b');");
  const next=check();
  assert.equal(next.status,1);assert.equal(next.stats.incomplete,1);
  assert.equal(next.stats.counts.skipped,1);assert.equal(next.stats.counts.todo,1);
});
test('Work list rejects stale sources, missing acceptance and cyclic ownership dependencies',()=>{
  const log=previewWork();
  assert.equal(log.items.length,log.order.length);
  assert(log.order.indexOf('APP-01')<log.order.indexOf('SHIP-01'));
  for(const patch of [{entry:'../unknown'},{accept:''},{depends:[log.items[0].id]},{depends:['NO-99']}]){
    const copy=structuredClone(log);
    Object.assign(copy.items[0],patch);
    assert.throws(()=>previewWork(copy));
  }
});
test('UI inspection respects local button aliases and ignores value reads and handler cleanup',()=>{
  const hits=clickSites([{file:'actions.html',text:[
    '<script>',
    "function disable(){const btn=$('compact');btn.disabled=true;}",
    "for(const btn of items){btn.addEventListener('click', copyCode)}",
    "const old=$('append');",
    "old.onclick=()=>touch($('unrelated'));",
    "const other=$('other'); other.addEventListener('change', select);",
    "const d=$('confirm'); d.onclick=accept;",
    "$('confirm').onclick=null;",
    "$('compact').addEventListener('click', execute);",
    "/* $('pretend').onclick=ignore; */",
    "function decorated(){ const old=$('alternate'); old.onclick=reload; }",
    '</script>',
    '<script>old.onclick=somethingElse;</script>'
  ].join('\n')}]);
  assert.equal(hits.get('#compact').line,9);
  assert.equal(hits.get('#compact').via,'direct');
  assert.equal(hits.get('#append').line,5);
  assert.equal(hits.get('#alternate').line,11);
  assert.equal(hits.get('#confirm').line,7);
  for(const k of ['#unrelated','#other','#pretend'])assert.equal(hits.has(k),false);
});
test('Action trace fails on missing bindings, duplicate anchors and an absent service branch',()=>{
  const file='src/web/panel.html',server='src/web/routes.mjs';
  const item={id:'apply',name:'应用',page:file,effect:'配置',action:'POST /api/save',
    client:'await store();',receiver:{file:server,code:'write();'},check:'模拟写入冲突'};
  const report={files:[{file},{file:server}],pages:[{file,controls:[{id:'apply',line:1,
    listener:{selector:'#apply',file,line:12,via:'direct'}}]}]};
  const run=(items,service='write();')=>traceActions({schema:'agentsoul.preview-actions/1',items},report,
    path=>path===server?service:'\n\n   await store();');
  const ok=run([item]);
  assert.equal(ok.ok,true);assert.equal(ok.rows[0].call,file+':3');assert.equal(ok.executed,false);
  assert.equal(run([item],'write();\nwrite();').ok,false);
  assert.equal(run([{...item,id:'unknown'}]).ok,false);
  assert.equal(run([item],'stop();').ok,false);
  assert.equal(run([{...item,receiver:null}]).ok,false);
  assert.equal(run([item,item]).ok,false);
});
