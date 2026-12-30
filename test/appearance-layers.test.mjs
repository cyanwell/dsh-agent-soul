import assert from 'node:assert/strict';
import test from 'node:test';
import {createServer} from 'node:http';
import {once} from 'node:events';
import {readFileSync,rmSync,mkdtempSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {catalog,layoutState,togglePreset,componentStyle,applyPreset} from '../src/web/shared/preset-ui.js';
import {wallpaperItems,wallChoices} from '../src/web/shared/wallpaper.js';
import {validateThemeManifest,handleThemesApi} from '../src/web/themes.mjs';
import {normalizeWallpaperGallery,buildThemeAssetGraph,auditSoulthemePackage} from '../src/web/theme-audit.mjs';
import {syncUiPresets} from '../tools/sync-ui-presets.mjs';

const manifest=JSON.parse(readFileSync(new URL('../themes/agentsoul-ion/manifest.json',import.meta.url),'utf8'));
const installed=JSON.parse(readFileSync(new URL('../themes/registry.json',import.meta.url),'utf8')).themes;
test('Every installed theme has an explicit style in every UI preset. No theme variant can change a host',()=>{
  const state=syncUiPresets();
  assert.equal(state.ok,true);assert.equal(state.pairs,catalog.presets.length*installed.length);
  assert.equal(state.outputs,3);
  for(const p of catalog.presets)for(const {id} of installed){
    const normal=componentStyle(p,id);
    assert.notEqual(normal.family,'default');
    assert.ok(normal.radius<=p.radius&&normal.gap>=6);
    assert.equal(componentStyle(p,id,'off').motionMs,0);
    assert.ok(componentStyle(p,id,'reduced').motionMs<=90);
    const writes={};
    const root={dataset:{theme:id},style:{setProperty:(key,value)=>{writes[key]=value;}}};
    applyPreset(root,p);
    assert.equal(root.dataset.theme,id);
    assert.equal(root.dataset.uiPreset,p.id);
    assert.ok(Object.keys(writes).every(k=>k.startsWith('--as-ui-')));
    assert.equal(writes['--as-ui-radius'],normal.radius+'px');
    assert.equal(writes['--as-ui-rail'],p.rail+'px');
  }
  const old=layoutState('{"current":"astral-island"}');
  assert.equal(old.current,'ion-star-tide');assert.equal(togglePreset(old),'classic');
  assert.equal(togglePreset(layoutState('{"current":"classic","last":"astral-island"}')),'ion-star-tide');
});
test('A wallpaper is just a local image with a stable identifier, never inline CSS or a palette',()=>{
  const item=manifest.wallpaperGallery[0];
  assert.equal(manifest.wallpaperGallery.length,8);
  for(const entry of [[{...item,asset:'../escape.webp'}],[{...item,asset:'image.svg'}],
    [{...item,asset:'https://example.invalid/image.jpg'}],[{...item,label:'<script>'}],[{...item,palette:{}}],
    [item,item],[item,{...item,id:'other'}],Array(33).fill(item)]){
    const errors=[];normalizeWallpaperGallery(entry,errors);
    assert.ok(errors.length);
    assert.equal(validateThemeManifest({...manifest,wallpaperGallery:entry}).ok,false);
  }
  const choices=wallChoices('{"classic":"../../file","tide-arc":"none","ion-star-tide":"agentsoul-ion/classic-tide","extra":"x/x"}');
  assert.deepEqual(choices,{'tide-arc':'none','ion-star-tide':'agentsoul-ion/classic-tide'});
  assert.equal(wallpaperItems([{...manifest,auditOk:false}]).length,0);
  const graph=buildThemeAssetGraph(manifest);
  for(const entry of manifest.wallpaperGallery)assert.ok(graph.nodes.has(entry.asset));
});
test('Exported ION soultheme contains every gallery image. Undeclared attachments cannot pass validation',async t=>{
  const dataDir=mkdtempSync(path.join(tmpdir(),'ags-wp-'));
  const http=createServer((req,res)=>{
    const url=new URL(req.url,'http://127.0.0.1');
    handleThemesApi(req,res,url.pathname,{dataDir}).catch(()=>{res.writeHead(500);res.end();});
  });
  http.listen(0,'127.0.0.1');await once(http,'listening');
  t.after(async()=>{http.closeAllConnections();await new Promise(r=>http.close(r));rmSync(dataDir,{recursive:true,force:true,maxRetries:2});});
  const base='http://127.0.0.1:'+http.address().port;
  const r=await fetch(base+'/api/themes/export/agentsoul-ion?format=soultheme');
  const pkg=await r.json();
  assert.equal(r.status,200,pkg.code);
  assert.equal(pkg.manifest.wallpaperGallery.length,8);
  for(const w of pkg.manifest.wallpaperGallery){
    const content=pkg.assets[w.asset];assert.match(content,/^data:image\/webp;base64,/);
    const p=await fetch(base+'/api/themes/asset/agentsoul-ion/'+w.asset);
    assert.equal(p.status,200);assert.equal(Buffer.from(await p.arrayBuffer()).toString('base64'),content.split(',')[1]);
  }
  const v=auditSoulthemePackage({...pkg,assets:{...pkg.assets,'gallery/unused.webp':pkg.assets[manifest.wallpaperGallery[0].asset]}},
    {profile:'package',allowBuiltinId:true});
  assert.equal(v.ok,false);assert.match(JSON.stringify(v),/UNREFERENCED_ASSET/);
});
