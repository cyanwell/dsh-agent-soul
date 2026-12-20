import fs from 'node:fs/promises';
import path from 'node:path';
import os from 'node:os';
import crypto from 'node:crypto';
import { builtinModules } from 'node:module';
import { spawn } from 'node:child_process';

const CHECK_CONCURRENCY=8;
const BATCH_VM_CHECKER=`
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
const stripShebang = (s) => (s.startsWith('#!') ? '//' + s.slice(2) : s);
const pkgCache = new Map();
function isEsmJs(file) {
  let dir = path.dirname(file);
  while (true) {
    if (pkgCache.has(dir)) {
      const v = pkgCache.get(dir);
      if (v !== null) return v === 'module';
    } else {
      const p = path.join(dir, 'package.json');
      if (fs.existsSync(p)) {
        try {
          const t = JSON.parse(fs.readFileSync(p, 'utf8')).type || 'commonjs';
          pkgCache.set(dir, t);
          return t === 'module';
        } catch { pkgCache.set(dir, 'commonjs'); return false; }
      }
      pkgCache.set(dir, null);
    }
    const parent = path.dirname(dir);
    if (parent === dir) return false;
    dir = parent;
  }
}
let raw = '';
for await (const chunk of process.stdin) raw += chunk;
const files = JSON.parse(raw || '[]');
const out = {};
for (const file of files) {
  const ext = path.extname(file).toLowerCase();
  try {
    const code = stripShebang(fs.readFileSync(file, 'utf8'));
    if (ext === '.mjs') {
      new vm.SourceTextModule(code, { identifier: file });
    } else if (ext === '.cjs') {
      new vm.Script(code, { filename: file });
    } else {
      // Align with Node 22 module syntax detection for .js files: try declared mode first, then alternate mode.
      const esmFirst = isEsmJs(file);
      try {
        if (esmFirst) new vm.SourceTextModule(code, { identifier: file });
        else new vm.Script(code, { filename: file });
      } catch {
        if (esmFirst) new vm.Script(code, { filename: file });
        else new vm.SourceTextModule(code, { identifier: file });
      }
    }
    out[file] = { ok: true };
  } catch (e) {
    out[file] = { ok: false, error: String(e && (e.stack || e.message) || e) };
  }
}
process.stdout.write(JSON.stringify(out));
`;
function nodeSyntaxCheck(file){return new Promise(resolve=>{const child=spawn(process.execPath,['--check',file],{stdio:['ignore','pipe','pipe'],windowsHide:true});let stdout='',stderr='';child.stdout.setEncoding('utf8');child.stderr.setEncoding('utf8');child.stdout.on('data',d=>{stdout+=d});child.stderr.on('data',d=>{stderr+=d});child.on('error',e=>resolve({status:1,stdout,stderr:String(e&&e.message||e)}));child.on('close',code=>resolve({status:code??1,stdout,stderr}))})}
async function batchNodeSyntaxCheck(files){if(!files.length)return new Map();const batch=await new Promise(resolve=>{const child=spawn(process.execPath,['--experimental-vm-modules','--input-type=module','-e',BATCH_VM_CHECKER],{stdio:['pipe','pipe','pipe'],windowsHide:true});let stdout='',stderr='';child.stdout.setEncoding('utf8');child.stderr.setEncoding('utf8');child.stdout.on('data',d=>{stdout+=d});child.stderr.on('data',d=>{stderr+=d});child.on('error',e=>resolve({ok:false,error:String(e&&e.message||e)}));child.on('close',code=>{if(code!==0)return resolve({ok:false,error:stderr||stdout||'batch check exit '+code});try{resolve({ok:true,data:JSON.parse(stdout)})}catch(e){resolve({ok:false,error:String(e&&e.message||e)})}});child.stdin.end(JSON.stringify(files))});const results=new Map();if(batch.ok&&batch.data){for(const f of files){const r=batch.data[f];if(r&&r.ok){results.set(f,{status:0,stdout:'',stderr:''})}else{results.set(f,await nodeSyntaxCheck(f))}}return results}const fallback=await mapPool(files,4,async f=>[f,await nodeSyntaxCheck(f)]);for(const[f,r]of fallback)results.set(f,r);return results}
async function mapPool(items,concurrency,worker){const out=new Array(items.length);let cursor=0;async function next(){while(true){const idx=cursor++;if(idx>=items.length)return;out[idx]=await worker(items[idx],idx)}}await Promise.all(Array.from({length:Math.min(concurrency,items.length)},()=>next()));return out}

const cwd=process.cwd();
const historical=process.argv.includes('--historical');
const report12=path.join(process.env.ECHO_FORENSICS_ROOT || path.join(cwd,'_forensics'),'ECHO-愿景审计-12-full-core-closure-20261119.md');
const report15=path.join(process.env.ECHO_FORENSICS_ROOT || path.join(cwd,'_forensics'),'ECHO-愿景审计-15-closure-count-reconciliation-20261119.md');
const report16=path.join(process.env.ECHO_FORENSICS_ROOT || path.join(cwd,'_forensics'),'ECHO-愿景审计-16-closure-diff-classification-20261119.md');
const result={schema:'echo-closure-reconcile-v3',status:'BLOCKED',runtimeStartupAuthorized:false,node:{version:process.version,execPath:process.execPath},sets:{importClosure:{roots:[],status:'unavailable',files:[],observedCount:null,unresolved:[],ignoredComments:[]},cloneInput:{basisReport:'ECHO-12 historical allowlist',observedCount:null,files:[],coversCurrentClosure:null,missingFromAllowlist:[],extraVsCurrentClosure:[]}},copy:{copied:0,missing:0,hashMismatches:0,reparseFailures:0,containmentFailures:0,errors:[]},imports:{relativeInternal:0,relativeExternal:0,nonliteral:0,nodeBuiltin:0,thirdParty:0,ignoredComment:0,occurrences:[]},dependencies:{},priorReports:{},temp:{root:null,clone:null,manifest:null,cloneRemoved:false,currentClone:null,currentCloneRemoved:false,completionReceipt:null},currentClosureCopy:{status:'not-run',supportFiles:['package.json'],files:[],observedCount:0,copied:0,missing:0,hashMismatches:0,reparseFailures:0,containmentFailures:0,errors:[],entries:[],startupAuthorized:false,nonLiteralImportsReviewed:false,aurabotDynamicLoadAuthorized:false,removed:false},notes:[]};
let tempRoot=null,cloneRoot=null,currentCloneRoot=null,realCwd=null;
const builtinSet=new Set(builtinModules.flatMap(x=>[x,x.replace(/^node:/,''),'node:'+x.replace(/^node:/,'')]));
const inside=(a,b)=>b===a||b.startsWith(a+path.sep);
const hash=async p=>{const b=await fs.readFile(p);return{bytes:b.length,sha256:crypto.createHash('sha256').update(b).digest('hex')}};
function expandGlob(s){const m=s.match(/\{([^{}]+)\}/);return m?m[1].split(',').flatMap(x=>expandGlob(s.slice(0,m.index)+x+s.slice(m.index+m[0].length))):[s]}
function parseAllowlist(text){const h=text.indexOf('### Clone-only 源码 allowlist');if(h<0)throw Error('allowlist heading missing');const e=text.indexOf('\n## ',h+1);if(e<0)throw Error('allowlist end missing');const out=[];for(const line of text.slice(h,e).split(/\r?\n/)){const m=line.match(/^-\s+(.+?)\s*$/);if(!m)continue;let body=m[1].replaceAll('；',';');body=body.replace(/；/g,';');const parts=[];let depth=0,start=0;for(let i=0;i<body.length;i++){if(body[i]==='{')depth++;else if(body[i]==='}')depth=Math.max(0,depth-1);else if((body[i]===','||body[i]===';'||body[i]==='；')&&depth===0){parts.push(body.slice(start,i).trim());start=i+1}}parts.push(body.slice(start).trim());for(const part of parts){if(part.includes(' '))continue;for(const x of expandGlob(part.replaceAll('\\','/')))out.push(x)}}return [...new Set(out)]}
function maskComments(text){const chars=text.split(''),comments=[];let quote=null,escaped=false,templateDepth=0,templateBraces=[];for(let i=0;i<text.length;i++){const c=text[i],n=text[i+1];if(quote==='template'){if(escaped){escaped=false;continue}if(c==='\\'){escaped=true;continue}if(c==='`'){quote=null;templateDepth=0;continue}if(c==='$'&&n==='{'){templateBraces.push(0);quote=null;i++;continue}continue}if(quote){if(escaped){escaped=false;continue}if(c==='\\'){escaped=true;continue}if(c===quote)quote=null;continue}if(templateBraces.length&&c==='{'){templateBraces[templateBraces.length-1]++;continue}if(templateBraces.length&&c==='}'){if(--templateBraces[templateBraces.length-1]===0){templateBraces.pop();quote='template'}continue}if(c==='"'||c==="'"){quote=c;continue}if(c==='`'){quote='template';continue}if(c==='/'&&n==='/'){const start=i;i+=2;while(i<text.length&&text[i]!=='\n'&&text[i]!=='\r')i++;const end=i;comments.push({kind:'line-comment',start,end});for(let j=start;j<end;j++)chars[j]=' ';i--;continue}if(c==='/'&&n==='*'){const start=i;i+=2;while(i<text.length&&!(text[i]==='*'&&text[i+1]==='/'))i++;i=Math.min(text.length,i+2);const end=i;comments.push({kind:'block-comment',start,end});for(let j=start;j<end;j++)if(chars[j]!=='\n'&&chars[j]!=='\r')chars[j]=' ';i=end-1}}return{text:chars.join(''),comments}}
function locate(text,index){const before=text.slice(0,index),line=before.split('\n').length,column=index-(before.lastIndexOf('\n')+1)+1;return{offset:index,line,column}}
function scanLiteralImports(text,fromFile,base){const{ text:code,comments}=maskComments(text),occurrences=[];const patterns=[['import',/\bimport\s+(?:[^'";]*?\s+from\s+)?(['"])([^'"\n]+)\1/g],['export',/\bexport\s+[^'";]*?\s+from\s+(['"])([^'"\n]+)\1/g],['dynamic-import',/\bimport\s*\(\s*(['"])([^'"\n]+)\1\s*\)/g]];for(const[kind,re]of patterns)for(const m of code.matchAll(re))occurrences.push({kind,specifier:m[2],...locate(text,m.index)});for(const m of code.matchAll(/\bimport\s*\(\s*(?!['"])[^)]*\)/g))occurrences.push({kind:'nonliteral',specifier:null,...locate(text,m.index)});const commentPatterns=[['import',/\bimport\s+(?:[^'";]*?\s+from\s+)?(['"])([^'"\n]+)\1/g],['export',/\bexport\s+[^'";]*?\s+from\s+(['"])([^'"\n]+)\1/g],['dynamic-import',/\bimport\s*\(\s*(['"])([^'"\n]+)\1\s*\)/g]];for(const c of comments){const body=text.slice(c.start,c.end);for(const[kind,re]of commentPatterns)for(const m of body.matchAll(re)){const at=c.start+m.index;occurrences.push({kind,specifier:m[2],classification:'ignored-comment',commentKind:c.kind,...locate(text,at)})}}occurrences.sort((a,b)=>a.offset-b.offset);for(const o of occurrences){if(o.classification==='ignored-comment'){result.imports.ignoredComment++;continue}if(o.kind==='nonliteral'){result.imports.nonliteral++;continue}const s=o.specifier;if(s.startsWith('node:')||builtinSet.has(s)){result.imports.nodeBuiltin++;o.classification='node-builtin';continue}if(s.startsWith('.')||s.startsWith('/')){const abs=path.resolve(path.dirname(path.join(base,fromFile)),s);o.resolved=path.relative(base,abs).replaceAll('\\','/');o.classification=inside(base,abs)?'relative-internal':'relative-external';result.imports[o.classification==='relative-internal'?'relativeInternal':'relativeExternal']++;continue}o.classification='third-party';result.imports.thirdParty++}return occurrences}
async function resolveLocal(base,from,s){const raw=path.resolve(path.dirname(path.join(base,from)),s);if(!inside(base,raw))return null;const candidates=[raw];for(const p of candidates){if(!inside(base,p))continue;try{const st=await fs.lstat(p);if(st.isFile()&&!st.isSymbolicLink())return p}catch(e){if(e.code!=='ENOENT')throw e}}return null}
async function rebuildClosure(base,entries){const found=new Set(),unresolved=[],ignoredComments=[];let frontier=[...new Set(entries.map(x=>x.replaceAll('\\','/')))];while(frontier.length){const batch=frontier.filter(rel=>!found.has(rel));if(!batch.length)break;for(const rel of batch)found.add(rel);const nextSet=new Set();const batchRes=await mapPool(batch,16,async rel=>{let text;try{text=await fs.readFile(path.join(base,rel),'utf8')}catch(e){return{rel,readErr:e.code||e.message}}const occ=scanLiteralImports(text,rel,base);const resolvedTargets=await Promise.all(occ.map(async o=>{if(o.classification!=='relative-internal')return null;return resolveLocal(base,rel,o.specifier)}));return{rel,occ,resolvedTargets}});for(const r of batchRes){if(r.readErr){unresolved.push({from:r.rel,error:r.readErr});continue}for(let i=0;i<r.occ.length;i++){const o=r.occ[i];if(o.classification==='ignored-comment'){ignoredComments.push({from:r.rel,kind:o.kind,specifier:o.specifier,line:o.line,column:o.column,commentKind:o.commentKind});continue}if(o.classification!=='relative-internal')continue;const target=r.resolvedTargets[i];if(!target){unresolved.push({from:r.rel,specifier:o.specifier,reason:'no exact in-root file'});continue}const nextRel=path.relative(base,target).replaceAll('\\','/');if(!found.has(nextRel))nextSet.add(nextRel)}}frontier=[...nextSet]}return{files:[...found].sort(),unresolved,ignoredComments}}
async function inventory(){const names=['package.json','package-lock.json','npm-shrinkwrap.json','pnpm-lock.yaml','yarn.lock','bun.lockb','src/aurabot/package.json','src/aurabot/package-lock.json','src/aurabot/node_modules','node_modules'];for(const rel of names){try{const st=await fs.lstat(path.join(cwd,rel));result.dependencies[rel]={present:true,type:st.isSymbolicLink()?'symlink':st.isDirectory()?'directory':st.isFile()?'file':'other',bytes:st.isFile()?st.size:null}}catch(e){result.dependencies[rel]={present:false,error:e.code==='ENOENT'?undefined:e.message}}}for(const rel of ['package.json','src/aurabot/package.json']){try{const j=JSON.parse(await fs.readFile(path.join(cwd,rel),'utf8'));result.dependencies[rel].declared={dependencies:Object.keys(j.dependencies||{}),optionalDependencies:Object.keys(j.optionalDependencies||{}),devDependencies:Object.keys(j.devDependencies||{})}}catch(e){result.dependencies[rel].metadataError=e.message}}}
try{
  // First filesystem operation in this program: canonicalize the system temp directory.
  const realTmp=await fs.realpath(os.tmpdir());if(process.version!=='v22.22.2')throw Error('expected Node v22.22.2, got '+process.version);
  tempRoot=await fs.mkdtemp(path.join(realTmp,'echo-closure-reconcile-'));cloneRoot=path.join(tempRoot,'historical-allowlist-clone');currentCloneRoot=path.join(tempRoot,'current-literal-closure-clone');await fs.mkdir(cloneRoot);await fs.mkdir(currentCloneRoot);result.temp.root=tempRoot;result.temp.clone=cloneRoot;result.temp.currentClone=currentCloneRoot;
  realCwd=await fs.realpath(cwd);
  const cloneFiles=historical ? await (async()=> {
  const [allowText,report15Text,report16Text]=await Promise.all([fs.readFile(report12,'utf8'),fs.readFile(report15,'utf8'),fs.readFile(report16,'utf8')]);result.priorReports={report12Sha256:crypto.createHash('sha256').update(allowText).digest('hex'),report15Sha256:crypto.createHash('sha256').update(report15Text).digest('hex'),report16Sha256:crypto.createHash('sha256').update(report16Text).digest('hex'),report15Mentions132:report15Text.includes('132'),report16Mentions162:report16Text.includes('162')};return parseAllowlist(allowText).map(x=>x.replaceAll('\\','/')).sort();
  })() : JSON.parse(await fs.readFile(path.join(cwd,'tools/fixtures/echo-core-v4-files.json'),'utf8')).files;
  result.sets.cloneInput.basisReport=historical?'ECHO-12 historical allowlist':'AgentSoul v4 static inventory';
  result.sets.cloneInput.files=cloneFiles;
  result.sets.cloneInput.observedCount=cloneFiles.length;
  const roots=['src/index.mjs','src/core-entry.mjs','src/sync/core.mjs','tools/soul-sync.mjs'];result.sets.importClosure.roots=[...roots];
  // Rebuild independently against source tree before making the TEMP clone.
  const closure=await rebuildClosure(realCwd,roots);result.sets.importClosure={roots:[...roots],status:closure.unresolved.length===0?'available':'unavailable',files:closure.files,observedCount:closure.files.length,unresolved:closure.unresolved,ignoredComments:closure.ignoredComments};
  if(result.sets.importClosure.status==='unavailable')result.notes.push('Literal-local closure has unresolved paths; do not claim completeness.');
  const currentSet=new Set(closure.files);const allowSet=new Set(cloneFiles);result.sets.cloneInput.coversCurrentClosure=result.sets.importClosure.status==='available'&&closure.files.every(x=>allowSet.has(x));result.sets.cloneInput.missingFromAllowlist=closure.files.filter(x=>!allowSet.has(x));result.sets.cloneInput.extraVsCurrentClosure=cloneFiles.filter(x=>!currentSet.has(x));if(!result.sets.cloneInput.coversCurrentClosure)result.notes.push('Current core-entry literal closure is not fully covered by historical clone allowlist; no clone may be run from that allowlist.');
  // Reset counters: closure reconstruction is separate evidence, not part of cloneInput text classification.
  result.imports={relativeInternal:0,relativeExternal:0,nonliteral:0,nodeBuiltin:0,thirdParty:0,ignoredComment:0,occurrences:[]};
  await inventory();
  const closureSet=new Set(closure.files);
  const currentFiles=[...new Set([...closure.files,...result.currentClosureCopy.supportFiles])].sort();
  result.currentClosureCopy.files=currentFiles;result.currentClosureCopy.observedCount=currentFiles.length;result.currentClosureCopy.status='copying';
  // Run historical allowlist copy and current literal-closure copy concurrently into disjoint TEMP roots,
  // then execute a single V8 syntax-check pass over all copied JS/MJS/CJS files.
  const [historicalResults,currentResults]=await Promise.all([
    mapPool(cloneFiles,CHECK_CONCURRENCY,async rel=>{const item={path:rel,classification:rel==='package.json'||rel==='src/aurabot/package.json'?'package/support':rel==='tools/soul-sync.mjs'?'tool':roots.includes(rel)||rel==='src/config.mjs'?'entry':'module-candidate',importClosureMembership:result.sets.importClosure.status==='available'?(closureSet.has(rel)?'member':'not-member'):'unavailable',status:'blocked'};const src=path.resolve(realCwd,rel),dst=path.resolve(cloneRoot,rel);let txt=null,err=null,reparseFailed=false,needsJsCheck=false;try{if(!inside(realCwd,src)||!inside(cloneRoot,dst))throw Object.assign(Error('path containment failure'),{code:'CONTAINMENT'});const st=await fs.lstat(src);if(st.isSymbolicLink()||!st.isFile())throw Object.assign(Error('source is reparse point or non-file'),{code:'SOURCE_TYPE'});const canonical=await fs.realpath(src);if(!inside(realCwd,canonical))throw Object.assign(Error('canonical source escape'),{code:'CONTAINMENT'});await fs.mkdir(path.dirname(dst),{recursive:true});await fs.copyFile(src,dst,fs.constants.COPYFILE_EXCL);const outStat=await fs.lstat(dst);if(outStat.isSymbolicLink()||!outStat.isFile()||!inside(cloneRoot,await fs.realpath(dst)))throw Object.assign(Error('copied target containment/type failure'),{code:'CONTAINMENT'});const [hs,hd]=await Promise.all([hash(src),hash(dst)]);item.source=hs;item.clone=hd;item.hashMatch=hs.sha256===hd.sha256&&hs.bytes===hd.bytes;const ext=path.extname(rel).toLowerCase();if(ext==='.json'){try{JSON.parse(await fs.readFile(dst,'utf8'));item.reparse='json-ok'}catch(e){item.reparse='json-failed';item.reparseError=e.message;reparseFailed=true}}else if(['.mjs','.js','.cjs'].includes(ext)){needsJsCheck=true}else item.reparse='not-applicable';txt=await fs.readFile(dst,'utf8')}catch(e){err={path:rel,code:e.code||null,message:e.message};item.error={code:e.code||null,message:e.message}}return{rel,dst,item,txt,err,reparseFailed,needsJsCheck}}),
    mapPool(currentFiles,CHECK_CONCURRENCY,async rel=>{const item={path:rel,status:'blocked'};const src=path.resolve(realCwd,rel),dst=path.resolve(currentCloneRoot,rel);let err=null,hashed=false,needsJsCheck=false;try{if(!inside(realCwd,src)||!inside(currentCloneRoot,dst))throw Object.assign(Error('current closure path containment failure'),{code:'CONTAINMENT'});const st=await fs.lstat(src);if(st.isSymbolicLink()||!st.isFile())throw Object.assign(Error('current closure source is reparse point/non-file'),{code:'SOURCE_TYPE'});const canonical=await fs.realpath(src);if(!inside(realCwd,canonical))throw Object.assign(Error('current closure source canonical escape'),{code:'CONTAINMENT'});await fs.mkdir(path.dirname(dst),{recursive:true});await fs.copyFile(src,dst,fs.constants.COPYFILE_EXCL);const out=await fs.lstat(dst),real=await fs.realpath(dst);if(out.isSymbolicLink()||!out.isFile()||!inside(currentCloneRoot,real))throw Object.assign(Error('current clone target containment/type failure'),{code:'CONTAINMENT'});const [hs,hd]=await Promise.all([hash(src),hash(dst)]);item.hashMatch=hs.sha256===hd.sha256&&hs.bytes===hd.bytes;item.sha256=hs.sha256;item.bytes=hs.bytes;hashed=true;const ext=path.extname(rel).toLowerCase();if(ext==='.json'){JSON.parse(await fs.readFile(dst,'utf8'));item.reparse='json-ok'}else if(['.mjs','.js','.cjs'].includes(ext)){needsJsCheck=true}else item.reparse='not-applicable'}catch(e){item.status='failed';item.error=e.message;item.code=e.code||null;err={path:rel,error:e.message,code:e.code||null}}return{rel,dst,item,err,hashed,needsJsCheck}}),
  ]);
  const allChecks=await batchNodeSyntaxCheck([
    ...historicalResults.filter(r=>r.needsJsCheck).map(r=>r.dst),
    ...currentResults.filter(r=>r.needsJsCheck).map(r=>r.dst),
  ]);
  const entries=[];
  for(const r of historicalResults){const{rel,dst,item,txt,err,needsJsCheck}=r;let reparseFailed=r.reparseFailed;if(needsJsCheck){const check=allChecks.get(dst)||{status:1,stdout:'',stderr:'missing check result'};item.reparse=check.status===0?'node-check-ok':'node-check-failed';if(check.status!==0){item.reparseError=(check.stderr||check.stdout||'node --check failed').trim().slice(0,1200);reparseFailed=true}}if(!err)item.status=item.hashMatch&&item.reparse!=='json-failed'&&item.reparse!=='node-check-failed'?'copied-verified':'blocked';if(item.source&&item.clone){if(!item.hashMatch)result.copy.hashMismatches++;else result.copy.copied++}if(reparseFailed)result.copy.reparseFailures++;if(txt!==null)item.imports=scanLiteralImports(txt,rel,cloneRoot);if(err){if(err.code==='ENOENT')result.copy.missing++;if(err.code==='CONTAINMENT')result.copy.containmentFailures++;result.copy.errors.push(err)}entries.push(item)}
  result.sets.cloneInput.observedCount=cloneFiles.length;result.copy.entries=entries;result.imports.occurrences=entries.flatMap(x=>(x.imports||[]).map(y=>({from:x.path,...y})));
  const srcIndex=entries.find(x=>x.path==='src/index.mjs');const sync=entries.find(x=>x.path==='tools/soul-sync.mjs');
  // Summarize only listed source files' literal specifiers; exact per-occurrence rows remain in manifest.
  result.imports.uniqueSpecifiers=[...new Set(result.imports.occurrences.filter(x=>x.specifier).map(x=>x.specifier))].sort();
  for(const r of currentResults){const{rel,dst,item,hashed,needsJsCheck}=r;let err=r.err;if(needsJsCheck){const check=allChecks.get(dst)||{status:1,stdout:'',stderr:'missing check result'};if(check.status!==0){const msg=(check.stderr||check.stdout||'node --check failed').trim().slice(0,1000);item.status='failed';item.error=msg;item.code='REPARSE';err={path:rel,error:msg,code:'REPARSE'}}else{item.reparse='node-check-ok'}}if(!err)item.status=item.hashMatch?'verified':'hash-mismatch';if(hashed){if(!item.hashMatch)result.currentClosureCopy.hashMismatches++;else result.currentClosureCopy.copied++}if(err){result.currentClosureCopy.errors.push(err);if(err.code==='CONTAINMENT'||err.code==='SOURCE_TYPE')result.currentClosureCopy.containmentFailures++;else if(err.code==='REPARSE')result.currentClosureCopy.reparseFailures++;else if(err.code==='ENOENT')result.currentClosureCopy.missing++;else result.currentClosureCopy.reparseFailures++}result.currentClosureCopy.entries.push(item)}
  result.currentClosureCopy.status=result.currentClosureCopy.copied===currentFiles.length&&result.currentClosureCopy.errors.length===0?'COPY-ONLY':'BLOCKED';
  result.currentClosureCopy.runtimeStartupAuthorized=false;result.currentClosureCopy.nonLiteralImportsReviewed=false;result.currentClosureCopy.aurabotDynamicLoadAuthorized=false;
  // The current-closure clone is always discarded; this harness never imports or starts it.
  await fs.rm(currentCloneRoot,{recursive:true,force:true});result.currentClosureCopy.removed=!await fs.stat(currentCloneRoot).then(()=>true,()=>false);result.temp.currentCloneRemoved=result.currentClosureCopy.removed;
  if(!result.currentClosureCopy.removed)throw Object.assign(Error('current closure TEMP clone was not removed'),{code:'TEMP_CLEANUP'});
  const historicalCopyOk=cloneFiles.length===result.sets.cloneInput.observedCount&&result.copy.copied===cloneFiles.length&&result.copy.missing===0&&result.copy.hashMismatches===0&&result.copy.reparseFailures===0&&result.copy.containmentFailures===0&&result.copy.errors.length===0;
  const currentCopyOk=result.currentClosureCopy.status==='COPY-ONLY'&&result.currentClosureCopy.copied===result.currentClosureCopy.observedCount&&result.currentClosureCopy.missing===0&&result.currentClosureCopy.hashMismatches===0&&result.currentClosureCopy.reparseFailures===0&&result.currentClosureCopy.containmentFailures===0&&result.currentClosureCopy.errors.length===0&&result.currentClosureCopy.removed===true;
  const exactInventory = result.sets.importClosure.status==='available'
    && JSON.stringify(cloneFiles.slice().sort())===JSON.stringify(currentFiles);
  if (!historical && !exactInventory) result.notes.push('Review the static import inventory against current sources.');
  result.status=historicalCopyOk&&currentCopyOk&&(historical||exactInventory)?'COPY-ONLY':'BLOCKED';
  result.runtimeStartupAuthorized=false;
  if(historicalCopyOk&&currentCopyOk)result.notes.push('Inventory copy and complete literal-closure TEMP copy verified only; no runtime startup authorization.');
}catch(e){result.copy.errors.push({message:e.message,code:e.code||null});result.status='BLOCKED';for(const dir of [cloneRoot,currentCloneRoot])if(dir){try{await fs.rm(dir,{recursive:true,force:true})}catch(cleanError){result.copy.errors.push({path:'TEMP clone cleanup after error',message:cleanError.message});result.status='BLOCKED'}}}finally{
  if(tempRoot){for(const [dir,key] of [[cloneRoot,'cloneRemoved'],[currentCloneRoot,'currentCloneRemoved']])if(dir){try{await fs.rm(dir,{recursive:true,force:true});result.temp[key]=!await fs.stat(dir).then(()=>true,()=>false)}catch(e){result.copy.errors.push({path:'TEMP clone cleanup '+key,message:e.message});result.temp[key]=false;result.status='BLOCKED'}}result.temp.manifest=path.join(tempRoot,'echo-closure-evidence-manifest.json');result.temp.completionReceipt=path.join(tempRoot,'echo-closure-completion.json');try{await fs.writeFile(result.temp.manifest,JSON.stringify(result,null,2)+'\n',{flag:'wx'});const completion={schema:'echo-closure-completion-v1',status:result.status,runtimeStartupAuthorized:false,currentClosureCopy:result.currentClosureCopy,temp:{cloneRemoved:result.temp.cloneRemoved,currentCloneRemoved:result.temp.currentCloneRemoved},manifestSha256:(await hash(result.temp.manifest)).sha256};await fs.writeFile(result.temp.completionReceipt,JSON.stringify(completion,null,2)+'\n',{flag:'wx'})}catch(e){result.copy.errors.push({path:'TEMP evidence finalization',message:e.message});result.status='BLOCKED'}}
}
console.log(JSON.stringify(result,null,2));if(result.status==='BLOCKED'||!result.temp.cloneRemoved||!result.temp.currentCloneRemoved||result.currentClosureCopy.status!=='COPY-ONLY')process.exitCode=2;
