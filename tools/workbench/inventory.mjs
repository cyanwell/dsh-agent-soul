// Project census and UI/API link inventory. This is a conservative static
// report, not proof that a handler is usable. Never scan personal runtime data.
import fs from 'node:fs';
import path from 'node:path';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';

const code=/\.(?:mjs|cjs|js|ts|jsx|tsx|html|css|rs|kt|kts|py|ps1|swift|ets|cs|cpp|hpp|c|h|xml|toml|sql|sh|cmd)$/i;
const safe=p=>!/(^|\/)(?:\.git|node_modules|data-private|private|target|\.env|\.local|_deploy|_forensics|\.idea|\.gradle|\.kotlin|_tmp)(?:\/|$)|^(?:dist|data|logs|credentials|config\.json)(?:\/|$)|\.(?:key|pfx|pem|jks|keystore|db|sqlite|token|log|tmp)$/i.test(p)&&!p.includes('..')&&!path.isAbsolute(p);
const git=(dir,...args)=>execFileSync('git',['--no-optional-locks','-C',dir,...args],{
  maxBuffer:64*1024*1024,encoding:'utf8',windowsHide:true,stdio:['ignore','pipe','pipe']
});
export const paths=(root,other=false)=>git(root,'ls-files','--cached',...(other?['--others','--exclude-standard']:[]),'-z').split('\0').filter(Boolean).filter(safe);
const sha=buf=>createHash('sha256').update(buf).digest('hex');
const norm=raw=>raw.replaceAll('\\','/').replace(/^\.\//,'');
const sum=rows=>rows.reduce((s,r)=>s+r,0);
const short=p=>p.split('/').pop();
export function area(file) {
  if(/(^|\/)(?:tests?|__tests__|androidTest)(?:\/|$)|\.test\.|selftest|(^|\/)benchmarks\//.test(file))return 'tests';
  if(file.startsWith('native/experimental/'))return 'experimental';
  if(file.startsWith('community/'))return 'community';
  if(file.startsWith('tools/wanwo/'))return 'protocol';
  if(/(^|\/)(?:vendor|vendored|third.party|patches|egui-ime)\//i.test(file))return 'third-party';
  if(/^src\/web\//.test(file))return /\.(?:css|html|js)$/.test(file)?'web':'web-api';
  if(/^src\/(?:memory|db|vctx)\//.test(file))return 'memory';
  if(/^src\/(?:agent|session|harness|llm|team)\//.test(file))return 'harness';
  if(/^src\//.test(file))return 'core';
  if(/^native\/agent-soul-desktop\//.test(file))return 'desktop';
  if(/^native\/(?:agentsoul-assets|agentsoul-ui)\//.test(file))return 'ui-lab';
  if(/^native\//.test(file))return 'native';
  if(/^mobile\/android\//.test(file))return 'android';
  if(/^mobile\/(?:ios|harmony)\//.test(file))return file.split('/')[1];
  if(/^mobile\//.test(file))return 'mobile-core';
  if(/^plugins\//.test(file))return 'plugins';
  if(/^tools\//.test(file))return 'tools';
  return 'other';
}
const front=new Set(['desktop','web','android','ios','harmony']);
const server=new Set(['core','web-api','memory','harness']);
const counter=(text,re)=>[...text.matchAll(re)].length;
let source,breaks;
function occurrence(text,at){
  if(text!==source){
    source=text;breaks=[];
    for(let p=text.indexOf('\n');p!==-1;p=text.indexOf('\n',p+1))breaks.push(p);
  }
  let lo=0,hi=breaks.length;
  while(lo<hi){let m=(lo+hi)>>>1;if(breaks[m]>=at)hi=m;else lo=m+1;}
  return lo+1;
}
const diagnostics={
  markers:/\b(?:TODO|FIXME|HACK|unimplemented!|todo!)\b|暂未实现|尚未接(?:线|入)|未接线|尚未实装/g,
  timers:/\b(?:setInterval|requestAnimationFrame|request_repaint(?:_after)?)\s*\(/g,
  syncIO:/\b(?:readFileSync|writeFileSync|readdirSync|execSync|execFileSync|spawnSync|std::fs::read|std::fs::write)\s*\(/g,
  literalColors:/#[A-Fa-f0-9]{6}(?:[A-Fa-f0-9]{2})?\b|\b(?:Color32::from_rgb[a]?|Color\(0x[A-Fa-f0-9]{8}\b)/g,
};
const note=(text,offset)=>/^\s*(?:\/\/|\/\*|\* |<!--|# )/.test(text.slice(text.lastIndexOf('\n',offset)+1,offset));
const compatibility = new Map([
  ['/api/core/restart','/api/system/restart-core'],
  ['/api/dualcore/status','/api/p/watchdog/status'],
  ['/api/dualcore/probe','/api/p/watchdog/probe'],
]);
const integrations=new Map([['/api/v1/agent/rigs','Creative Studio']]);
const endpoint=/["'\x60](\/api\/[A-Za-z0-9_./-]+)(?=["'?\x60$#{}])/g;
const imports=/(?:\bfrom\s+|\bimport\s*(?:\(\s*)?|\brequire\s*\(\s*)["']((?:\.{1,2}\/|\/shared\/)[^"'?#\n]+)["']/g;
const tags=/<(?:script|link)\b[^>]{0,320}?\b(?:src|href)=["'](\/shared\/[^"'?#\n]+)(?:[?#][^"']*)?["']/gi;

function links(text,p,known) {
  const edges=[],absent=[];
  if(!/\.(?:mjs|cjs|js|html)$/.test(p))return {edges,absent};
  const dir=path.posix.dirname(p);
  const inspect=m=>{
    if(note(text,m.index))return;
    const raw=m[1];
    if(!/\.(?:mjs|cjs|js|css|json|html)$/i.test(raw))return;
    const to=raw.startsWith('/shared/')?'src/web'+raw:path.posix.normalize(dir+'/'+raw);
    if(known.has(to))edges.push(to);
    else if(!/^(?:test|tests|tools|benchmarks|plugins)\//.test(p)&&!to.startsWith('..'))
      absent.push({file:p,line:occurrence(text,m.index),target:to});
  };
  for(const m of text.matchAll(imports))inspect(m);
  if(p.endsWith('.html'))for (const m of text.matchAll(tags))inspect(m);
  return {edges:[...new Set(edges)],absent};
}
// Track likely listener sites separately from runtime interaction evidence.
// Follow local script references, button ids, shorthand accessors and simple
// variable aliases. Arbitrary closures and delegated actions still need tests.
export function clickSites(modules){
  const hits=new Map(),rank=new Map();
  const lookup=String.raw`(?:[$\w]+\.)?(?:\$|getElementById|querySelector)\(\s*['"][#.\w:-]+['"]\s*\)`;
  // Only the receiver binds a click. Nodes mentioned in the callback are
  // not themselves buttons. A direct binding outranks an inferred alias.
  const token=new RegExp([
    String.raw`//[^\n]*|/\*[\s\S]*?\*/`,
    String.raw`\.target\.closest\(\s*['"](?<delegated>#[\w:-]+)['"]\s*\)`,
    String.raw`(?<receiver>`+lookup+String.raw`|[$\w]+)\s*\??\.\s*(?:onclick\s*=(?!=|\s*(?:null|undefined|false)\b)|addEventListener\(\s*['"]click['"])`,
    String.raw`(?<![.$\w])(?:(?<decl>const|let|var)\s+)?(?<name>[$\w]+)\s*=(?![=>])\s*(?<value>`+lookup+String.raw`)?`,
    String.raw`\b(?:const|let|var)\s+(?<shadow>[$\w]+)`,
    String.raw`"(?:\\[\s\S]|[^"\\\r\n])*"|'(?:\\[\s\S]|[^'\\\r\n])*'|\x60(?:\\[\s\S]|[^\x60\\\r\n])*\x60|[{}]`
  ].join('|'),'g');
  for(const {file,text} of modules){
    const scripts=/\.html?$/i.test(file)
      ? [...text.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script\s*>/gi)]
          .map(m=>[m[1],m.index+m[0].indexOf('>')+1])
      : [[text,0]];
    for(const [script,start]of scripts){
      const prefix=script.match(/getElementById\(\s*['"]([\w-]+-)['"]\s*\+/)?.[1]||'';
      const scopes=[new Map()];
      const scopeOf=name=>scopes.findLast(s=>s.has(name));
      const selector=expr=>{
        const m=expr?.match(/(\$|getElementById|querySelector)\(\s*["']([#.\w:-]+)["']/);
        return !m?null:m[1]==='querySelector'?m[2]:'#'+(m[1]==='$'?prefix:'')+m[2];
      };
      for(const m of script.matchAll(token)){
        const {receiver,name,decl,value,shadow,delegated}=m.groups;
        if(m[0]==='{'){scopes.push(new Map());continue;}
        if(m[0]==='}'){if(scopes.length>1)scopes.pop();continue;}
        if(shadow){scopes.at(-1).set(shadow,null);continue;}
        if(name){
          const scope=decl?scopes.at(-1):scopeOf(name)||scopes.at(-1);
          scope.set(name,selector(value));continue;
        }
        if(!receiver&&!delegated)continue;
        const literal=selector(receiver);
        const key=delegated||literal||scopeOf(receiver)?.get(receiver);
        const weight=literal?3:delegated?2:1;
        if(!key||weight<=(rank.get(key)||0))continue;
        hits.set(key,{file,line:occurrence(text,start+m.index),selector:key,
          via:literal?'direct':delegated?'delegation':'alias',...(delegated?{delegated:true}:{})});
        rank.set(key,weight);
      }
    }
  }
  return hits;
}
function components(text,file,modules=[]) {
  const bindings=clickSites([{file,text},...modules]);
  const buttons=[...text.matchAll(/<button\b[^>]{0,900}>/gi)];
  const seen=new Map(),duplicates=[];
  const literals=text.replace(/<script\b[\s\S]*?<\/script>/gi,'').replace(/<!--[\s\S]*?-->/g,'');
  for(const m of literals.matchAll(/\bid=["']([:\w.-]+)["']/g)){
    if(seen.has(m[1]))duplicates.push(m[1]);
    seen.set(m[1],true);
  }
  const controls=[];
  for(const b of buttons){
    const body=b[0];
    if(/\$\{/.test(body)&&!/\bid=["'][a-z][\w-]+["']/i.test(body))continue;
    const id=body.match(/\bid=["']([a-zA-Z][\w:.-]*)["']/)?.[1]||'';
    const declared=/\bonclick\s*=/i.test(body)||/\btype=["']submit["']/i.test(body);
    const delegation=/\bdata-[a-z0-9-]+\b/i.test(body);
    const named=!!id&&text.split(id).length>2;
    const classes=(body.match(/\bclass=["']([\w -]+)["']/i)?.[1]||'').split(/\s+/);
    const match=(id&&bindings.get('#'+id))||classes.map(c=>bindings.get('.'+c)).find(Boolean);
    const flag=declared?'inline-or-submit':match?.delegated?'delegated-target':match?'listener-site':delegation?'data-attribute':named?'id-referenced':'check-handler';
    controls.push({id:id||null,line:occurrence(text,b.index),flag,...(match?{listener:match}:{})});
  }
  return {file,buttons:controls.length,controls,duplicateIds:[...new Set(duplicates)]};
}
function routeMap(occurrences) {
  const exact=new Map(),prefix=new Set(),calls=new Map();
  for(const row of occurrences){
    if(row.side==='server'){
      if(row.route.endsWith('/'))prefix.add(row.route);
      else if(!exact.has(row.route))exact.set(row.route,row);
    }else if(row.side==='client'){
      if(!calls.has(row.route))calls.set(row.route,[]);
      calls.get(row.route).push(row);
    }
  }
  return [...calls].sort(([a],[b])=>a.localeCompare(b)).map(([url,sites])=>{
    const owner=exact.get(url);
    const primary=compatibility.get(url);
    const external=integrations.get(url);
    return {path:url,clients:[...new Set(sites.map(s=>s.area))],uses:sites.length,
      file:sites[0].file,line:sites[0].line,
      fallbackFor:primary||null,external:external||null,
      evidence:owner?'server-literal':external?'external':primary&&exact.has(primary)?'compatibility':[...prefix].some(p=>url.startsWith(p))||url.endsWith('/')?'prefix-or-dynamic':'needs-trace',
      matchedFile:owner?.file||null,matchedLine:owner?.line||null};
  });
}
function bucket(entries,prop){
  const groups=new Map();
  for(const e of entries){
    const key=e[prop];
    if(!groups.has(key))groups.set(key,[]);
    groups.get(key).push(e);
  }
  return [...groups].map(([group,items])=>({
    group,files:items.length,lines:sum(items.map(e=>e.lines)),bytes:sum(items.map(e=>e.bytes)),
    maxLines:Math.max(...items.map(e=>e.lines)),over2000:items.filter(e=>e.lines>=2000).length,
    ...Object.fromEntries(Object.keys(diagnostics).map(k=>[k,sum(items.map(e=>e[k]))])),
  })).sort((a,b)=>b.lines-a.lines);
}
export const projectRoot = fileURLToPath(new URL('../../',import.meta.url));
export function inventory(root=projectRoot){
  const current=paths(root,true);
  const known=new Set(current),tracked=new Set(paths(root));
  const files=[],missing=[],pages=[],routes=[],entered=[],skipped=[];
  for(const raw of current.sort()){
    const file=norm(raw);
    if(!safe(file)||!code.test(file))continue;
    const abs=path.join(root,file);
    if(!fs.existsSync(abs)){skipped.push({file,reason:'missing'});continue;}
    const st=fs.lstatSync(abs);
    if(!st.isFile()||st.size>8*1024*1024){skipped.push({file,reason:'not-regular-or-large'});continue;}
    const buf=fs.readFileSync(abs);
    if(buf.includes(0)){skipped.push({file,reason:'binary'});continue;}
    const rawText=buf.toString('utf8'),text=rawText.replace(/^\uFEFF/,'');
    const count=counter(text,/\n/g)+(text.endsWith('\n')||!text.length?0:1);
    const group=area(file);
    const row={file,area:group,lines:count,bytes:st.size,tracked:tracked.has(file),hash:sha(buf)};
    for(const [name,re]of Object.entries(diagnostics))row[name]=counter(text,re);
    const {edges,absent}=links(text,file,known);
    row.imports=edges;
    missing.push(...absent);
    if(file.startsWith('src/web/')&&file.endsWith('.html')){
      const modules=[];
      for(const dep of edges.filter(s=>s.startsWith('src/web/')&&s.endsWith('.js')&&safe(s))){
        const entry=path.join(root,dep);
        if(!fs.existsSync(entry))continue;
        const info=fs.lstatSync(entry);
        if(info.isFile()&&info.size<=2*1024*1024)modules.push({file:dep,text:fs.readFileSync(entry,'utf8')});
      }
      pages.push(components(text,file,modules));
    }
    if(front.has(group)||server.has(group)){
      const side=server.has(group)?'server':'client';
      for(const m of text.matchAll(endpoint))if(!note(text,m.index))routes.push({file,line:occurrence(text,m.index),route:m[1],side,area:group});
      for(const m of text.matchAll(diagnostics.markers))if(!note(text,m.index))entered.push({file,line:occurrence(text,m.index),kind:m[0]});
    }
    files.push(row);
  }
  const endpoints=routeMap(routes);
  const knownApp=files.filter(e=>front.has(e.area)||server.has(e.area)||e.area==='mobile-core'||e.area==='native');
  const metrics={indexed:known.size,code:files.length,lines:sum(files.map(e=>e.lines)),application:knownApp.length,
    applicationLines:sum(knownApp.map(e=>e.lines)),applicationOver2000:knownApp.filter(e=>e.lines>=2000).length,
    pageCount:pages.length,buttonSites:sum(pages.map(p=>p.buttons)),apiLiterals:endpoints.length,
    listenerSites:sum(pages.map(p=>p.controls.filter(c=>c.listener).length)),
    buttonsNeedTrace:sum(pages.map(p=>p.controls.filter(c=>c.flag==='check-handler').length)),
    apiDirect:endpoints.filter(x=>x.evidence==='server-literal').length,apiNeedTrace:endpoints.filter(x=>x.evidence==='needs-trace').length,
    missingImports:missing.length,duplicateIds:sum(pages.map(p=>p.duplicateIds.length))};
  source=null;breaks=[];
  return {schema:'agentsoul.source-census/1',metrics,areas:bucket(files,'area'),pages,missing,markers:entered,
    largest:knownApp.slice().sort((a,b)=>b.lines-a.lines).slice(0,30).map(({file,lines,area})=>({file,lines,area})),
    endpoints,files,skipped};
}
export function impact(report,changed){
  const touched=new Set(changed.map(norm));
  const incoming=new Map();
  for(const f of report.files)for(const dep of f.imports){
    if(!incoming.has(dep))incoming.set(dep,[]);
    incoming.get(dep).push(f.file);
  }
  const queue=[...touched];
  for(let i=0;i<queue.length;i++)for(const file of incoming.get(queue[i])||[]){
    if(!touched.has(file)){touched.add(file);queue.push(file);}
  }
  return {changed:changed.length,reachable:touched.size,areas:[...new Set([...touched].map(area))],
    tests:[...touched].filter(k=>/^test\/.*\.test\.mjs$/.test(k)).sort(),paths:[...touched].sort()};
}
