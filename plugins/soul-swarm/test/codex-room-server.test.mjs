import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { RoomServer } from '../lib/codex-room-server.mjs';

function fixture(t) {
  const dataDir = mkdtempSync(join(tmpdir(),'swarm-thread-'));
  t.after(()=>rmSync(dataDir,{recursive:true,force:true}));
  let seq=0;
  return () => {
    const server=new RoomServer({_redact:x=>x},{dataDir});
    t.after(()=>server.close(true));
    server.start=async()=>{};
    server.trace=[];
    server.rpc=async(method,args)=>{
      server.trace.push({method,args});
      if(method==='thread/start') return {thread:{id:'thread-'+(++seq)}};
      if(method==='thread/resume'){
        if(server.stale) throw Error('missing');
        return {thread:{id:args.threadId}};
      }
      if(method==='turn/start') return {turn:{id:'turn-'+(++seq)}};
    };
    return server;
  };
}
const send=(s,room='room',member='member')=>s.chat(room,
  ({continued})=>continued?'delta':'history','low',()=>{},member);

test('fresh instance resumes the exact room/member thread with read-only policy',async t=>{
  const make=fixture(t), a=make();
  const id=await send(a);
  a.close(true);
  const b=make();
  assert.equal(await send(b),id);
  assert.equal(b.trace[0].method,'thread/resume');
  assert.equal(b.trace[0].args.sandbox,'read-only');
  assert.equal(b.trace[1].args.input[0].text,'delta');
  await assert.rejects(send(b),/busy/);
  b.cancel('room');
  assert.notEqual(await send(b,'room','other'),id);
  assert.notEqual(await send(b,'other'),id);
  b.forget('room');
  assert.notEqual(await send(make()),id);
});

test('stale thread falls back with full context and stores replacement',async t=>{
  const make=fixture(t), a=make(), id=await send(a);
  a.close(true);
  const b=make();
  b.stale=true;
  const next=await send(b);
  assert.notEqual(next,id);
  assert.deepEqual(b.trace.map(x=>x.method),['thread/resume','thread/start','turn/start']);
  assert.equal(b.trace[2].args.input[0].text,'history');
  b.close(true);
  assert.equal(await send(make()),next);
});

test('pause while opening cancels dispatch and does not create a stale mapping',async t=>{
  const make=fixture(t), a=make();
  const pending=send(a);
  const busy=assert.rejects(send(a),/busy/);
  a.cancel('room');
  await busy;
  await assert.rejects(pending,/cancelled/);
  assert.equal(a.trace.some(x=>x.method==='turn/start'),false);
});
