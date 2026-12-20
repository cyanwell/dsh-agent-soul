// Explicit, isolated real-model integration check. The database and preferences
// live in a temporary directory. Use an installed public mobile-lite model.
import assert from 'node:assert/strict';
import {tmpdir} from 'node:os';
import {mkdtempSync,rmSync,mkdirSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {createHash} from 'node:crypto';
import {setTimeout as delay} from 'node:timers/promises';
import {openMetaStore,buildSearchText} from '../src/db/index.mjs';
import {createEchoEmbedderManager} from '../src/memory/echo-embedder-manager.mjs';
import {createEchoMemoryKernel} from '../src/memory/echo-kernel.mjs';
import {createEchoEmbedder} from './echo-embed.mjs';
const modelsRoot=resolve(process.env.ECHO_MODELS_ROOT||'models');
const dir=mkdtempSync(join(tmpdir(),'echo-elastic-check-'));
const dataDir=join(dir,'data'),dbPath=join(dataDir,'meta.sqlite');
mkdirSync(dataDir);
const meta=openMetaStore({path:dbPath,mode:'readwrite'});
const manager=createEchoEmbedderManager({dataDir,modelsRoot,dbPath});
const loads=[];
let kernel;
const time='2026-12-20T00:00:00Z';
const hash=text=>createHash('sha256').update(text).digest('hex');
try{
  meta.migrate();
 const db=meta.db;
 const insertSource=db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'synthetic')");
 const add=db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,'ws',?,1,'demo.jsonl','assistant','chat',?,0,?,?,?)");
 const fts=db.prepare("INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,?,?,?)");

  const source='observatory';
  const rows=['海岸观测站的轮值记录交给潮汐小队。','花园里的桂花树适合早春移植。','回声展览会的开幕式安排在冬季。'];
  insertSource.run(source,'/test/'+source,'echo-index/1','v4log',3,3,hash(source),time,time);
  rows.forEach((text,i)=>{
    add.run(source,i,i+1,time,'ocean',i+1,text.length,text,hash(text),'dialogue');
    fts.run(buildSearchText(text).searchText,text,source,i,'ocean',i+1);
  });
  const tier='echo-qwen3-elastic';
  kernel=createEchoMemoryKernel({dataDir,modelsRoot,resolveMetaPath:()=>dbPath,embedderManager:manager,readonly:true,
    embedderFactory:async(t,spec)=>{
      loads.push([t,spec.subtier,spec.dimension]);
      return createEchoEmbedder({tier:t,dataDir,modelsRoot,...spec});
    }});
  for(const dimension of [256,128]){
    const conf=manager.configureElastic({subtier:'tier-mobile-lite',dimension,activate:true,db});
    assert.ok(conf.installed,'Install the public tier-mobile-lite before running this check');
    assert.equal(conf.activeTier,tier);
    assert.equal(manager.getEffectiveSearchTier(db),'bge-small-zh');
    const r=manager.startWindowBuild({tier,dbPath,maxWords:10});
    assert.ok(r.started,r.message);
    const t0=Date.now();
    while(manager.getBuildJob().state==='running'&&Date.now()-t0<300000)await delay(160);
    const info=manager.getBuildJob();
    console.log('build',dimension,info.state,info.windowsWritten,info.lastLine);
    assert.equal(info.state,'completed',info.error||'build timeout');
    assert.equal(manager.getEffectiveSearchTier(db),tier);
    const hit=await kernel.recall({sessionId:'check',query:'海岸观测站的轮值记录交给谁',stage:'L2',evidenceRoute:'hybrid',budgetMs:120000});
    console.log('search',hit.verdict,hit.channels?.vector?.count,hit.channels?.vector?.dimension,hit.abstainReason,hit.channels?.vector?.reason);
    assert.equal(hit.channels?.vector?.dimension,dimension);
    assert.ok(hit.channels.vector.count>=1);
    assert.ok(hit.results.some(x=>x.ptr==='v4log:ocean#seq=1'));
  }
  assert.deepEqual(loads.map(x=>x[2]),[256,128]);
  console.log('ok',JSON.stringify(loads));
}finally{
  kernel?.close();manager.close();meta.close();rmSync(dir,{recursive:true,force:true,maxRetries:8,retryDelay:100});
}
