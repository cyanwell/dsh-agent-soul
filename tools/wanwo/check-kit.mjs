// Developer adapter for an owner-supplied 0.4.5 share. No app, install hook,
// network service, or user home is required to inspect it. --new is opt-in
// and never installs into an existing checkout.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import {spawnSync} from 'node:child_process';
import {isDeepStrictEqual} from 'node:util';
import {parseArgs} from 'node:util';
import {workflow,moduleSet} from '../../src/harness/wanwo-workflow.mjs';
import {inspectLocalKit} from '../../src/harness/wanwo-kit.mjs';

const read=file=>JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,''));
const lock=read(new URL('kit-source.json',import.meta.url));
const sha=raw=>createHash('sha256').update(raw).digest('hex');
const local=file=>{
  if(!file || /^[\\/]{2}/.test(file))throw Error('Supply a local directory');
  const resolved=fs.realpathSync(file);
  if(!fs.lstatSync(file).isDirectory()||/^[\\/]{2}/.test(resolved))throw Error('Not a local directory');
  return resolved;
};
export function auditKit(source){
  const root=local(source);
  const entries=[];
  function visit(folder){
    for(const name of fs.readdirSync(folder).sort()){
      const file=path.join(folder,name);
      const st=fs.lstatSync(file);
      const rel=path.relative(root,file).replaceAll('\\','/');
      if(st.isDirectory()){visit(file);continue;}
      if(!st.isFile()||st.nlink!==1||st.size>32*1024*1024||entries.length>=lock.files)
        throw Error('Expected an unmodified release tree without extra files');
      entries.push([rel,sha(fs.readFileSync(file))]);
    }
  }
  visit(root);
  entries.sort(([x],[y])=>x<y?-1:x>y?1:0);
  const tree=sha(JSON.stringify(entries));
  if(tree!==lock.tree||entries.length!==lock.files)throw Error('Different source revision. Review the share before using it.');
  for(const item of lock.modules){
    const raw=read(path.join(root,item.entry));
    const declared=workflow.catalog.find(c=>c.id===item.id);
    if(!declared||raw.name!==declared.id||raw.version!==declared.version||
       !isDeepStrictEqual(raw.requires||[],declared.requires)||raw.summary!==declared.summary)
      throw Error('Module contract drift: '+item.id);
  }
  for(const group of workflow.groups){
    const raw=read(path.join(root,'modules','_groups',group.name+'.json'));
    if(!isDeepStrictEqual(raw.includes||[],group.includes)||!isDeepStrictEqual(raw.modules||[],group.modules))
      throw Error('Group drift: '+group.name);
  }
  if(lock.modules.length!==workflow.modules.length)throw Error('Module count drift');
  return {version:lock.edition,vendor:lock.vendor,files:entries.length,tree,
    groups:workflow.groups.length,modules:lock.modules.length,verified:true};
}
function createWorkspace(source,destination,ids){
  const root=local(source);
  const parent=local(path.dirname(path.resolve(destination)));
  const target=path.join(parent,path.basename(path.resolve(destination)));
  if(!ids.length||fs.existsSync(target)||path.relative(root,target).split(path.sep)[0]!=='..')
    throw Error('Choose a new project outside the template folder');
  const launch=path.join(fileURLToPath(new URL('.',import.meta.url)),'new_lab.py');
  const environment={PYTHONDONTWRITEBYTECODE:'1',PYTHONUTF8:'1',PYTHONIOENCODING:'utf-8',GIT_TERMINAL_PROMPT:'0'};
  for(const name of ['PATH','SystemRoot','WINDIR','PATHEXT','ComSpec','TEMP','TMP','TMPDIR','LANG','SYSTEMDRIVE']){
    if(process.env[name])environment[name]=process.env[name];
  }
  const result=spawnSync(process.env.PYTHON||'python',
    ['-I','-B','-X','utf8',launch,root,target,...ids],
    {env:environment,windowsHide:true,encoding:'utf8',timeout:180000,maxBuffer:1024*1024});
  if(result.error)throw result.error;
  if(result.status!==0)throw Error('Workspace test failed. The new directory may be incomplete. '+result.stderr.slice(-540));
  const info=JSON.parse(result.stdout);
  if(!info.ok||info.count!==ids.length)throw Error('Workspace validation failed');
  return info;
}
async function main(){
  const {values:v}=parseArgs({options:{
    source:{type:'string'},project:{type:'string'},new:{type:'string'},
    group:{type:'string',multiple:true},module:{type:'string',multiple:true},all:{type:'boolean'},
  }});
  if(v.new&&(!v.source||v.project))throw Error('--new requires --source and a separate new directory');
  const selection=v.all?moduleSet([],workflow.modules):moduleSet(v.group||[],v.module||[]);
  const report={schema:'agentsoul.project-kit/1',version:lock.edition,
    groups:workflow.groups.map(g=>g.name),modules:workflow.modules,selection,hookRegistration:false,source:null};
  if(v.source)report.source=auditKit(v.source);
  if(v.new)report.created=createWorkspace(v.source,v.new,selection);
  if(v.new||v.project){
    report.project=await inspectLocalKit(v.new||v.project);
    const ready=new Set(report.project.entries.filter(e=>e.state==='matched').map(e=>e.id));
    report.missing=selection.filter(id=>!ready.has(id));
    if(report.missing.length||report.project.state!=='catalog')process.exitCode=1;
  }
  console.log(JSON.stringify(report,null,2));
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url))await main();
