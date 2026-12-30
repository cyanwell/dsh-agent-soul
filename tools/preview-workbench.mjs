#!/usr/bin/env node
// Read-only project overview, selective test suggestions, and preview gates.
// No model provider, public network service, installer or branch write.
import path from 'node:path';
import fs from 'node:fs';
import {fileURLToPath} from 'node:url';
import {spawnSync,execFileSync} from 'node:child_process';
import {inventory,impact,paths,projectRoot as root} from './workbench/inventory.mjs';
import {syncUiPresets} from './sync-ui-presets.mjs';
import {sync as syncProtocol} from './wanwo/sync.mjs';
import {listPayloadFiles} from './payload-policy.mjs';

const git=(...args)=>execFileSync('git',['--no-optional-locks',...args],{cwd:root,encoding:'utf8',windowsHide:true,stdio:['ignore','pipe','pipe']});
const source=rel=>fs.readFileSync(path.join(root,rel),'utf8').replace(/^\uFEFF/,'');
const classify=files=>[...new Set(files.flatMap(file=>{
  const tasks=[];
  if(/^(?:contracts\/(?:ui-|theme-)|themes\/|src\/web\/|tools\/ui\/)/.test(file))tasks.push('web');
  if(/^(?:native\/|contracts\/|src\/web\/routes\/|src\/harness\/)/.test(file))tasks.push('native');
  if(/^(?:mobile\/|contracts\/(?:ui-|theme-)|src\/harness\/wanwo-cards|src\/memory\/onechat-intent)/.test(file))tasks.push('mobile');
  if(/^(?:src\/(?:db|memory|session|harness|agent)\/|tools\/wanwo\/)/.test(file))tasks.push('memory');
  if(/^(?:src\/update|src\/web\/update-checker|tools\/(?:publish|release|payload)|package\.json)/.test(file))tasks.push('channels');
  if(/^(?:src|tools|test|plugins|benchmarks)\//.test(file))tasks.push('node');
  if(/^benchmarks\//.test(file))tasks.push('benchmark');
  return tasks;
}))].sort();

export function changeSet(){
  const tracked=new Set(paths(root));
  const base=git('diff','--name-only','-z','HEAD','--').split('\0').filter(Boolean);
  return [...new Set([...base,...paths(root,true).filter(p=>!tracked.has(p))])].sort();
}
export function changeImpact(files,report=inventory()){
  const slice=impact(report,files);
  const lanes=classify(slice.paths);
  return {...slice,lanes,manual:lanes.filter(k=>['web','mobile','native','channels'].includes(k))};
}
export function previewWork(log=JSON.parse(source('docs/preview-work.json'))){
  if(log?.schema!=='agentsoul.preview-work/1'||log.development!=='v4main'||log.stable!=='ASstable'||
    !Array.isArray(log.items)||!log.items.length)throw Error('Invalid preview work list');
  const entries=new Map(log.items.map(item=>[item.id,item]));
  if(entries.size!==log.items.length)throw Error('Duplicate work id');
  const seen=new Set(),active=new Set(),order=[];
  const visit=id=>{
    if(seen.has(id))return;
    const item=entries.get(id);
    if(!item||active.has(id)||!(/^[A-Z]+-\d+$/.test(id)))throw Error('Unknown or cyclic work id '+id);
    for(const field of ['owner','title','phase','current','next','accept','rollback','entry']){
      if(typeof item[field]!=='string'||!item[field].trim())throw Error(id+' needs '+field);
    }
    if(!/^P[012]$/.test(item.priority)||!Array.isArray(item.depends)||
       path.isAbsolute(item.entry)||item.entry.includes('..')||!fs.existsSync(path.join(root,item.entry)))
      throw Error('Invalid work item '+id);
    active.add(id);item.depends.forEach(visit);active.delete(id);seen.add(id);order.push(id);
  };
  log.items.forEach(item=>visit(item.id));
  return {...log,order,total:entries.size,network:false,publish:false};
}
// Compare the selected UI actions to manually reviewed, unique statement
// anchors. Moving a statement within its file is fine. A missing or ambiguous
// anchor needs review. A successful trace does not execute the action.
export function traceActions(input=JSON.parse(source('docs/preview-actions.json')),report=inventory(),read=source){
  if(input?.schema!=='agentsoul.preview-actions/1'||!Array.isArray(input?.items)||!input.items.length)
    throw Error('Invalid UI action list');
  const known=new Set(report.files.map(f=>f.file));
  const pages=new Map(report.pages.map(p=>[p.file,p]));
  const text=new Map(),used=new Set(),rows=[],pending=[];
  const trim=s=>s.trim().replace(/\s+/g,' ');
  function resolve(file,statement){
    if(!file?.startsWith('src/')||!known.has(file)||file.includes('..')||file.includes('\\')||
       typeof statement!=='string'||!statement.trim())throw Error('unknown source or missing anchor');
    if(!text.has(file))text.set(file,read(file).split(/\r?\n/).map(trim));
    const lines=text.get(file),key=trim(statement);
    const first=lines.indexOf(key);
    if(first<0||first!==lines.lastIndexOf(key))throw Error('missing or ambiguous anchor in '+file);
    return file+':'+(first+1);
  }
  for(const row of input.items){
    const {id,name,page,effect,action,check}=row;
    const key=page+'#'+id;
    try{
      if(used.has(key)||![id,name,page,effect,action,check].every(t=>typeof t==='string'&&t.trim()))throw Error('invalid or duplicate action');
      used.add(key);
      const list=pages.get(page)?.controls?.filter(c=>c.id===id)||[];
      const where=list[0]?.listener;
      if(list.length!==1||!where||where.selector!=='#'+id)throw Error('missing or ambiguous listener');
      if(/^POST |^GET /.test(action)&&!row.receiver)throw Error('receiver required');
      const ends=[row.receiver,row.alt].filter(Boolean).map(part=>resolve(part.file,part.code));
      rows.push({id,name,effect,button:page+':'+list[0].line,listener:where.file+':'+where.line,
        match:where.via,call:resolve(where.file,row.client),action,handlers:ends,check});
    }catch(error){pending.push({page,id,error:error.message});}
  }
  return {schema:'agentsoul.action-trace/1',ok:!pending.length,total:input.items.length,
    scope:input.scope,executed:false,network:false,rows,pending};
}
export function payloadReport(base=root){
  const all=paths(base,true),tracked=new Set(paths(base));
  const packaged=new Set(listPayloadFiles(base));
  const needs=all.filter(rel=>/^(?:src\/|contracts\/|themes\/|plugins\/|native\/agent-soul-desktop\/(?:src\/|assets\/v22\/themes\/)|mobile\/android\/(?:app|soulcore)\/src\/main\/|mobile\/crates\/)/.test(rel)
    &&!/(?:\/tests?\/|\.test\.mjs$|-selftest\.mjs$)/.test(rel));
  const unresolved=needs.filter(p=>!tracked.has(p));
  const wallpaper=JSON.parse(fs.readFileSync(path.join(base,'themes/agentsoul-ion/manifest.json'),'utf8').replace(/^\uFEFF/,''));
  const required=[
    'contracts/theme-bindings.v1.json','contracts/ui-presets.v1.json','src/update/portable-apply.ps1',
    'src/web/onechat.html','src/web/shared/onechat.css','src/web/shared/onechat.js',
    'src/web/shared/wallpaper.js','src/web/shared/preset-catalog.js','src/web/shared/preset-ui.js',
    'src/web/shared/preset-ui.css','src/web/shared/ui-components.js',
    'src/web/shared/echo-hub.css','src/web/shared/echo-hub.js',
    'src/web/routes/onechat-routes.mjs','src/web/routes/echo-workspace.mjs',
    'src/memory/echo-context-scheduler.mjs','src/memory/echo-context-evidence.mjs','src/memory/onechat-intent.mjs','src/memory/echo-hub.mjs',
    'src/harness/persistent-run.mjs','src/harness/onechat.mjs','src/harness/wanwo-advisor.mjs','src/harness/wanwo-cards.json',
    'src/harness/wanwo-workflow.json','src/harness/wanwo-workflow.mjs','src/harness/wanwo-trials.mjs','src/harness/wanwo-kit.mjs',
    ...wallpaper.wallpaperGallery.map(x=>'themes/agentsoul-ion/'+x.asset)
  ];
  const missing=required.filter(p=>!packaged.has(p)||!fs.existsSync(path.join(base,p)));
  const buildInputs=[
    'native/agent-soul-desktop/src/ion_oneshot.rs','native/agent-soul-desktop/src/app_background.rs',
    'native/agent-soul-desktop/src/theme_center/layers.rs','native/agent-soul-desktop/src/panels/echo_panel/hub.rs',
    'native/agent-soul-desktop/src/workspace/onechat.rs','native/agent-soul-desktop/src/workspace/onechat_surface.rs',
    'native/agent-soul-desktop/src/ui_preset.rs',
    'native/agent-soul-desktop/src/ui_preset_data.rs',
    ...wallpaper.wallpaperGallery.map(x=>'native/agent-soul-desktop/assets/v22/themes/agentsoul-ion/'+x.asset),
    ...['chat/OneChatPolicy','chat/OneChatScreen','chat/TopicGrammar','chat/LocalAdvisor','chat/AdvisorCatalog','theme/UiPreset']
      .map(k=>'mobile/android/app/src/main/kotlin/dev/agentsoul/mobile/ui/'+k+'.kt'),
  ];
  const missingBuildInputs=buildInputs.filter(p=>!tracked.has(p)||!fs.existsSync(path.join(base,p)));
  const leak=[...packaged].filter(p=>/^tools\/(?:workbench|ui|wanwo)\//.test(p));
  return {schema:'agentsoul.preview-payload/1',ok:!missing.length&&!missingBuildInputs.length&&!unresolved.length&&!leak.length,
    required:required.length,buildInputs:buildInputs.length,missingBuildInputs,
    included:packaged.size,untracked:unresolved,missing,developmentOnly:leak};
}
function run(title,exe,args){
  const started=Date.now();
  const r=spawnSync(exe,args,{cwd:root,env:{...process.env,PYTHONUTF8:'1',PYTHONDONTWRITEBYTECODE:'1',
    AGENT_SOUL_NO_UPDATE_CHECK:'1'},encoding:'utf8',maxBuffer:16*1024*1024,windowsHide:true,timeout:240000});
  const result={title,pass:r.status===0,elapsedMs:Date.now()-started};
  if(!result.pass){
    const text=[r.error?.code,r.stdout,r.stderr].filter(Boolean).join('\n');
    const tap=[...text.matchAll(/^\s*not ok \d+ - [^\n]+(?:\r?\n {2}[^\n]*){0,18}/gm)].map(m=>m[0].trim());
    const important=text.split('\n').filter(s=>/^\s*(?:Error|.*Error:|failed |FAIL|⛔)/.test(s));
    const detail=tap.length?tap.join('\n'):important.length?important.join('\n'):text;
    console.error(title+'\n'+detail.slice(0,3200));
  }
  return result;
}
export function check({contracts=false}={}){
  const node=process.execPath;
  const frames=syncUiPresets(),protocol=syncProtocol(),work=previewWork();
  const tests=[
    {title:'Three preset targets',pass:frames.ok,...frames},
    {title:'Workflow graph',pass:protocol.ok,...protocol},
    {title:'Work items, dependencies and source locations',pass:true,total:work.total},
    run('Theme tokens',node,['tools/sync-theme-tokens.mjs','--check']),
    run('Style and interaction rules',node,['tools/ui-design-gate.mjs']),
  ];
  if(!contracts){
    const actions=traceActions();
    tests.push({title:'Reviewed UI action anchors',pass:actions.ok,total:actions.total,pending:actions.pending});
    if(!actions.ok)console.error(JSON.stringify(actions.pending));
    tests.push(run('Theme source packages',node,['tools/audit-themes.mjs','--profile','community','--all']));
    tests.push(run('OneChat, ECHO, prompts, appearance and channel policy',node,[
      '--require','./tools/ui/loopback-only.cjs','--test','--test-concurrency=1',
      'test/wanwo-trials.test.mjs','test/echo-shortlist-preview.test.mjs',
      'test/onechat-harness.test.mjs','test/echo-hub-preview.test.mjs','test/echo-context-history.test.mjs','test/v463-composer-assist.test.mjs',
      'test/appearance-layers.test.mjs','test/preview-release-policy.test.mjs','test/preview-workbench.test.mjs',
    ]));
    tests.push(run('Wanwo trial parity',node,['tools/wanwo/check-rsi.mjs']));
    tests.push(run('Reference workflow',process.env.PYTHON||'python',['-I','-B','tools/wanwo/kernel/test_kernel.py','-v']));
    tests.push(run('Versioned file references',node,['tools/wanwo/kernel/file_refs.mjs','--selftest']));
  }
  return {schema:'agentsoul.preview-check/1',ok:tests.every(x=>x.pass),tests};
}
function main(){
  const [cmd='check',...args]=process.argv.slice(2);
  let result;
  switch(cmd){
    case 'check':result=check({contracts:args.includes('--contracts')});break;
    case 'inventory':{
      const report=inventory();
      result=args.includes('--all')?report:{metrics:report.metrics,areas:report.areas,largest:report.largest.slice(0,12),
        missing:report.missing,unknown:report.endpoints.filter(x=>x.evidence==='needs-trace')};
      break;
    }
    case 'impact':{
      const paths=args.length?args:changeSet();
      const report=changeImpact(paths);
      const {paths:visited,...summary}=report;
      result={...summary,scope:paths.length?'affected-files':'no-changes'};
      break;
    }
    case 'actions':result=traceActions();break;
    case 'payload':result=payloadReport();break;
    case 'work':result=previewWork();break;
    case 'plan':{
      const version=JSON.parse(source('package.json')).version;
      const m=/^(\d+\.\d+)\.(\d+)(?:-preview\.(\d+))?$/.exec(version);
      if(!m)throw new Error('Set an explicit preview version');
      result={currentSource:version,suggested:m[1]+'.'+(+m[2]+(m[3]?0:1))+'-preview.'+(Number(m[3]||0)+1),
        development:'v4main',stable:'ASstable',prerelease:true,network:false,publish:false};
      break;
    }
    default:throw Error('Expected check [--contracts], inventory [--all], impact [files…], work, actions, payload or plan');
  }
  console.log(JSON.stringify(result,null,2));
  if(result.ok===false)process.exitCode=1;
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url))main();
