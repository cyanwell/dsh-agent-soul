// Read-only importer for the reviewed snapshot. Raw paths, answers and logs never leave this process.
import fs from 'node:fs';
import path from 'node:path';
import { parse, hash, here, canonical, main, cli, requireThat as check, pretty, atomic, json } from './io.mjs';
import { strata, slice, ratio } from './standard.mjs';

export function importAudit(ext, kit, repo) {
  const evidence = [];
  function load(dir, rel, format='json') {
    const data = fs.readFileSync(path.join(dir, rel));
    evidence.push({ file:path.basename(rel), sha256:hash(data) });
    const text = data.toString('utf8').replace(/^\uFEFF/, '');
    return format === 'json' ? parse(text) : text;
  }
  const audit = 'v401_benchmark_audit_report.md', hive='hive_v401_e2e_summary.json';
  const lme='lme_v401_summary.json', loco='locomo_v401_summary.json', gold='v401_golden80_real.json';
  const sample='benchmark-systems.sample.json', cache='lme_v401_e2e_cache.jsonl';
  const wave='wave1-report.md', history='hive_v33_e2e_and_39rr_summary.json', retrieval='retrieval_summary_v32.json';
  const report=load(ext,audit,'text');
  const H=load(ext,hive), L=load(ext,lme), M=load(ext,loco), G=load(ext,gold);
  const legacy=load(kit,sample), old=id=>legacy.systems.find(s=>s.id===id);
  const v33=load(ext,'../v33/'+history), v32=load(ext,'../e2e-out-v32-qwen3/'+retrieval);
  const upstream=load(ext,'../hive-memory-bench/README.md','text');
  const supplement='新推理库_千问RAG与OpenViking实测_v1.0.md', fastHistory='hive_v33_fast_and_hopfield_summary.json';
  const original=load(ext,'../hive-memory-bench/docs/'+supplement,'text');
  check(original.includes('**87.3%**')&&original.includes('**76.6%**'),'需核实 552 补测锚');
  const decoyFast=load(ext,'../v33/'+fastHistory).track39WrongCh[2];
  const W=load(repo,'docs/v4/'+wave,'text');
  check(report.includes('REJECT') && W.includes('99.12%') && W.includes('225') && W.includes('1,000'), '核验审计版本');
  check(upstream.includes('87.7%') && upstream.includes('82.4%') && upstream.includes('25,241'), '核验上游版本');
  const flag='echo-v401-flagship', fast='echo-v401-fast', dsb='echo-v401-dsb-2050';
  const hf='echo-v33-flagship', hq='echo-v33-fast', ling='lingshu-flash-v401', prior='lingshu-flash-history';
  const flash=H.model, chat='deepseek-chat', ll='fullctx-flash-lme', ml='fullctx-flash-locomo';
  check(L.model===flash && M.model===flash && !H.limit && !L.limit && !M.limit, '非完整自测批');
  const systems=[];
  function add(id, source=id, role, name) {
    const s=old(source);
    systems.push({id,name:name||s.name,role:role||(s.group==='anchor'?'anchor':s.isAnchor?'history':s.group==='baseline'?'baseline':'entry'),
      tier:s.writeTier,verbatim:s.localLossless,reversible:s.reversibleHygiene,negative:s.negativeRouting});
  }
  for (const s of legacy.systems) add(s.id);
  add(dsb,fast,'ablation','ECHO v4.0.1 dSB 2050');
  add(ling,'lingshu-t3','entry','灵枢 0.10.0 · 本批 Top-3');
  add(prior,'lingshu-t3','history','灵枢 0.10.0 · 历史 Top-3');
  add('zep-mini-mem0','zep-4o-mini','entry','Zep 4o-mini · Mem0 复现');
  systems.push({id:'wave1-v400',name:'AgentSoul v4.0.0 · Wave 1',role:'context',tier:null,verbatim:null,reversible:null,negative:null});
  const batches=[];
  function batch(id,type,ruler,protocol,sources,notes,body,scope='live') {
    const track=({hive:'CN-LongDoc',decoyOnly:'CN-LongDoc',paired:'EN-LongMem',overall:'EN-LongMem',core:'EN-MultiSession'})[type]||'Local-Governance';
    batches.push({id,track,type,scope,ruler,protocol,sources,notes,...body});
  }
  const hits=x=>x.tp+x.tn;
  const names=['echo_v401_flagship_rr','echo_v401_fast','lingshu'];
  function cnRow(id,i,historical=false) {
    const arm=i===2?'top3':'top1';
    function readArm(n) {
      const data=historical?v33.v32E2eRef['track'+n]:H['e2e'+n].arms;
      const prefix=historical?['echo_v32_qwen3_rr','echo_v32_qwen3_base','lingshu'][i]:names[i];
      const r=historical?v32['track'+n][[2,1,0][i]]:H.retrieval['track'+n][prefix];
      check(r.n===n && (!historical || [i===0?'Reranker':i===1?'无精排':'灵枢'].some(k=>r.name.includes(k))), '检索档位不一致');
      const a=data[prefix+'_'+arm], alt=data[prefix+(arm==='top1'?'_top3':'_top1')];
      check(a.tp+a.fn===n/2 && a.tn+a.fp===n/2,'非平衡语料');
      return {score:hits(a),chars:a.avgChars,empty:a.emptyMaterialCount??null,top1:r.top1,top3:r.top3,p50:r.p50Ms,
        alternate:alt?{score:hits(alt),chars:alt.avgChars}:null};
    }
    const r=H.retrieval.track39WrongCh[names[i]];
    return {id,arm,a:readArm(552),b:readArm(476),decoy:historical?null:
      {top1:r.top1,top3:r.top3,pre3:Math.round(r.preCrag.top3Pct*0.39),refusals:r.cragAbstainCount}};
  }
  batch('hive-401','hive',flash,H.protocol+' · Post-CRAG',[hive,audit],[
    '552 极速有 18 次空材料，16 负、2 正，均答否。净多对 1 题来自错章保守答否，不能据此声称检索超越真章。476 极速另有 17 次空材料。',
    '两档注入三章的判断分都低于单章，额外文字可能干扰阅读。检索 Top-3 命中与三章判断分分别报告。',
    '另测 39 题假标题，旗舰与极速分别拒取 2、5 题。旗舰拒取前全部命中，拒取后仅 37 题命中。灵枢使用三章，按同一答题协议对比。',
    '本批未重测 47.8 万窗常驻内存或冷启，不能沿用历史物理压测。'
  ],{scale:'hits',anchor:{a:hits(H.e2e552.arms.oracle),b:hits(H.e2e476.arms.oracle)},rows:[flag,fast,ling].map((id,i)=>cnRow(id,i))});
  batch('hive-history','hive',flash,'v3.3 历史表引用的 v3.2 同批回归臂',[sample,history,retrieval],[
    '沿用历史表的同源参考，检索与判断取历史原批。v3.3 句窗跨时段补测及 39 题复测不拼入此批。'
  ],{scale:'hits',anchor:{a:hits(v33.v32E2eRef.track552.oracle),b:hits(v33.v32E2eRef.track476.oracle)},rows:[hf,hq,prior].map((id,i)=>cnRow(id,i,true))},'history');
  batch('decoy-history','decoyOnly',flash,'Wave 4 · 39 WrongCh',[history,fastHistory],[
    'v3.3 旗舰复排与极速三进制路径的假标题专项，独立于历史 1,028 题主臂。'
  ],{rows:[v33.wrongCh39FlagshipRerankV33,decoyFast].map(({top1,top3,p50Ms},i)=>({id:i?hq:hf,top1,top3,p50:p50Ms}))},'history');
  function published(id) {
    const x=old(id).hive;
    const arm=(score,chars)=>({score,chars,empty:null,top1:null,top3:null,p50:null,alternate:null});
    const b=x.track476BalAccTop1??x.track476BalAccTop3;
    return {id,arm:id==='lingshu-t3'?'top3':id==='dsh-memu-t1'?'top1':'default',
      a:arm(x.track552BalAcc,x.track552AvgChars),b:b==null?null:arm(b,id==='lingshu-t3'?6024:x.track476AvgCharsTop1),decoy:null};
  }
  batch('chat-main','hive',chat,'上游 README · 单断言 T=0',[sample,'README.md'],[
    '使用上游同轮公布的准确率与字数。精度受原表舍入限制。未公布检索计数及耗时。'
  ],{scale:'percent',anchor:{a:87.7,b:82.4},rows:['dsh-memu-t1','lingshu-t3','surfcore','dsh-rofm'].map(published)},'paper');
  batch('chat-supplement','hive',chat,'上游 2026-11-09 补测',[sample,'README.md',supplement],[
    '仅有 552 题。按补测报告同批真章 87.3% 折算，未采用其他轮次的 87.7%。未测 476，不进入合并主榜。'
  ],{scale:'percent',anchor:{a:87.3,b:null},rows:['openviking','qwen-rag-4b'].map(published)},'paper');

  // Reconstruct the exact matched panel from de-duplicated rows. Retain outcome codes only.
  const logs=load(ext,cache,'text').trim().split(/\r?\n/).map(parse);
  const arm=label=>new Map(logs.filter(r=>r.ctxLabel===label).map(r=>[r.qi,r]));
  const f=arm('flagship_rr'), q=arm('fast_no_rr'), fc=arm('full_context_124k');
  const rows=[...f.values()].sort((x,y)=>x.qi-y.qi);
  check(rows.length===500 && rows.every((r,i)=>r.qi===i),'LME 索引不完整');
  const panel=strata.flatMap(([name,n])=>{
    const sub=rows.filter(r=>r.questionType===name);
    check(sub.length===n,'LME 分层失配');
    return sub.map(r=>[r,q.get(r.qi)??r,fc.get(r.qi)]);
  });
  function code(r) {
    if(r.upstreamFiltered) {
      check(r.upstreamStatus===502 && !r.correct,'需核实上游分类');
      return 'U';
    }
    check(r.pred?.trim() && typeof r.correct==='boolean','无效答卷');
    return r.correct?'1':'0';
  }
  const part=slice.map(i=>panel[i]);
  check(part.every(p=>p.every(r=>r?.questionId===p[0].questionId)), '共同题号不同');
  const common=part.filter(p=>p.every(r=>!r.upstreamFiltered));
  const same=L.sameRulerStratifiedComparison.effectiveExclUpstreamFiltered.commonValidComparison;
  for(const [i,k] of ['echo_v401_flagship','echo_v401_fast','full_context_124k'].entries()){
    check(common.length===same[k].n && common.filter(p=>p[i].correct).length===same[k].ok,'配对交集与摘要冲突');
  }
  const R=L.retrieval;
  batch('lme-401','paired',flash,'官方分类裁判 · T=0 · raw + ECHO-T0',[lme,cache,audit],[
    '审计初版因 29 条空答被阻断。后续补跑后有效答卷空答为 0。旧缓存仍有 28 条失败占位，共用一次，汇总为 29 次上游失败（旗舰 9、极速 11、全文 9）。HTTP 502 不能证明内容安全命中。',
    '按层取 101 题，三方共同有效 92 题，净差只在同一交集计算。全量口径反映服务可用性，不用受拦截影响的原始切片差。',
    '每题 38–62 个会话，样本不足以启用软白化。旗舰在弃权、用户事实占优，极速在偏好、知识更新占优，全量多答对两题。小切片差异仅作描述。'
  ],{abs:panel.map(([r])=>Number(r.isAbs)).join(''),anchor:{id:ll,tokens:R.avgFullContextTokens,outcomes:part.map(p=>code(p[2])).join('')},
    rows:[flag,fast].map((id,i)=>{
      const outcomes=panel.map(p=>code(p[i])).join(''), v=L[i?'echo_v401_fast_no_rr':'echo_v401_flagship_rr'];
      check(v.ok===outcomes.split('1').length-1 && v.upstreamFilteredCount===outcomes.split('U').length-1 && !v.emptyPredCount && !v.judgeFailedCount,'LME 全量不一致');
      return {id,outcomes,tokens:i?R.avgFastTokens:R.avgFlagshipTokens,p50:i?R.fastP50Ms:R.rerankP50Ms};
    })});
  function pubLme(key,ids,source,aid=null,history=false) {
    const x=old(ids[0]).longMemEvalS, base=x.slice101FullContext??x.fullContextAnchor;
    const anchor=base==null?null:{id:aid,score:base,tokens:x.fullCtxTokensAnchor,n:history?101:500,p50:aid?old(aid).longMemEvalS.searchP50Ms:null};
    batch(key,'overall',history?flash:x.rulerFamily,source,[sample],[history?'历史全量与旧切片，缺三方共同掩码。极速未跑此项。':'论文转录，仅有公开总分。没有本批 124k 共同切片，不折算净胜。'],
      {anchor,rows:ids.map(id=>{const r=old(id).longMemEvalS;return {id,overall:r.overall,pref:r.pref,abstention:r.abstention,tokens:r.ctxTokens,p50:r.searchP50Ms,slice101:r.slice101Overall??null};})},history?'history':'paper');
  }
  pubLme('lme-history',[hf],'v3.3 历史锚 · T=0',null,true);
  const ht='Hindsight arXiv 2512.12818 表 3', zp='Zep arXiv 2501.13956 表 2、3';
  pubLme('hindsight-gem3',['hindsight-gem3','supermemory-gem3'],ht);
  pubLme('hindsight-oss',['hindsight-oss20b'],ht);
  pubLme('hindsight-4o',['supermemory-4o'],ht);
  pubLme('zep-4o',['zep-4o'],zp,'fullctx-4o-lme');
  pubLme('zep-mini',['zep-4o-mini'],zp);

  const T=M.retrieval;
  const coreRows=[flag,fast,dsb].map((id,i)=>{
    const k=['echo_v401_flagship_rr','echo_v401_fast_softwhite','echo_v401_softwhite_dsb_2050'][i];
    const arm=M.coreArms[k], adv=M.adversarialCat5Dual[k];
    const rec=[T.flagshipRerank,T.fastSoftWhite,T.softWhiteDsb2050][i];
    const parts=Object.values(arm.byLocomoCat).map(r=>Math.round(r.n*r.jScore/100));
    const score=parts.reduce((x,y)=>x+y);
    check(Math.abs(ratio(score,1540)-arm.overall.jScore)<=0.005 && !adv?.protocol2_strictLlmJudge.judgeParseFailures,'Core 加权或裁判错误');
    return {id,score,parts,tokens:rec.avgEchoTokens,p50:rec.p50Ms??null,cat5:adv?{
      regex:adv.protocol1_regex16.honestAbstainCount,strict:adv.protocol2_strictLlmJudge.strictPassCount,
      fp:adv.protocolDelta.regexPassButStrictFail,fn:adv.protocolDelta.regexFailButStrictPass,direct:adv.cragDirectAbstainCount}:null,
      crag:adv?{action:i?'abstain':'flag',n:rec.coreCragFlagCount??rec.coreCragFalseAbstainCount}:null};
  });
  batch('locomo-401','core',flash,'Mem0 J · T=0 · Cat-5 双协议',[loco,audit],[
    '旗舰 Core 标记 105 题，仍可使用扩展证据。极速 Core 误弃权 103 题。两档对抗题均直接弃权 40 次。',
    '协议一为 16 短语正则，协议二检查拒答且未采信陷阱。旗舰正则假阳性 1 例（序号 1339），极速 0 例。雷达只取协议一。',
    'dSB 是预算 2050 的 Core 消融臂。未跑 Cat-5。打包耗时不能替代完整检索延迟。'
  ],{scale:'hits',anchor:{id:ml,score:Math.round(M.coreArms.full_context_self_ruler.overall.jScore*15.4),tokens:T.avgFullContextTokens,p50:null},rows:coreRows});
  function pubCore(key,ids,source,aid=null,history=false){
    const x=old(ids[0]).locomo10;
    const anchor=x.fullContextAnchor==null?null:{id:aid,score:x.fullContextAnchor,tokens:x.fullCtxTokensAnchor,p50:aid?old(aid).locomo10.searchP50Ms:null};
    batch(key,'core',history?flash:x.rulerFamily,source,[sample],[history?'v3.3 仅作纵向参考，旧批全文与正则各归原批。':'论文转录，未披露的用量、耗时或对抗成绩保持缺测。全文耗时与检索耗时分列。'],
      {scale:'percent',anchor,rows:ids.map(key=>{
        const r=old(key).locomo10, regex=Math.round(r.advAbstain*4.46),strict=Math.round(r.advAbstainStrictLlm*4.46);
        return {id:key==='zep-4o-mini'?'zep-mini-mem0':key,score:r.overallJ,parts:null,tokens:r.ctxTokens,p50:r.searchP50Ms,
          cat5:history?{regex,strict,fp:r.advAbstainRegexFalsePositives,fn:strict-regex,direct:null}:null,crag:null};
      })},history?'history':'paper');
  }
  pubCore('locomo-history',[hf,hq],'v3.3 历史锚 · T=0',null,true);
  pubCore('mem0-mini',['zep-4o-mini','mem0','mem0-graph','rag-k2-256','langmem','openai-memory'],'Mem0 arXiv 2504.19413 表 1、2','fullctx-4omini-locomo');
  for(const key of ['hindsight-gem3','hindsight-oss20b','memobase']) pubCore('core-'+key,[key],'Hindsight arXiv 2512.12818 表 4');
  const g=G.hybrid, m=g.metrics;
  check(!G.diagnosticSyntheticEmbedder && G.totalQueries===80 && G.embedderModel.kind==='onnx','Golden 模型或样本错误');
  const groups=['exact_symbol','stale_fact_override','negation_constraint','multihop_2hop'].map(k=>g.byCategory[k]);
  batch('golden-401','golden',G.embedder,'Golden 80 · real ONNX DML · hybrid',[gold,sample,audit],[
    '审计报告所说的旧实测属于 v4.0.0。此处采用审计之后单独生成的 v401 文件，两档共用一次混合检索测量，未获生产认证。',
    '可答题中 11/64 误弃权，二跳占 7/16。负例正确拒答率按 16 题计算，不能解读为所有拒答都正确。',
    '零云写是写入路径的架构声明，答卷和裁判可联网。此版本没有同批换气与回写回放。'
  ],{rows:[{ids:[flag,fast],recall:groups.map(r=>ratio(Math.round(r.RecallAt5*16),16)),
    falseAbstain:groups.map(r=>Math.round(16*r.FalseAbstainRate)),negative:Math.round(16*m.AbstainPrecision),
    stale:Math.round(16*m.StaleFactSuppressionRate),negation:Math.round(16*m.NegationTop1Acc),
    mrr:Number((100*m.MRRAt10).toFixed(2)),p95:m.P95LatencyMs,certified:G.productionCertified}]});
  batch('golden-history','legacy','v3.3','历史汇总字段',[sample],['历史表未提供可核对的分项和同版真实模型记录，只列原报值。'],
    {rows:[{ids:[hf,hq],reported:old(hf).golden80}]},'history');
  batch('wave1-history','wave','v4.0.0','Wave 1 · AgentLoop cache-aware-turn-fold',[wave],[
    '十轮跨轮字节前缀复用，未触发折叠压力线。独立回放检查隐式污染写入和分区泄漏。仅属 v4.0.0。'
  ],{rows:[{id:'wave1-v400',prefix:99.12,turns:10,requests:30,roundTrips:20,verified:20,feedback:1000,pollutions:0,leaks:225,detected:225}]},'history');
  return {standard:'agentsoul-memory/3.0',kind:'release',asOf:'2026-12-14',evidence,systems,batches};
}
if(main(import.meta.url)) cli(()=>{
  const [ext,kit,repo,action]=process.argv.slice(2);
  check(ext&&kit&&repo&&(!action||action==='--candidate'),'用法 node import-audit.mjs <v40> <benchmark-kit> <repo> [--candidate]');
  const data=importAudit(ext,kit,repo);
  if(action) atomic(here('candidate.v3.json'),pretty(data));
  else check(canonical(data)===canonical(json(here('unified-results.v3.json'))),'来源与已发布快照有差异');
  console.log('OK  '+data.evidence.length+' 份证据 · '+data.systems.length+' 个配置与对照 · '+data.batches.length+' 个批次');
});
