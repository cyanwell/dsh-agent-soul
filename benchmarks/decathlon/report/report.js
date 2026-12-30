'use strict';
(()=>{
const $=s=>document.getElementById(s);
const data=JSON.parse($('data').textContent);
const esc=x=>String(x??'').replace(/[&<>"']/g,ch=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[ch]));
const fmt=n=>Number(n).toLocaleString('en-US',{maximumFractionDigits:2});
const pct=x=>Number(x*100).toFixed(2)+'%';
const pad=(n,k=2)=>String(n).padStart(k,'0');
const set=(id,text)=>{const el=$(id);if(el)el.textContent=text};
const html=(id,text)=>{const el=$(id);if(el)el.innerHTML=text};
const questions=data.tracks.flatMap(t=>t.items.map(x=>({...x,track:t.id,name:t.label,note:data.notes[x.turn]}))).sort((a,b)=>a.turn-b.turn);
const supportedMiss=questions.filter(x=>!x.ok&&x.support===true).length;
const line=(k,v)=>'<div class="metric"><span>'+esc(k)+'</span><strong>'+esc(v)+'</strong></div>';
function artwork(){
 let lines='';
 for(let i=0;i<39;i++){
   const y=337+i*3,up=i*6.5;
   lines+='<path d="M-30 '+y+' C240 '+(540-up)+' 350 '+(100+up)+' 550 '+(295+up*.36)+' S750 '+(390-up*.35)+' 890 '+(173+up)+'" fill="none" stroke="url(#tide)" stroke-width=".82" opacity="'+(.55-i/130)+'"/>';
 }
 let dust='';
 for(let i=0;i<95;i++){
   dust+='<circle cx="'+((i*617+135)%821)+'" cy="'+((i*1597+5)%432)+'" r="'+(.35+(i%4)*.27)+'" fill="#c6eaff" opacity="'+(.13+i%7*.06)+'"/>';
 }
 html('sea','<defs><linearGradient id="tide"><stop stop-color="#4be9cf"/><stop offset=".55" stop-color="#9ec2ff"/><stop offset="1" stop-color="#b898ff"/></linearGradient><radialGradient id="glow"><stop stop-color="#5dc1fd" stop-opacity=".40"/><stop offset="1" stop-color="#508cfc" stop-opacity="0"/></radialGradient></defs>'+dust+
 '<circle cx="515" cy="222" r="226" fill="url(#glow)"/><g transform="rotate(-24 541 223)" stroke="url(#tide)" fill="none"><ellipse cx="541" cy="223" rx="348" ry="120" opacity=".37"/><ellipse cx="541" cy="223" rx="313" ry="104" stroke-dasharray="2 6" opacity=".58"/><circle cx="541" cy="223" r="176" opacity=".38"/><circle cx="541" cy="223" r="165" opacity=".24"/><circle cx="365" cy="223" r="4" fill="#bcfff3"/></g>'+lines);
}
$('scheme').onclick=()=>{
 const daylight=document.documentElement.dataset.scheme!=='foam';
 document.documentElement.dataset.scheme=daylight?'foam':'deep';
 $('scheme').querySelector('span').textContent=daylight?'深色':'浅色';
};
artwork();
set('score',data.total.toFixed(2));
html('summary',[[data.replies,'/ '+data.turns+' 轮','S1 Luna 成功返回'],[data.hit,'/ '+data.probes+' 题','S1 回答与依据同时通过'],[data.evidence,'/ '+data.supported+' 题','S1 所需原话全部送达'],[data.decathlon3000?fmt(data.decathlon3000.totals.combinedStructuredQuestions):data.tracks[9].paper.guard.readAttempts,data.decathlon3000?'+ E2E':'次',data.decathlon3000?'v4.0 3,000 + S1 90 结构化总题':'论文作答时读取源文件']].map(([n,s,k])=>'<div><b>'+n+'</b><small>'+s+'</small><p>'+k+'</p></div>').join(''));
const meter=n=>'<span class="meter"><i style="width:'+n+'%"></i></span>';
const xy=(i,r)=>[210+Math.sin(Math.PI*i/5)*r,184-Math.cos(Math.PI*i/5)*r].map(n=>+n.toFixed(2));
const points=fn=>data.tracks.map((t,i)=>xy(i,fn(t)).join(',')).join(' ');
function radar(active){
 const rings=[1,2,3,4,5].map(x=>'<polygon points="'+points(()=>x*26)+'" stroke="var(--line)" fill="none"/>');
 const spokes=[],captions=[],dots=[];
 for(const [i,t]of data.tracks.entries()){
  const [x,y]=xy(i,130),[tx,ty]=xy(i,161),[dx,dy]=xy(i,1.3*t.score);
  spokes.push('<path d="M210 184L'+x+' '+y+'" stroke="var(--line)"/>');
  captions.push('<text data-i="'+t.id+'" class="'+(active===t.id?'sel':'')+'" x="'+tx+'" y="'+(ty+4)+'" text-anchor="middle">'+esc(t.label)+'</text>');
  dots.push('<circle data-i="'+t.id+'" cx="'+dx+'" cy="'+dy+'" r="'+(active===t.id?6:4)+'" stroke="var(--surface)" stroke-width="2" fill="var(--sea)"><title>'+esc(t.label)+' '+fmt(t.score)+'</title></circle>');
 }
 html('radar',rings.join('')+spokes.join('')+'<polygon class="zone" points="'+points(t=>1.3*t.score)+'"/>'+captions.join('')+dots.join(''));
}
html('bars',data.tracks.map(t=>'<button class="track" type="button" data-i="'+t.id+'" aria-pressed="false" aria-label="'+esc(t.label)+'，得分 '+fmt(t.score)+'，权重 '+t.weight+'%"><span class="seq">'+pad(t.id)+'</span><span class="label">'+esc(t.label)+'</span>'+meter(t.score)+'<span class="weight">'+t.weight+'%</span><strong>'+fmt(t.score)+'</strong></button>').join(''));
function selectTrack(id){
 const t=data.tracks[id-1];if(!t)return;
 document.querySelectorAll('button.track').forEach(item=>item.setAttribute('aria-pressed',Number(item.dataset.i)===id));
 radar(id);
 const isPaper=id===10;
 html('callout','<strong>'+esc(t.label)+' · '+t.completed+' / '+t.n+(isPaper?' 段完整找回':' 题通过')+'</strong><p>'+esc(t.subtitle)+'</p><p>总分贡献 '+fmt(t.contribution)+' 分'+(isPaper?'':'　回答命中 '+t.textHit+' 题　证据齐全 '+t.fullEvidence+'/'+t.evidenceCount)+'</p><a id="dive" href="'+(isPaper?'#paper':'#questions')+'">'+(isPaper?'核对论文重拼':'查看这一项的答卷')+' ↘</a>');
 if(!isPaper)$('dive').onclick=()=>filterTo(String(id));
}
function clicked(event){const id=Number(event.target.closest('[data-i]')?.dataset.i);if(id)selectTrack(id)}
$('radar').addEventListener('click',clicked);$('bars').addEventListener('click',clicked);selectTrack(9);
html('gain',line('原六条 + 近期对话',data.old+' / '+data.supported)+meter(data.old/data.supported*100)+'<div class="gain2">'+line('在原有基础上补查最多三条',data.evidence+' / '+data.supported)+meter(data.evidence/data.supported*100)+'</div><p>增加 '+(data.evidence-data.old)+' 道完整依据。只比较同一份请求里看得见的原话，没有用另一套上下文重跑模型。</p>');
set('funnel','在 '+data.evidence+' 道原话齐全的题里，有 '+supportedMiss+' 道没有命中回答条件。另有 '+(data.supported-data.evidence)+' 道所需原话没有全部送达，其中有的回答猜中了部分内容。');
$('track').insertAdjacentHTML('beforeend',data.tracks.slice(0,9).map(t=>'<option value="'+t.id+'">'+pad(t.id)+'　'+esc(t.label)+'</option>').join(''));
const labels=x=>x.length?x.map(i=>i?'#'+i:'背景账目').join('、'):'无';
function card(q){
 const turn=q.turn,note=q.note;
 const reasons=q.needed.length?'<ul>'+q.evidence.map(e=>'<li><span class="'+(e.seen?'':'absent')+'">#'+e.turn+' · '+(e.seen?'送达':'缺失')+'</span>'+esc(e.text)+'</li>').join('')+'</ul>':'<p>故事里没有交代这条信息，需明确表示未知。</p>';
 const ledger=q.visible.map(i=>'<li><span>#'+i+'</span>'+esc(data.conversation[i-1].query)+'</li>').join('');
 return '<details id="q-'+turn+'"><summary><span class="no">'+pad(turn,3)+'</span><span class="no">'+esc(q.name)+'</span><span class="question">'+esc(q.query)+'</span><span class="badge">'+(note?'<em>复核</em>':'')+'<span class="'+(q.ok?'':'bad')+'">'+esc(q.verdict)+'</span></span></summary><div class="audit"><div class="answer"><strong>第 '+q.session+' 个会话　·　Luna 原始回答</strong>'+esc(q.answer||'未返回正文')+'</div>'+
  (note?'<div class="review"><strong>'+esc(note[0])+'</strong>'+esc(note[1])+'</div>':'')+
  '<strong>本题所需原话</strong>'+reasons+'<p>基础检索　'+labels(q.base)+'<br>补查　'+labels(q.extra)+'<br>最近对话　'+labels(q.recent)+'</p><p>词组判定　'+q.threshold.map(a=>a.map(esc).join(' + ')).join('　或　')+'</p><details><summary>核对送达的剧情原话与本轮用量</summary><ul>'+ledger+'</ul><p>仅列本次 150 轮里的用户原话。干扰账目标为背景，最近对话还包含对应答复。</p><p>模型等待 '+fmt(q.latencyMs)+' ms　输入 '+fmt(q.input)+'　输出 '+fmt(q.output)+' tokens</p></details></div></details>';
}
let page=0;
const size=10;
function paint(){
 const needle=$('query').value.trim().toLowerCase(),verdict=$('verdict').value,t=$('track').value;
 const filtered=questions.filter(q=>(!t||String(q.track)===t)&&(!verdict||({ok:q.ok,bad:!q.ok,lack:q.support===false,answer:q.support===true&&!q.ok,review:Boolean(q.note)})[verdict])&&
 (!needle||(/^[0-9]+$/.test(needle)?Number(needle)===q.turn:[q.query,q.answer,...q.evidence.map(e=>e.text),...(q.note||[])].join(' ').toLowerCase().includes(needle))));
 const n=filtered.length,total=Math.ceil(n/size);
 page=Math.max(0,Math.min(page,total-1));
 set('found',n+' 题 · '+filtered.filter(q=>q.ok).length+' 通过 · '+filtered.filter(q=>q.note).length+' 复核');
 set('page',(total?page+1:0)+' / '+total);
 $('prev').disabled=page===0;$('next').disabled=page>=total-1;
 html('cases',filtered.slice(page*size,(page+1)*size).map(card).join('')||'<p class="empty">没有匹配的题目。可重置条件，或输入计分轮次。</p>');
}
function filterTo(track='',verdict='',needle=''){
 $('track').value=track;$('verdict').value=verdict;$('query').value=needle;page=0;paint();
}
$('miss').onclick=()=>filterTo('','answer');
$('case').onclick=()=>{filterTo('','','150');$('q-150').open=true};
$('reset').onclick=()=>filterTo();
for(const name of ['track','verdict','query'])$(name).addEventListener(name==='query'?'input':'change',()=>{page=0;paint()});
$('prev').onclick=()=>{page--;paint()};$('next').onclick=()=>{page++;paint()};paint();
const p=data.tracks[9].paper,c=p.results.counts,metrics=p.results.metrics;
html('paperScore','<b>'+fmt(data.tracks[9].score)+'</b><br>论文五维综合分');
html('paperRows',[
 [c.fullVerbatimPrimaryChunks+' / '+c.goldChunks,'完整原文片段'],
 [pct(metrics.orderKendallTau),'原文顺序一致性 · 归一化 τ'],
 [pct(metrics.charRougeL),'字符顺序重合度 · ROUGE-L'],
 [c.matchedNumbers+' / '+c.goldNumbers,'找回的数值'],
 [c.matchedFormulas+' / '+c.goldFormulas,'找回的公式'],
 [pct(metrics.ptrProvenancePrecision),'可核验的引用位置']
].map(([v,k])=>'<div><strong>'+esc(v)+'</strong><span>'+esc(k)+'</span></div>').join(''));
html('paperAudit','<p>权限拦截探针 '+p.guard.negativeControl+' 次，正式作答访问源文件 '+p.guard.readAttempts+' 次。检索 '+p.cost.retrievalSteps+' 次，按指针展开 '+p.cost.opened+' 次，注入约 '+fmt(p.cost.injectedTokens)+' tokens。原始 Kendall τ 为 '+metrics.orderKendallTauRaw+'，混入干扰段 '+c.contaminatedSections+'。</p><ol>'+p.emitted.map(e=>'<li>'+esc(e.ptr)+'　'+e.chars+' 字符<br><code>'+esc(e.sha256)+'</code></li>').join('')+'</ol>');
html('runtime',line('输入 / 输出 tokens',fmt(data.tokenIn)+' / '+fmt(data.tokenOut))+line('本地备料均值',fmt(data.retrievalAvg)+' ms')+line('本地备料 P95',fmt(data.retrievalP95)+' ms')+line('模型等待 P95',fmt(data.responseP95)+' ms')+line('有用量回执的轮数',data.usageRecords+' / '+data.turns));
const hashEntries=[['S1 剧情 SHA-256',data.source],['S1 答卷 SHA-256',data.recordHash],['T6 输入 SHA-256',p.inputsHash]];
if(data.decathlon3000)hashEntries.push(['v4.0 manifest SHA-256',data.decathlon3000.manifestSha256]);
html('hashes',hashEntries.map(([k,v])=>'<p>'+k+'<br>'+esc(v)+'</p>').join(''));

// Dual-Track 3,000 Explorer
if(data.decathlon3000){
 const d3=data.decathlon3000;
 $('corpus3000').hidden=false;
 const tot=d3.totals;
 html('d3000Stats',[
  [fmt(tot.v40CoreQuestions),'题','v4.0 Core（不含 Cat-5）'],
  [fmt(tot.v40LocomoCat5AdversarialSegregated),'题','LoCoMo Cat-5（严格隔离）'],
  [fmt(tot.s1NativeStructuredQuestions),'题','S1「回声湾」原生题库'],
  [fmt(tot.combinedStructuredQuestions),'+ E2E','0 丢失 · 0 重复结构化总计']
 ].map(([n,s,k])=>'<div><b>'+n+'</b><small>'+s+'</small><p>'+k+'</p></div>').join(''));

 const maxCore=Math.max(...d3.dimensions.map(x=>x.coreCombinedStructured));
 html('d3000Rows',d3.dimensions.map(d=>{
  const wCore=(d.v40CoreCount/maxCore*100).toFixed(2);
  const wS1=(d.s1NativeCount/maxCore*100).toFixed(2);
  const cat5Badge=d.v40Cat5SegregatedCount>0?'<span>+'+d.v40Cat5SegregatedCount+' Cat-5 隔离</span>':'';
  const rulesRows=d.rules.map(r=>'<tr><td><code>'+esc(r.ruleId)+'</code></td><td>'+esc(r.track)+'</td><td><code>'+esc(r.bucket)+'</code></td><td>'+esc(r.label)+'</td><td class="num">'+r.count+'</td></tr>').join('')+(d.wholePaperE2E?'<tr><td><code>T6_whole_paper_e2e</code></td><td>T6</td><td><code>e2e_separate</code></td><td>Whole-Paper 零回读重拼（36 主段 / 51 混排）</td><td class="num">1 篇</td></tr>':'');
  return '<details class="dim-row"><summary><span class="no">'+esc(d.code)+'</span><span class="label">'+esc(d.label)+'</span><span class="dim-bar"><i class="seg-core" style="width:'+wCore+'%"></i><i class="seg-s1" style="width:'+wS1+'%"></i></span><span class="dim-cat5">'+cat5Badge+'</span><span class="dim-counts">'+d.v40CoreCount+' <small>+'+(d.id===10?'E2E':d.s1NativeCount)+'</small></span></summary><div class="dim-detail"><p><strong>覆盖度审计：</strong>'+esc(d.coverageNote)+'</p><p><strong>样本 ID：</strong>'+d.sampleIds.map(id=>'<code>'+esc(id)+'</code>').join(' ')+(d.cat5SampleIds?'　·　<strong>Cat-5 隔离样本：</strong>'+d.cat5SampleIds.map(id=>'<code>'+esc(id)+'</code>').join(' '):'')+'</p><table class="rule-list"><thead><tr><th>规则 ID</th><th>赛道</th><th>归属桶</th><th>条件说明</th><th style="text-align:right">题数</th></tr></thead><tbody>'+rulesRows+'</tbody></table></div></details>';
 }).join(''));

 const evalBlock=d3.zeroLlmEval?.measuredZeroLlmTracks;
 if(evalBlock){
  const t3=evalBlock.T3_CN_CausalChain_208,t4=evalBlock.T4_Local_Governance_80,t6=evalBlock.T6_Paper_Reconstruct_54,st=evalBlock.T6_WholePaper_Stress_4Perm;
  let cards='';
  cards+='<div class="eval-card"><h3>T3 中文因果链（208Q）<span class="tag tag-live">零 LLM 实测</span></h3><p>纯机械状态抽取，按目标文档范围核对。</p><table class="eval-table"><thead><tr><th>方案</th><th style="text-align:right">证据召回</th><th style="text-align:right">机械准确率</th><th style="text-align:right">均值 Tokens</th></tr></thead><tbody><tr><td>BM25-Only</td><td class="num">'+pct(t3.bm25.evidenceRecall)+'</td><td class="num">'+pct(t3.bm25.mechanicalAccuracy)+'</td><td class="num">'+fmt(t3.bm25.avgInjectedTokens)+'</td></tr><tr><td><strong>AgentSoul ECHO</strong></td><td class="num"><strong>'+pct(t3.echo.evidenceRecall)+'</strong></td><td class="num"><strong>'+pct(t3.echo.mechanicalAccuracy)+'</strong></td><td class="num">'+fmt(t3.echo.avgInjectedTokens)+'</td></tr></tbody></table></div>';
  cards+='<div class="eval-card"><h3>T4 本地治理（Golden 80Q）<span class="tag tag-live">零 LLM 实测</span></h3><p>原协议按单路向量与混合检索对照。旧数据字段名 legacyBm25 曾误标，原始数值保留。</p><table class="eval-table"><thead><tr><th>方案</th><th style="text-align:right">R@5</th><th style="text-align:right">过期抑制</th><th style="text-align:right">否定 Top-1</th><th style="text-align:right">拒答召回</th></tr></thead><tbody><tr><td>单路向量</td><td class="num">'+pct((t4.legacyDense||t4.legacyBm25).RecallAt5)+'</td><td class="num">'+pct((t4.legacyDense||t4.legacyBm25).StaleFactSuppressionRate)+'</td><td class="num">'+pct((t4.legacyDense||t4.legacyBm25).NegationTop1Acc)+'</td><td class="num">'+pct((t4.legacyDense||t4.legacyBm25).abstentionRecall)+'</td></tr><tr><td><strong>ECHO Hybrid</strong></td><td class="num"><strong>'+pct(t4.echoHybrid.RecallAt5)+'</strong></td><td class="num"><strong>'+pct(t4.echoHybrid.StaleFactSuppressionRate)+'</strong></td><td class="num"><strong>'+pct(t4.echoHybrid.NegationTop1Acc)+'</strong></td><td class="num"><strong>'+pct(t4.echoHybrid.abstentionRecall)+'</strong></td></tr></tbody></table></div>';
  cards+='<div class="eval-card"><h3>T6 论文结构化（54Q · D1–D6）<span class="tag tag-live">零 LLM 实测</span></h3><p>沙盒记忆访问 + 确定性规则核对。</p><table class="eval-table"><thead><tr><th>方案</th><th style="text-align:right">综合通过率</th><th style="text-align:right">拒答召回</th><th style="text-align:right">拒答精确率</th></tr></thead><tbody><tr><td>BM25-Only</td><td class="num">'+pct(t6.bm25.overallPassRate)+'</td><td class="num">'+pct(t6.bm25.abstentionRecall)+'</td><td class="num">'+(t6.bm25.abstentionPrecision==null?'—':pct(t6.bm25.abstentionPrecision))+'</td></tr><tr><td><strong>AgentSoul ECHO</strong></td><td class="num"><strong>'+pct(t6.echo.overallPassRate)+'</strong></td><td class="num"><strong>'+pct(t6.echo.abstentionRecall)+'</strong></td><td class="num"><strong>'+pct(t6.echo.abstentionPrecision)+'</strong></td></tr></tbody></table></div>';
  if(st){
   cards+='<div class="eval-card"><h3>T6 Whole-Paper 4 排列抗扰复测<span class="tag tag-live">零读取 · '+st.totalSourceReadAttempts+' 次越权</span></h3><p>4 组固定排列 × 完整/遮挡来源标签 = 8 次权限隔离子进程运行。</p><table class="eval-table"><thead><tr><th>排列</th><th style="text-align:right">完整分</th><th style="text-align:right">遮挡段</th><th style="text-align:right">受扰找回</th><th style="text-align:right">受扰分</th></tr></thead><tbody>'+st.pairs.map(x=>'<tr><td><code>'+esc(x.permutation)+'</code></td><td class="num">'+fmt(x.fullScore)+'</td><td class="num">'+x.maskedPrimary+'</td><td class="num">'+x.maskedRecalled+'/'+x.goldChunks+'</td><td class="num">'+fmt(x.maskedScore)+'</td></tr>').join('')+'</tbody></table></div>';
  }
  cards+='<div class="eval-card eval-wide"><h3>未做全量零 LLM 重跑的题库（诚实标注 <code>catalog_distribution</code>）<span class="tag tag-ref">非虚构得分</span></h3><p>'+esc(d3.zeroLlmEval.catalogOnlyDistributions.disclosure)+'</p></div>';
  html('zeroLlmGrid','<div class="eval-grid">'+cards+'</div>');
 } else {
  html('zeroLlmGrid','<p class="empty">当前汇总文件尚未嵌入零 LLM 实测段，可运行 <code>node benchmarks/decathlon/eval-decathlon-3000.mjs --corpus &lt;CORPUS_ROOT&gt; --embed-summary</code> 生成。</p>');
 }

 const ref=d3.referenceReports||{};
 let rHtml='<div class="eval-grid">';
 if(ref.sharedBgeMainTrack){
  const m=ref.sharedBgeMainTrack;
  rHtml+='<div class="eval-card"><h3>Shared-BGE (512d) 主榜引用<span class="tag tag-ref">'+m.systemCount+' 系统参考</span></h3><p>'+esc(m.separationNote)+'</p><table class="eval-table"><thead><tr><th>轨道（子集注明）</th><th style="text-align:right">分母</th><th style="text-align:right">核心指标</th></tr></thead><tbody>'+
   '<tr><td>T1 LongMemEval</td><td class="num">'+m.tracks.T1_EN_LongMem.denominator+'</td><td class="num">R@5 '+pct(m.tracks.T1_EN_LongMem.recallAtK)+'</td></tr>'+
   '<tr><td>T2 LoCoMo Core</td><td class="num">'+m.tracks.T2_EN_MultiSession.coreDenominator+'</td><td class="num">R@5 '+pct(m.tracks.T2_EN_MultiSession.coreRecallAt5)+'</td></tr>'+
   '<tr><td>T2 LoCoMo Cat-5（隔离）</td><td class="num">'+m.tracks.T2_EN_MultiSession.cat5Denominator+'</td><td class="num">AbsR '+pct(m.tracks.T2_EN_MultiSession.cat5AbstentionRecall)+'</td></tr>'+
   '<tr><td>T3 Chain-208</td><td class="num">'+m.tracks.T3_CN_CausalChain_208.denominator+'</td><td class="num">EvR '+pct(m.tracks.T3_CN_CausalChain_208.evidenceRecall)+'</td></tr>'+
   '<tr><td>T4 Golden-80</td><td class="num">'+m.tracks.T4_Local_Governance_80.denominator+'</td><td class="num">R@5 '+pct(m.tracks.T4_Local_Governance_80.RecallAt5)+'</td></tr>'+
   '<tr><td>T5 BEAM 100K</td><td class="num">'+m.tracks.T5_EN_UltraLong_80.denominator+'</td><td class="num">R@8 '+pct(m.tracks.T5_EN_UltraLong_80.recallAtK)+'</td></tr>'+
   '<tr><td>T6 54Q / Whole-Paper</td><td class="num">54 / 36</td><td class="num">'+pct(m.tracks.T6_Paper_Reconstruct_54.overallPassRate)+' / '+fmt(m.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.compositeFiveDim*100)+'</td></tr>'+
   '</tbody></table></div>';
 }
 if(ref.elasticPublicSeparateTrack){
  const el=ref.elasticPublicSeparateTrack;
  rHtml+='<div class="eval-card"><h3>ECHO-Qwen3-Elastic-Public 专训轨<span class="tag tag-sep">独立分轨 · 禁混主榜</span></h3><p>'+esc(el.separationNote)+'</p><table class="eval-table"><thead><tr><th>维度</th><th style="text-align:right">T1 R@5</th><th style="text-align:right">T2 Core R@5</th><th style="text-align:right">T5 R@8</th><th style="text-align:right">E2E</th></tr></thead><tbody>'+
   el.configs.map(cfg=>'<tr><td><code>'+esc(cfg.dimension)+'d · '+esc(cfg.dtype)+'</code></td><td class="num">'+pct(cfg.T1_R5)+'</td><td class="num">'+pct(cfg.T2_CoreR5)+'</td><td class="num">'+pct(cfg.T5_R8)+'</td><td class="num">'+pct(cfg.E2E_Acc)+'</td></tr>').join('')+
   '</tbody></table></div>';
 }
 rHtml+='</div>';
 html('refTracksGrid',rHtml);

 document.querySelectorAll('.tabs [role=tab]').forEach(btn=>{
  btn.addEventListener('click',()=>{
   const target=btn.dataset.tab;
   document.querySelectorAll('.tabs [role=tab]').forEach(b=>b.setAttribute('aria-selected',String(b===btn)));
   document.querySelectorAll('.tab-panel').forEach(p=>{p.hidden=p.id!=='tab-'+target});
  });
 });
}

function save(name,txt,type){
 const url=URL.createObjectURL(new Blob([txt],{type:type+';charset=utf-8'}));
 const a=document.createElement('a');a.href=url;a.download='agentsoul-decathlon-dualtrack.'+name;
 document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),1000);
}
$('json').onclick=()=>save('json',JSON.stringify(data,null,2)+'\n','application/json');
function csv(v){
 const s=String(v??'');
 return '"'+(/^\s*[=+@-]/.test(s)?"'":'')+s.replaceAll('"','""')+'"';
}
$('csv').onclick=()=>save('csv','\uFEFF'+[
 ['轮次','会话','项目','提问','原答','判定','所需依据','已送达','缺失','词组通过','复核','补充说明'],
 ...questions.map(q=>[q.turn,q.session,q.name,q.query,q.answer,q.verdict,q.needed.join('|'),q.matched.join('|'),q.needed.filter(i=>!q.matched.includes(i)).join('|'),q.correct,...(q.note||['',''])])
].map(row=>row.map(csv).join(',')).join('\r\n')+'\r\n','text/csv');
})();
