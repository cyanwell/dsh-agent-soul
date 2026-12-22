import test from 'node:test';
import assert from 'node:assert/strict';
import { compileWorlds, nextRead, projectRole } from '../src/memory/echo-event-worlds.mjs';
import { effectEnvelope } from '../src/memory/echo-causal-bounds.mjs';
import { diagnoseEventSidecar, eventDiagnosticsForRecall } from '../src/memory/echo-event-sidecar.mjs';
import { expandChineseLexical } from '../src/db/echo-lexical-expansion.mjs';
import { projectTopicCard } from '../src/memory/echo-topic-card.mjs';
import { classifyExternalDelivery, filterSpokenByDefault } from '../src/adapters/outbox.mjs';
import { ledgerSessionIdForContext } from '../src/adapters/mcp-tools.mjs';
import { readFileSync } from 'node:fs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../src/organs/ledger-service.mjs';

test('sidecar diagnostic preserves every recall field byte-for-byte', () => {
  const row0 = Object.freeze({ ptr:'p', rank:1, score:.9, excerpt:'原文', tokenCount:7 });
  const row1 = Object.freeze({ ptr:'q', rank:2, score:.8, excerpt:'次文', tokenCount:5 });
  const result = Object.freeze({
    results: Object.freeze([row0, row1]),
    filtered: Object.freeze(['same']),
    budget: 20,
    tokenCount: 12,
  });
  const before = JSON.stringify(result);
  const wrapped = eventDiagnosticsForRecall(result);
  assert.equal(JSON.stringify(result), before);
  assert.equal(wrapped.eventDiagnostics.scope, 'feasible');
  assert.equal(wrapped.eventDiagnostics.annotations.length, 1);
  assert.equal(wrapped.eventDiagnostics.annotations[0].identity, 'unresolved');
  assert.equal(wrapped.eventDiagnostics.readOnly, true);
  assert.equal(wrapped.eventDiagnostics.affectsRecall, false);
  assert.deepEqual(Object.keys(result), ['results','filtered','budget','tokenCount']);
});

test('sidecar fail-closes on allowed:false without leaking sensitive fields', () => {
  const deniedRow = Object.freeze({
    id: 'secret-id',
    ptr: 'secret-ptr',
    allowed: false,
    excerpt: 'TOP_SECRET_BODY_DO_NOT_LEAK',
    atom: { scope: 'secret', key: 'hidden' },
  });
  const diag = diagnoseEventSidecar(
    [{ id: 'a', allowed: true }, deniedRow, { id: 'b', allowed: true }],
    [{ left: 'a', right: 'b' }],
  );
  assert.equal(diag.scope, 'incomplete');
  assert.equal(diag.annotations[0].identity, 'unresolved');
  assert.equal(diag.annotations[0].reason, 'incomplete');
  const serialized = JSON.stringify(diag);
  assert.equal(serialized.includes('TOP_SECRET_BODY_DO_NOT_LEAK'), false);
  assert.equal(serialized.includes('secret-id'), false);
  assert.equal(serialized.includes('secret-ptr'), false);
});

test('sidecar whitelists fields and assigns unique non-empty ids across multi-source/dirty rows', () => {
  const diag = diagnoseEventSidecar([
    { echoSourceId: 'srcA', ptr: 'shared-ptr', revision: '1', atom: 'dirty-string', clock: '', occurred: [20, 10], excerpt: 'x' },
    { echoSourceId: 'srcB', ptr: 'shared-ptr', revision: '1', phase: { scope: 'only-scope' }, episode: 42 },
    { echoSourceId: 'srcC', revision: '1', clock: 'desk', occurred: [10, 10], timeBasis: 'certified' },
  ]);
  assert.equal(diag.scope, 'feasible');
  assert.equal(diag.annotations.length, 3);
  const ids = new Set(diag.annotations.flatMap((a) => [a.left, a.right]));
  assert.equal(ids.size, 3);
  for (const id of ids) {
    assert.equal(typeof id, 'string');
    assert.ok(id.trim().length > 0);
  }
});

test('sidecar prevents worldOptions.mentions from overriding filtered mentions or bypassing allowed:false', () => {
  const injected = [{ id: 'evil1', allowed: true }, { id: 'evil2', allowed: true }];
  const blocked = diagnoseEventSidecar(
    [{ id: 'denied', allowed: false }],
    [{ left: 'evil1', right: 'evil2' }],
    { worldOptions: { mentions: injected } },
  );
  assert.equal(blocked.scope, 'incomplete');

  const safeOnly = diagnoseEventSidecar(
    [{ id: 'ok1', allowed: true }, { id: 'ok2', allowed: true }],
    [],
    { worldOptions: { mentions: injected } },
  );
  assert.equal(safeOnly.scope, 'feasible');
  assert.equal(safeOnly.annotations.length, 1);
  assert.equal(safeOnly.annotations[0].left, 'ok1');
  assert.equal(safeOnly.annotations[0].right, 'ok2');
});

test('STN closure, device offsets, identity SAT and bounded nextRead', () => {
  const graph = compileWorlds({ mentions:[
    { id:'a', clock:'desk', occurred:[10,10], timeBasis:'certified' },
    { id:'b', clock:'phone', occurred:[12,12], timeBasis:'certified' },
    { id:'c', atom:{ scope:'receipt', key:'same' } },
  ], clockOffsets:{ desk:[0,0], phone:[-1,1] }, equal:[['a','c']] });
  assert.equal(graph.state,'feasible');
  assert.equal(graph.compare('a','c').identity,'same');
  assert.deepEqual(graph.compare('a','b').lag,[1,3]);
  assert.equal(compileWorlds({ mentions:Array.from({length:97},(_,i)=>({id:String(i)})) }).state,'incomplete');
  const worlds=[{answer:'x',outcomes:{read:['a']}},{answer:'y',outcomes:{read:['b']}}];
  assert.deepEqual(nextRead(worlds,[{id:'read',allowed:true,cost:1}]),{id:'read',cost:1,gain:1,worst:1});
  assert.equal(nextRead(worlds.map(w=>({...w,outcomes:{read:[null]}})),[{id:'read',allowed:true,cost:1}]),null);
  assert.equal(nextRead(worlds.map(w=>({...w,answer:'x'})),[{id:'read',allowed:true,cost:1}]),null);
  const conflict=compileWorlds({mentions:[{id:'x',atom:{scope:'s',key:'1'}},{id:'y',atom:{scope:'s',key:'2'}}],equal:[['x','y']]});
  assert.equal(conflict.state,'identity-conflict');
  assert.equal(projectRole(graph,'a','role',[{root:'r',mention:'a',role:'role',value:0,status:'asserted'}]).value,0);
});

test('causal sharp bounds preserve null versus zero and report impossible linkage', () => {
  const e=effectEnvelope({exposures:[0,1],results:[null,1],allowed:[[true,true],[true,true]]});
  assert.equal(e.state,'partial'); assert.deepEqual(e.range,[-1,1]);
  assert.equal(effectEnvelope({exposures:[0,1],results:[0,1],allowed:[[true,false],[true,false]]}).state,'no-feasible-linkage');
  assert.equal(effectEnvelope({exposures:[0],results:[0],allowed:[[true]]}).dMin,0);
  assert.equal(effectEnvelope({exposures:[0],results:[null],allowed:[[true]]}).dMin,0);
  assert.equal(effectEnvelope({exposures:Array(129).fill(0),results:Array(129).fill(null),allowed:[]}).state,'incomplete');
});

test('Chinese lexical expansion requires coverage and a real two-character entity', () => {
  const docs=[{id:'hit',text:'蚂蚁项目小时候的记录和预算变化'},{id:'noise',text:'小时候记得很多往事'}];
  const q='请问库里无蚂蚁的记录是否和小时候预算变化有关';
  const out=expandChineseLexical(q,docs,{enabled:true,exactTermCount:1});
  assert(out.added.some(x=>x.document.id==='hit'));
  assert(!out.added.some(x=>x.document.id==='noise'));
  assert.deepEqual(expandChineseLexical(q,docs,{enabled:false}).added,[]);
  assert.deepEqual(expandChineseLexical('库里无蚂蚁不能靠小时候凑过线',docs.filter(x=>!x.text.includes('蚂蚁')),{enabled:true,exactTermCount:0}).added,[]);
});

test('topic card exposes conflicts without choosing by timestamp and gates access', () => {
  assert.equal(projectTopicCard([{topic:'x',value:'a',status:'active'}]).code,'AUTH_REQUIRED');
  const card=projectTopicCard([{topic:'x',value:'a',status:'active',at:1,ref:'p1'},{topic:'x',value:'b',status:'active',at:2,ref:'p2'}],{authorized:true});
  assert.equal(card.items[0].state,'conflict'); assert.deepEqual(card.items[0].pointers,['p1','p2']);
});

test('only successful receipt is spoken; attempt is excluded by default', () => {
  const spoken={ok:true,status:'confirmed',messageId:'m'}; const attempt={ok:false,status:'failed'};
  assert.equal(classifyExternalDelivery(spoken).state,'spoken');
  assert.equal(classifyExternalDelivery(attempt).state,'attempt');
  assert.deepEqual(filterSpokenByDefault([spoken,attempt]),[spoken]);
});

test('native session IDs map deterministically to valid ledger UUIDs', async () => {
  const sid='s_0123456789abcdef'; const a=ledgerSessionIdForContext(sid);
  assert.match(a,/^[0-9a-f]{8}-[0-9a-f]{4}-5[0-9a-f]{3}-a[0-9a-f]{3}-[0-9a-f]{12}$/u);
  assert.equal(ledgerSessionIdForContext(sid),a);
  assert.notEqual(ledgerSessionIdForContext('s_1111111111111111'),a);
  assert.equal(ledgerSessionIdForContext('123e4567-e89b-12d3-a456-426614174000'),'123e4567-e89b-12d3-a456-426614174000');
  const ledger=createLedgerService({ dbPath:':memory:', defaultSessionId:SYSTEM_SEED_SESSION_ID });
  try {
    const written=await ledger.append({ type:'fact', text:'session mapping regression', sessionId:a, ref:`session:${sid}` });
    assert.equal(written.ok,true);
    assert(Number.isInteger(written.row?.rowId));
  } finally { ledger.close(); }
});

test('mount-preflight stays isolated and fails the process on any write failure', () => {
  const source=readFileSync(new URL('../tools/mount-preflight.mjs',import.meta.url),'utf8');
  assert.match(source,/mkdtempSync\(path\.join\(os\.tmpdir\(\)/u);
  assert.match(source,/const sessionDir = path\.join\(dataDir, 'sessions', SESSION\)/u);
  assert.match(source,/process\.exitCode = 1/u);
  assert.match(source,/removeDirWithRetry\(tmpHome\)/u);
  assert.doesNotMatch(source,/path\.join\([^\n]*'sessions', SESSION\)[\s\S]{0,180}rmSync\(sessionDir/u);
});
