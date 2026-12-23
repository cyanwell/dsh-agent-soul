import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import os from 'node:os';
import { createResearch } from '../src/memory/genesis-research.mjs';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'g2-smoke-'));
const config = { host:'127.0.0.1', port:0, dataDir:dir, workspace:dir, quiet:true, __managedTemp:true,
  llm:{ protocol:'openai', baseUrl:'http://127.0.0.1:9', apiKey:'', model:'mock' },
  context:{ maxFrames:20, windowTokens:128000 } };
let srv;
async function boot() {
  const store = new SessionStore(dir), tools = new ToolRegistry();
  const loop = new AgentLoop({ store, tools, config, llm:new LlmClient(config.llm) });
  srv = createServer({ store, loop, tools, config });
  await new Promise(r => srv.listen(0, config.host, r));
}
async function close() {
  srv.closeAllConnections();
  await new Promise(r => srv.close(r));
}
async function api(route, body, status=200) {
  const token = fs.readFileSync(path.join(dir,'token.txt'),'utf8').trim();
  const url = 'http://127.0.0.1:'+srv.address().port+'/api/'+(route==='sessions'?route:'echo/genesis/'+route);
  const res = await fetch(url,{ method:body?'POST':'GET', body:JSON.stringify(body),
    headers:{ 'Content-Type':'application/json','X-Soul-Token':status===401?'bad':token } });
  const data = await res.json();
  assert.equal(res.status,status,route+' '+data.error);
  return data;
}
try {
  await boot();
  await api('state',undefined,401);
  const {session:{id:sessionId}} = await api('sessions',{cwd:dir});
  assert.ok(sessionId);
  const query='编译参数 remap path prefix 有啥用？', correction='--remap-path-prefix';
  const state = async () => (await api('state')).state;
  const act = async (action,extra={},status) => (await api('action',{
    sessionId,action,revision:(await state()).revision,...extra },status)).state;
  await act('enable',{sessionId:'missing',mode:'energy'},400);
  await act('enable',{mode:'energy'});
  await act('confirm',{query,correction});
  const deadline = Date.now()+120000;
  while (!(await state()).ready) {
    await api('presence',{tray:false,onBattery:false});
    const s=await state();
    console.log(s.progress,s.summary);
    assert.ok(s.pending && Date.now()<deadline);
    await new Promise(r=>setTimeout(r,5000));
  }
  assert.ok((await act('apply')).active);
  await close();
  await boot();
  const lab=createResearch(dir);
  assert.ok((await state()).active);
  assert.equal(lab.expand(sessionId,query),query+' '+correction);
  await act('rollback');
  assert.equal(lab.expand(sessionId,query),query);
  assert.equal((await act('revoke')).enabled,false);
  console.log('G2 HTTP smoke passed');
} finally {
  if(srv?.listening) await close();
  fs.rmSync(dir,{recursive:true,force:true,maxRetries:5});
}
