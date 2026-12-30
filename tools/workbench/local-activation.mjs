// Local development installer. The caller builds and verifies a versioned
// directory before touching shared plugins, the development version or either
// pointer. No unselected plugin, configuration or session file is enumerated.
import fs from 'node:fs';
import path from 'node:path';
import {randomUUID} from 'node:crypto';

const stat=file=>fs.lstatSync(file,{throwIfNoEntry:false});
function checkPath(root,rel) {
  const base=path.resolve(root), file=path.resolve(base,rel);
  if(!file.startsWith(base+path.sep))throw Error('target outside installation');
  const parts=path.relative(base,file).split(path.sep);
  let top=base;
  for(const part of parts.slice(0,-1)){
    top=path.join(top,part);
    const old=stat(top);
    if(!old)fs.mkdirSync(top);
    else if(!old.isDirectory()||old.isSymbolicLink())throw Error('invalid destination directory');
  }
  const old=stat(file);
  if(old&&(!old.isFile()||old.isSymbolicLink()||old.nlink!==1))throw Error('invalid destination file');
  return file;
}

function replaceFile(file,bytes,mode) {
  const tmp=file+'.'+randomUUID()+'.new';
  const fd=fs.openSync(tmp,'wx',mode);
  try {
    try { fs.writeFileSync(fd,bytes); fs.fsyncSync(fd); }
    finally { fs.closeSync(fd); }
    fs.renameSync(tmp,file);
  } finally {
    if(stat(tmp))fs.unlinkSync(tmp);
  }
}

export function activateLocalPreview({dev,root,before,target,plugins,originalPackage,nextPackage}){
  const pointer=checkPath(root,'app/current.txt');
  const lock=checkPath(root,'app/.release.lock');
  const fd=fs.openSync(lock,'wx',0o600);
  const changed=[];
  const put=(file,next,expected)=>{
    const old=stat(file);
    const previous=old?fs.readFileSync(file):null;
    if(expected&&!expected(previous))throw Error('concurrent release input change');
    if(previous?.equals(next))return;
    replaceFile(file,next,old?.mode);
    changed.push({file,previous,mode:old?.mode,next});
    if(!fs.readFileSync(file).equals(next))throw Error('activation readback mismatch');
  };
  try {
    const matches=raw=>raw?.toString('utf8').trim()===before;
    if(!matches(fs.readFileSync(pointer)))throw Error('active version changed');
    const installed=JSON.parse(fs.readFileSync(checkPath(root,'app/'+target+'/package.json'),'utf8'));
    if(installed.version!==target)throw Error('unexpected version in candidate');
    for(const {rel,source} of plugins){
      if(!rel||/[\\:]/.test(rel)||rel.split('/').some(p=>!p||p==='.'||p==='..'))throw Error('invalid plugin destination');
      put(checkPath(root,'plugins/'+rel),fs.readFileSync(source));
    }
    put(checkPath(dev,'package.json'),nextPackage,old=>old?.equals(originalPackage));
    const content=Buffer.from(target+'\n');
    if(stat(path.join(root,'current.txt')))put(checkPath(root,'current.txt'),content,matches);
    // Last write is the live application pointer.
    put(pointer,content,matches);
  } catch(error) {
    const failures=[];
    for(const {file,previous,mode,next} of changed.reverse()){
      try {
        if(!fs.readFileSync(file).equals(next))throw Error('concurrent change');
        if(previous)replaceFile(file,previous,mode);
        else fs.unlinkSync(file);
      } catch { failures.push(path.basename(file)); }
    }
    if(failures.length)throw Error('manual rollback review required for '+failures.join(', '),{cause:error});
    throw error;
  } finally {
    fs.closeSync(fd);fs.unlinkSync(lock);
  }
}
