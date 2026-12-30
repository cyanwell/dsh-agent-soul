// Only inspect an explicitly configured local project when its workflow
// panel is opened. Never follow project-defined paths, import code or expose
// project metadata. An installed descriptor is not an execution receipt.
import path from 'node:path';
import {lstat,open,realpath} from 'node:fs/promises';
import {workflow} from './wanwo-workflow.mjs';

async function metadata(base,parts) {
  let filename=base;
  for (let i=0;i<parts.length;i++) {
    filename=path.join(filename,parts[i]);
    const st=await lstat(filename);
    if(st.isSymbolicLink() || (i<parts.length-1 ? !st.isDirectory() : !st.isFile())) return null;
  }
  if(path.relative(base,await realpath(filename))!==parts.join(path.sep))return null;
  const file=await open(filename,'r');
  try {
    const info=await file.stat();
    if(!info.isFile() || info.size<2 || info.size>262144 || info.nlink!==1)return null;
    const buffer=Buffer.alloc(info.size+1);
    let used=0;
    while(used<buffer.length){
      const {bytesRead}=await file.read(buffer,used,buffer.length-used,used);
      if(bytesRead===0)break;
      used+=bytesRead;
    }
    if(used!==info.size)return null;
    return JSON.parse(buffer.toString('utf8',0,used).replace(/^\uFEFF/,''));
  } finally { await file.close(); }
}
export async function inspectLocalKit(root) {
  const missing=state=>({state,matched:0,entries:[],grantsPermission:false});
  if(typeof root!=='string' || !path.isAbsolute(root) || /^[\\/]{2}/.test(root))return missing('not_configured');
  try {
    const dir=await realpath(root);
    if(/^[\\/]{2}/.test(dir))return missing('unavailable');
    const project=await metadata(dir,['project.json']);
    if(!project || !project.modules || Array.isArray(project.modules)||typeof project.modules!=='object')
      return missing('no_catalog');
    const entries=await Promise.all(workflow.catalog.map(async entry=>{
      const id=entry.id;
      if(!Object.hasOwn(project.modules,id)) return {id,state:'absent'};
      try {
        const value=await metadata(dir,['modules',id,'module.json']);
        const ok=value?.name===id && value.version===entry.version && project.modules[id]?.version===entry.version;
        const config=project.modules[id]?.config;
        const pending=ok&&Array.isArray(value.required)&&value.required.some(key=>
          typeof key!=='string'||!config||!Object.hasOwn(config,key)||!String(config[key]??'').trim());
        return {id,state:ok?'matched':'different',needsConfiguration:!!pending};
      }catch{return {id,state:'unverified'};}
    }));
    const present=new Set(entries.filter(e=>e.state==='matched').map(e=>e.id));
    // A valid local descriptor still depends on its complete parent chain.
    for(let pass=0;pass<entries.length;pass++){
      let changed=false;
      for(const entry of workflow.catalog)if(present.has(entry.id)&&entry.requires.some(key=>!present.has(key))){
        present.delete(entry.id);
        entries.find(e=>e.id===entry.id).state='incomplete';
        changed=true;
      }
      if(!changed)break;
    }
    return {state:'catalog',matched:present.size,entries,grantsPermission:false};
  }catch(err){
    return missing(err.code==='ENOENT'?'no_catalog':'unavailable');
  }
}
