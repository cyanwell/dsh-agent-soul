import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import {payloadReport} from '../tools/preview-workbench.mjs';
import {mkdtempSync, mkdirSync, writeFileSync, rmSync, readFileSync} from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {fileURLToPath} from 'node:url';
import {parseUpstreamReleasesPayload, evaluateDualChannelUpdate, createDualChannelUpdater,
  releaseMatchesTrack} from '../src/update/dual-channel-updater.mjs';

const root=fileURLToPath(new URL('../',import.meta.url));
const tmp=t=>{
  const dir=mkdtempSync(path.join(os.tmpdir(),'ags-preview-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true,maxRetries:3}));
  return dir;
};
const stable={tag:'v4.6.4',version:'4.6.4',branch:'ASstable',prerelease:false};
const preview={tag:'v4.6.5-preview.1',version:'4.6.5-preview.1',branch:'v4main',prerelease:true};
test('Ambiguous channel records cannot be recommended or reclassified from stale caches',()=>{
  for(const [track,bad] of [
    ['stable',preview], ['preview',stable], ['stable',{...stable,branch:'v4main'}],
    ['preview',{...preview,tag:stable.tag}], ['preview',{...preview,artifactsPending:true}],
    ['stable',{...stable,available:false}], ['stable',{...stable,prerelease:true}],
    ['preview',{...preview,assets:{installerUrl:'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.6.4/AgentSoul-Setup-4.6.4.exe'}}],
    ['preview',{...preview,draft:true}]
  ]){
    assert.equal(releaseMatchesTrack(bad,track),false);
    const {latestStable,latestPreview}=parseUpstreamReleasesPayload({channels:{[track]:bad}});
    assert.equal(latestStable,null);assert.equal(latestPreview,null);
    assert.equal(evaluateDualChannelUpdate({currentVersion:'1.0.0',prefs:{channel:'preview'},
      latestStable:track==='stable'?bad:null,latestPreview:track==='preview'?bad:null}).hasUpdate,false);
  }
  const parsed=parseUpstreamReleasesPayload([
    {tag_name:'v4.6.4',prerelease:false,target_commitish:'v4main'},
    {tag_name:'v4.6.9',prerelease:true}, {tag_name:'v5.0.0-rc.9',prerelease:false},
    {tag_name:'v5.0.0-rc.3',prerelease:true}
  ]);
  assert.equal(parsed.latestStable.branch,'ASstable');
  assert.equal(parsed.latestStable.tag,stable.tag);
  assert.equal(parsed.latestPreview.tag,'v5.0.0-rc.3');
});
test('Opting in after a stable-only check can find a newer preview at the next source',async t=>{
  const calls=[];
  const updater=createDualChannelUpdater({dataDir:tmp(t),currentVersion:stable.version,sources:['https://first.invalid/','https://second.invalid/'],
    fetchImpl:async url=>{
      calls.push(url);
      const payload=url.includes('first')?{channels:{stable,preview:{available:false}}}:{stable:{tag:'v4.3.1'},preview};
      return new Response(JSON.stringify(payload));
    }});
  const first=await updater.checkForUpdates();
  assert.equal(first.hasUpdate,false);assert.equal(calls.length,1);
  const second=await updater.checkForUpdates({enablePreviewOverride:true});
  assert.equal(second.latestStable.version,stable.version);
  assert.equal(second.recommendedRelease.tag,preview.tag);
  assert.equal(second.recommendedRelease.channel,'preview');
  assert.equal(calls.length,3);
  assert.equal(updater.getPrefs().enablePreviewUpdates,false);
  assert.equal((await updater.checkForUpdates()).hasUpdate,false);
  assert.equal(calls.length,3);
});
test('Local dry-runs select preview versions and preserve the live pointer',t=>{
  const dir=tmp(t);mkdirSync(path.join(dir,'app'));
  for(const [before,next] of [['4.6.4','4.6.5-preview.1'],['4.6.5-preview.9','4.6.5-preview.10']]){
    const f=path.join(dir,'app/current.txt');writeFileSync(f,before);
    const result=spawnSync(process.execPath,['tools/release.mjs','--dry'],{
      cwd:root,encoding:'utf8',env:{...process.env,AGENT_SOUL_PROD:dir},windowsHide:true
    });
    assert.equal(result.status,0,result.stderr);
    assert.ok(result.stdout.includes(next));
    assert.equal(readFileSync(f,'utf8'),before);
  }
});
if(process.platform==='win32')test('Both publication routes bind the channel before auth and network access',t=>{
  const dir=tmp(t);
  const fixture=path.join(dir,'notes.txt');writeFileSync(fixture,'fixture');
  const script=path.join(root,'tools/publish-release.ps1');
  const src=readFileSync(script,'utf8');
  assert.ok(src.includes('prerelease = $IsPreviewRelease')&&src.includes('target_commitish = $targetBranch'));
  assert.ok(src.includes('$createArgs.Add("--prerelease")')&&src.includes('$createArgs.Add("--target")'));
  for(const [tag,channel,ok] of [['v4.6.5-preview.1',null,true],['v4.6.5',null,false],
    ['v4.6.5','stable',true],['v4.6.5-preview.2','stable',false],['v4.6.5-preview.01',null,false]]){
    const cmd=spawnSync('pwsh.exe',['-NoLogo','-NoProfile','-NonInteractive','-File',script,'-Tag',tag,
      '-Files',fixture,'-PlanOnly',...(channel?['-Channel',channel]:[])],{encoding:'utf8',windowsHide:true,timeout:45000});
    assert.equal(cmd.error,undefined);
    assert.equal(cmd.status===0,ok,cmd.stderr);
    if(ok){const plan=JSON.parse(cmd.stdout.trim());assert.equal(plan.target,channel?'ASstable':'v4main');assert.equal(plan.prerelease,!channel);assert.equal(plan.network,false);}
  }
});
test('Mismatched installer, hash, or archive cannot cross release tracks. An independent Android release remains valid',()=>{
  const url='https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.6.4/';
  for(const v of [
    {...preview,assets:[{name:'AgentSoul-Setup-4.6.4.exe',browser_download_url:url+'AgentSoul-Setup-4.6.4.exe'}]},
    {...preview,assets:[{name:'SHA256SUMS-4.6.4.txt',browser_download_url:url+'SHA256SUMS-4.6.4.txt'}]},
    {...preview,assets:{portable:{url:url+'AgentSoul-4.6.4-portable.zip'}}},
    {...preview,htmlPatchName:'AgentSoul-4.6.4-htmlpatch.zip'},
  ])assert.equal(releaseMatchesTrack(v,'preview'),false);
  assert.equal(releaseMatchesTrack({...stable,assets:{apkUrl:url.replace('4.6.4','4.5.1')+'AgentSoul-Mobile-4.5.1-universal.apk'}},'stable'),true);
});
function trial(t,mode){
  const folder=fs.mkdtempSync(path.join(os.tmpdir(),'ags-activation-'));
  const dev=path.join(folder,'dev'),host=path.join(folder,'host');
  const write=(f,txt)=>{fs.mkdirSync(path.dirname(f),{recursive:true});fs.writeFileSync(f,txt);};
  const read=f=>fs.readFileSync(f,'utf8');
  const git=(...args)=>{
    const r=spawnSync('git',['-C',dev,'-c','core.hooksPath='+folder+'/hooks-off','-c','core.autocrlf=false',...args],
      {windowsHide:true,encoding:'utf8'});
    assert.equal(r.status,0,r.stderr);
  };
  t.after(()=>fs.rmSync(folder,{force:true,recursive:true,maxRetries:2}));
  write(dev+'/package.json',JSON.stringify({name:'synthetic-project',version:'4.6.4',type:'module'}));
  write(dev+'/themes/agentsoul-ion/manifest.json','{"wallpaperGallery":[]}');
  write(dev+'/plugins/local-fixture/entry.mjs','candidate');
  write(dev+'/src/index.mjs','export {};');
  write(dev+'/src/core-entry.mjs','export {};');
  git('init','--quiet','--initial-branch=v4main');git('add','--','.');
  for(const rel of payloadReport(dev).missing)write(dev+'/'+rel,rel.endsWith('.json')?'{}':'');
  write(dev+'/tools/verify-payload.mjs',[
    'import fs from "node:fs";',
    'const root=process.env.AGENT_SOUL_PROD,dev=process.env.AGENT_SOUL_DEV;',
    'const read=f=>fs.readFileSync(f,"utf8");',
    'const observed={pointer:read(root+"/app/current.txt").trim(),version:JSON.parse(read(dev+"/package.json")).version,plugin:read(root+"/plugins/local-fixture/entry.mjs")};',
    'fs.writeFileSync(dev+"/verify-observation.json",JSON.stringify(observed));',
    'process.exit('+Number(mode==='verify-fail')+');'
  ].join('\n'));
  if(mode==='missing'||mode==='success') {
    for(const name of ['payload-policy','verify-payload'])
      write(dev+'/tools/'+name+'.mjs',read(path.join(root,'tools',name+'.mjs')));
  }
  write(dev+'/.githooks/privacy-guard.mjs','process.exit('+Number(mode==='privacy-fail')+');');
  git('add','--','.');
  if(mode==='missing')fs.unlinkSync(dev+'/src/web/onechat.html');
  const plugin=host+'/plugins/local-fixture/entry.mjs',pointer=host+'/app/current.txt';
  write(plugin,'previous');
  write(pointer,'4.6.4\n');
  write(host+'/app/4.6.4/src/index.mjs','previous');
  if(mode==='late-conflict')write(host+'/current.txt','concurrent-update');
  if(mode==='success')write(host+'/current.txt','4.6.4\n');
  write(host+'/data/control.txt','isolated');
  write(host+'/config.json','{}');
  const r=spawnSync(process.execPath,['tools/release.mjs'],{cwd:root,windowsHide:true,timeout:60_000,encoding:'utf8',
    env:{...process.env,AGENT_SOUL_DEV:dev,AGENT_SOUL_PROD:host}});
  const seen=dev+'/verify-observation.json';
  const state={mode,code:r.status,observed:fs.existsSync(seen)?JSON.parse(read(seen)):null,
    pointer:read(pointer).trim(),version:JSON.parse(read(dev+'/package.json')).version,plugin:read(plugin),
    rootPointer:fs.existsSync(host+'/current.txt')?read(host+'/current.txt').trim():null,
    oldUnchanged:read(host+'/app/4.6.4/src/index.mjs')==='previous',
    dataUnchanged:read(host+'/data/control.txt')==='isolated'&&read(host+'/config.json')==='{}'};
  return state;
}

test('A rejected or incomplete preview cannot leave active plugins or developer versions ahead of the app',t=>{
  for(const mode of ['verify-fail','privacy-fail','missing','late-conflict','success']){
    const r=trial(t,mode),ok=mode==='success';
    assert.equal(r.code,ok?0:1,mode);
    assert.ok(r.dataUnchanged&&r.oldUnchanged);
    assert.equal(r.pointer,ok?'4.6.5-preview.1':'4.6.4',mode);
    assert.equal(r.version,r.pointer);
    assert.equal(r.plugin,ok?'candidate':'previous');
    if(r.observed)assert.deepEqual(r.observed,{pointer:'4.6.4',version:'4.6.4',plugin:'previous'});
    if(mode==='late-conflict')assert.equal(r.rootPointer,'concurrent-update');
    if(ok)assert.equal(r.rootPointer,r.pointer);
  }
});
if(process.platform==='win32')test('Portable preview deployment keeps previous versions, plugin bytes and both pointers on failure',async t=>{
  const {buildPortableUpdateScript}=await import('../src/web/update-checker.mjs');
  const {createHash}=await import('node:crypto');
  const stage=tmp(t),old='4.6.4',next='4.6.5-preview.1';
  const put=(f,txt)=>{mkdirSync(path.dirname(f),{recursive:true});writeFileSync(f,txt);};
  const read=f=>readFileSync(f,'utf8').trim();
  const ps=(args,extra={})=>spawnSync('pwsh.exe',['-NoLogo','-NoProfile','-NonInteractive',...args],{
    windowsHide:true,encoding:'utf8',timeout:30000,cwd:stage,env:{...process.env,...extra}});
  const kit=path.join(stage,'archive');
  const bundle=path.join(kit,'app',next),zip=path.join(stage,'candidate.zip');
  put(bundle+'/src/core-entry.mjs','fixture');put(bundle+'/src/index.mjs','fixture');
  put(kit+'/plugins/cards/index.mjs','changed');put(kit+'/plugins/cards/config.json','do not install');
  put(kit+'/assets/cards/new.txt','picture');put(kit+'/workspace/fixture.txt','foreign');
  put(kit+'/data/fixture.txt','foreign');put(kit+'/config.json','foreign');
  let hash='';
  const pack=version=>{
    put(bundle+'/package.json',JSON.stringify({name:'fixture',version}));
    const built=ps(['-Command','[IO.Compression.ZipFile]::CreateFromDirectory($env:TEST_PAYLOAD,$env:TEST_ARCHIVE)'],
      {TEST_PAYLOAD:kit,TEST_ARCHIVE:zip});
    assert.equal(built.status,0,built.stderr);
    hash=createHash('sha256').update(readFileSync(zip)).digest('hex');
  };
  const records=[];
  pack(old);
  for(const mode of ['wrong-version','existing','changed-archive','copy-failure','success']){
    if(mode==='existing'){fs.renameSync(zip,zip+'.old');pack(next);}
    const host=path.join(stage,"预览 安装'"+mode);
    put(host+'/app/current.txt',old);put(host+'/current.txt',old);put(host+'/app/'+old+'/src/index.mjs','original');
    put(host+'/plugins/cards/index.mjs','previous');put(host+'/plugins/cards/config.json','local');
    for(const f of ['config.json','data/fixture.txt','workspace/fixture.txt'])put(host+'/'+f,'mine');
    if(mode==='existing')put(host+'/app/'+next+'/keep.txt','preserve');
    if(mode==='copy-failure')mkdirSync(host+'/assets/cards/new.txt',{recursive:true});
    const body=buildPortableUpdateScript({version:next,corePid:0,installRoot:host,
      logPath:path.join(stage,mode+'.log'),zipPath:zip,expectedHash:mode==='changed-archive'?'0'.repeat(64):hash});
    const script=path.join(stage,mode+'.ps1');put(script,'\uFEFF'+body);
    // No executable is bundled, present on the mock host, or launched.
    const r=ps(['-File',script]);
    const success=mode==='success';
    assert.equal(r.error,undefined,mode);
    assert.equal(r.status,success?0:1,mode+' '+r.stderr.slice(-550));
    assert.equal(read(host+'/app/current.txt'),success?next:old);
    assert.equal(read(host+'/current.txt'),success?next:old);
    assert.equal(read(host+'/app/'+old+'/src/index.mjs'),'original');
    assert.equal(read(host+'/plugins/cards/index.mjs'),success?'changed':'previous');
    assert.equal(read(host+'/plugins/cards/config.json'),'local');
    for(const f of ['config.json','data/fixture.txt','workspace/fixture.txt'])assert.equal(read(host+'/'+f),'mine');
    if(mode==='existing')assert.equal(read(host+'/app/'+next+'/keep.txt'),'preserve');
    else assert.equal(fs.existsSync(host+'/app/'+next),success);
    if(success)assert.equal(read(host+'/assets/cards/new.txt'),'picture');
    assert.equal(fs.existsSync(host+'/app/.release.lock'),false);
    assert.ok(!fs.readdirSync(host).some(f=>/^\.preview-/.test(f)));
    records.push({mode,code:r.status,pointersAgree:true,priorPreserved:true,configPreserved:true,
      plugin:success?'updated':'preserved',temporaryFilesCleared:true});
  }
  assert.equal(records.length,5);
});
test('An existing target or mismatched receipt cannot ask a running client to exit',async t=>{
  const {createUpdateChecker}=await import('../src/web/update-checker.mjs');
  const {createHash}=await import('node:crypto');
  const home=tmp(t),version='4.6.5-preview.1',dir=path.join(home,'data','updates',version);
  const assetName='AgentSoul-'+version+'-portable.zip',bytes=Buffer.from('local receipt');
  mkdirSync(dir,{recursive:true});writeFileSync(path.join(dir,assetName),bytes);
  const meta={version,assetName,sha256:createHash('sha256').update(bytes).digest('hex')};
  const setup=prior=>writeFileSync(path.join(dir,'.verified.json'),JSON.stringify({...meta,...prior}));
  const spawned=[];
  const check=createUpdateChecker({dataDir:path.join(home,'data'),installRoot:home,
    spawnProcess:cmd=>{spawned.push(cmd);},applyLaunchDelayMs:0});
  for(const receipt of [{version:'4.6.4'},{size:1},{sha256:'0'.repeat(64)},{}]){
    if(!Object.keys(receipt).length)mkdirSync(path.join(home,'app',version),{recursive:true});
    setup(receipt);
    const result=await check.applyUpdate({mode:'in_place',version});
    assert.equal(result.httpStatus,409);
    assert.notEqual(result.body.shouldExitDesktop,true);
    assert.equal(fs.existsSync(path.join(dir,'apply-portable-update.ps1')),false);
  }
  assert.deepEqual(spawned,[]);
});
