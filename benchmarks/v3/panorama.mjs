import { fmt, signed, finite, axes, definitions, metrics, missing } from './standard.mjs';

const esc=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const num=(n,p=0)=>fmt(n,p,'');
const names={'echo-v401-flagship':'旗舰','echo-v401-fast':'极速','echo-v401-dsb-2050':'dSB','lingshu-flash-v401':'灵枢'};
const [flag,fast,dsb,ling]=Object.keys(names);
const board=(v,type,scope='live')=>v.boards.find(b=>b.type===type&&b.scope===scope);
const at=(b,id)=>b.rows.find(r=>r.ids.includes(id)).metrics;
const themes={
  porcelain:['#f0f4f8','#ffffff','#112841','#536b81','#d6e1eb','#2454cd','#007d71','#a84f12','#7652bb','#e9f0fe','#e6f5f1','#fdf0e4'],
  void:['#070e1a','#101d31','#f3f7ff','#abc1dc','#29405c','#90b3ff','#5ee6c8','#ffba7b','#c3a2ff','#1a315b','#113c40','#402d2b']
};
const palette=t=>{
  const [bg,panel,ink,muted,line,blue,teal,amber,violet,tint,sea,sand]=themes[t];
  return {bg,panel,ink,muted,line,blue,teal,amber,violet,tint,sea,sand};
};
const labels={live:'本批实测',history:'历史参考',paper:'历史转录 (2025)',paper_2025:'历史转录 (2025)',vendor_2026:'厂商自报 (2026)'};
export function panorama(v,theme){
  const P=palette(theme),{bg,panel,ink,muted,line,blue,teal,amber,violet,tint,sea,sand}=P;
  const colors={[flag]:blue,[fast]:teal,[ling]:violet,[dsb]:amber};
  const T=(x,y,s,size=16,color=ink,w=400,anchor='start',extra='')=>
    `<text x="${x}" y="${y}" text-anchor="${anchor}" font-size="${size}" font-weight="${w}" fill="${color}" ${extra}>${esc(s)}</text>`;
  const R=(x,y,w,h,c,r=0,stroke='none')=>`<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${c}" stroke="${stroke}"/>`;
  const L=(x,y,a,b,c=line,w=1,dash='')=>`<line x1="${x}" y1="${y}" x2="${a}" y2="${b}" stroke="${c}" stroke-width="${w}" stroke-dasharray="${dash||'none'}"/>`;
  const dot=(x,y,r,c,stroke=panel,width=2)=>`<circle cx="${x}" cy="${y}" r="${r}" fill="${c}" stroke="${stroke}" stroke-width="${width}"/>`;
  const group=(x,y,content)=>`<g transform="translate(${x} ${y})">${content}</g>`;
  const H=board(v,'hive'),A=board(v,'paired'),C=board(v,'core'),G=board(v,'golden'),W=board(v,'wave','history');
  function chart(b,x,k,subtitle,headers,cells,foot){
    const pts=b.points, xs=pts.map(r=>r.x),ys=pts.map(r=>r.y);
    const lo=Math.min(...xs),hi=Math.max(...xs),low=Math.min(...ys),high=Math.max(...ys);
    const pad=Math.max(.12,(high-low)*.2), floor=low-pad, ceil=high+pad;
    const X=n=>90+333*(n-lo)/(hi-lo||1),Y=n=>248-142*(n-floor)/(ceil-floor);
    const show=n=>b.type==='paired'?num(n,1):num(n,1)+'%';
    const title=definitions[b.track];
    let g=R(0,0,496,486,panel,20,line)+T(24,33,'0'+k+'    /    '+b.track,14,blue,700)+
      T(472,33,subtitle,14,muted,500,'end')+T(24,70,title[0],24,ink,700)+T(472,69,title[1]+(k===2?'  Δpp':''),15,muted,500,'end');
    for(const n of [floor,(floor+ceil)/2,ceil]){
      g+=L(78,Y(n),455,Y(n),line,1,'4 4')+T(69,Y(n)+5,show(n),13,muted,500,'end');
    }
    for(const n of [lo,(lo+hi)/2,hi])g+=T(X(n),271,num(n),13,muted,500,'middle');
    g+=L(78,248,455,248)+T(266,293,'←  '+(k===1?'平均注入字数':'平均输入 Token')+' 越少越好',13,muted,500,'middle');
    const path=b.frontier.map(p=>[X(p.x),Y(p.y)].join(',')).join(' ');
    if(b.frontier.length>1)g+=`<polyline points="${path}" fill="none" stroke="${blue}" stroke-width="2.6" stroke-linejoin="round"/>`;
    for(const p of pts){
      const x=X(p.x),y=Y(p.y), color=colors[p.id],on=b.frontier.some(f=>f.ids.includes(p.id));
      const left=x<260;
      g+=`<g data-id="${p.id}"><title>${names[p.id]} · ${num(p.x,1)} / ${show(p.y)}</title>`+
        dot(x,y,8,on?color:panel,on?panel:color,2.6)+T(x+(left?14:-14),y-10,names[p.id],14,color,700,left?'start':'end',`paint-order="stroke" stroke="${panel}" stroke-width="4"`)+'</g>';
    }
    g+=R(16,307,464,30,bg,7);
    const places=[28,198,335,464];
    headers.forEach((s,j)=>g+=T(places[j],327,s,13,muted,600,j?'end':'start'));
    b.rows.forEach((r,i)=>{
      const y=360+32*i;
      g+=T(28,y,'#'+r.rank+'  '+names[r.id],15,colors[r.id],700);
      cells(r.metrics).forEach((s,j)=>g+=T(places[j+1],y,s,16,j===0?colors[r.id]:ink,j===0?700:500,'end'));
    });
    return group(x,147,g+L(24,441,472,441)+T(24,468,foot,13,muted,500));
  }
  const first=at(H,flag),second=at(H,fast),lm=at(A,flag),lc=at(C,flag);
  let content=R(0,0,1600,1090,bg)+R(38,36,49,49,blue,13);
  for(let i=0;i<3;i++)content+=R(49+i*10,64-i*7,6,10+i*7,'#ffffff',3);
  content+=T(104,48,'AGENTSOUL     /     UNIFIED MEMORY BENCHMARK     3.0',14,blue,700,'start','letter-spacing="1.6"')+
    T(103,86,'记忆基准全景',33,ink,750)+T(339,84,'ECHO v4.0.1',25,muted,500)+
    T(39,120,'同批答卷与裁判  ·  '+H.ruler+'   /   T = 0      只在各自赛道内排名，名次按未舍入值计算。',16,muted)+
    T(1560,48,'数据截至  '+v.asOf+'     /     '+v.boards.length+' 批独立记录',15,muted,500,'end')+
    L(1038,88,1084,88,blue,2.6)+dot(1061,88,7,blue)+T(1097,94,'帕累托前沿',16,ink,600)+dot(1220,88,7,panel,violet)+
    T(1235,94,'被支配点',16,ink,600)+T(1560,94,'左上方兼顾少读与答对',16,muted,500,'end');
  content+=chart(H,38,1,'Hive  /  1,028',['档位','达成率','检索 1 / 3 (%)','字 / 题'],m=>[fmt(m.attainment),num(m.top1,2)+' / '+num(m.top3,2),num(m.chars,1)],
    '真章答对 '+(H.anchor.a+H.anchor.b)+' 题。极速在 552 组略超参照，含错章巧合。');
  content+=chart(A,552,2,'LongMemEval_S  /  500',['档位','净胜','有效 / 全量 (%)','省 Token'],m=>[signed(m.deltaPp),num(m.effective,1)+' / '+num(m.overall,1),fmt(m.saving,1)],
    '共同有效 '+lm.commonN+' 题，全文答对 '+lm.fullOk+' 题。502 上游失败单列，未归因。');
  content+=chart(C,1066,3,'LoCoMo-10  /  1,986',['档位','Core J','相对全文','省 Token'],m=>[fmt(m.j),fmt(m.relative,1),fmt(m.saving,1)],
    'Core 1,540 题，全文 '+fmt(lc.full)+'。dSB 为消融臂，未测对抗题。');

  // A gap has no marker and cannot close a polygon.
  const center=[212,221];
  function pos(i,v){const a=Math.PI*i/3-Math.PI/2;return [center[0]+v*Math.cos(a),center[1]+v*Math.sin(a)];}
  const poly=(points,color,opacity,w=1)=>`<polygon points="${points.map(p=>p.join(',')).join(' ')}" stroke="${color}" stroke-width="${w}" fill="${color}" fill-opacity="${opacity}"/>`;
  let radar=R(0,0,961,395,panel,20,line)+T(25,36,'六维能力',22,ink,700)+T(143,36,'同一配置  /  每轴 0–100',15,muted);
  for(const r of [24,48,72,96,120])radar+=poly(axes.map((_,i)=>pos(i,r)),line,0);
  const short=['中文','英文','抗骗','效率','本地','治理'];
  axes.forEach((a,i)=>{
    const [x,y]=pos(i,148);
    radar+=L(...center,...pos(i,120))+T(x,y+5,short[i],15,muted,600,'middle');
  });
  const series=[flag,fast,dsb].map(id=>v.radar.systems.find(s=>s.id===id));
  for(const s of series){
    const c=colors[s.id],pts=s.values.map((n,i)=>n===null?null:pos(i,n*1.2));
    radar+='<g data-radar="'+s.id+'">';
    if(s.coverage===6)radar+=poly(pts,c,.083,2.3);
    else pts.forEach((p,i)=>{const q=pts[(i+1)%6];if(p&&q)radar+=L(...p,...q,c,2.3,'5 3');});
    for(const p of pts)if(p)radar+=dot(...p,s.id===dsb?6.5:4.5,s.id===dsb?'none':c,s.id===dsb?c:panel,1.7);
    radar+='</g>';
  }
  radar+=T(409,86,'档位',14,muted,600);
  short.forEach((s,i)=>radar+=T(522+72*i,86,s,14,muted,600,'middle'));
  series.forEach((s,j)=>{
    const y=122+j*42;
    radar+=L(406,y-23,933,y-23)+dot(414,y-5,6,colors[s.id])+T(428,y,names[s.id],15,colors[s.id],700);
    s.values.forEach((n,i)=>radar+=T(522+72*i,y,num(n,1),15,n===null?muted:ink,500,'middle'));
  });
  radar+=R(404,241,530,122,tint,12)+T(422,269,'Cat-5  /  446 道对抗题单独计分',16,blue,700);
  for(const [i,id] of [flag,fast].entries()){
    const m=at(C,id);
    radar+=T(422,300+i*26,names[id]+'   正则 '+fmt(m.regex)+'    严判 '+fmt(m.strict)+'    正则假阳性 '+m.cat5.fp+' 例',15,ink);
  }
  radar+=T(422,350,'抗骗轴只用正则。缺轴标 N/A，断线不补分。',14,muted);
  content+=group(38,651,radar);
  const g=G.rows[0].metrics,w=W.rows[0].metrics;
  let gov=R(0,0,545,395,panel,20,line)+T(24,35,'04    /    Local-Governance',14,blue,700)+T(519,35,'真实 BGE  /  Golden 80',14,muted,500,'end')+
    T(24,73,'本地治理与拒答',23,ink,700)+T(519,71,'双档共享一次测量',14,muted,500,'end');
  for(const [i,[key,n,c,fill]] of [['前五召回',g.recall,teal,sea],['误弃权',g.falseAbstain,amber,sand],['负例拒答',g.negative,blue,tint]].entries()){
    const x=24+i*168;
    gov+=R(x,94,159,87,fill,12)+T(x+15,121,key,14,c,600)+T(x+15,158,fmt(n),26,c,750);
  }
  gov+=T(24,211,'二跳召回 '+fmt(g.groupRecall[3])+'    ·    旧事实压制 '+fmt(g.stale)+'    ·    否定命中 '+fmt(g.negation,0),15,ink,600)+
    T(24,240,'真实混合检索，未获生产认证。零云写为架构声明。',15,muted)+L(24,263,520,263)+
    T(24,295,'独立历史回放    /    v4.0.0',16,ink,700)+
    T(24,328,'换气前缀复用 '+fmt(w.prefix)+'    ·    逐字节回查 '+w.verified+'/'+w.roundTrips,16,ink)+
    T(24,360,w.feedback+' 轮污染写入 '+w.pollutions+' 次    ·    注入泄漏检出 '+w.detected+'/'+w.leaks,16,ink);
  content+=group(1017,651,gov)+T(40,1075,'前沿只连接同批实测点。自测 Token 按材料长度 ÷ 4 估算。全文、历史和缺测项不参与本批排位。',14,muted)+
    T(1558,1075,'AGENTSOUL   /   '+theme.toUpperCase()+'     •     V3.0',14,muted,600,'end');
  return `<svg xmlns="http://www.w3.org/2000/svg" role="img" viewBox="0 0 1600 1090" width="1600" height="1090" aria-labelledby="title desc" font-family="Microsoft YaHei, PingFang SC, Noto Sans CJK SC, sans-serif">
<title id="title">AgentSoul 统一记忆基准 v3.0</title><desc id="desc">四条赛道，三张同批前沿图及缺测感知六维雷达。详见 HTML 数据表。</desc>
${content}</svg>\n`;
}

function table(headers,rows){
  return '<div class="scroll"><table><thead><tr>'+headers.map(h=>'<th scope="col">'+esc(h)+'</th>').join('')+
    '</tr></thead><tbody>'+rows.map(cells=>'<tr>'+cells.map((v,i)=>{
      const tag=i?'td':'th scope="row"';
      return '<'+tag+(v==='N/A'?' class="na" title="'+missing+'"':'')+'>'+esc(v)+'</'+(i?'td':'th')+'>';
    }).join('')+'</tr>').join('')+'</tbody></table></div>';
}
function record(b){
  const a=b.anchor, rows=b.rows, score=r=>r.rank?'#'+r.rank:'参考';
  const grid=(cols,fn)=>table(['名次','配置',...cols],rows.map(r=>[score(r),r.name,...fn(r.metrics)]));
  const token=n=>finite(n)?n.toLocaleString('en-US'):'N/A';
  let body='',ref='';
  if(b.type==='hive'){
    body=grid(['主臂','真章达成率','检索 Top-1','检索 Top-3','平均字数','39 诱饵 Top-3'],m=>[m.arm,fmt(m.attainment),fmt(m.top1),fmt(m.top3),num(m.chars,1),fmt(m.spoof)]);
    body+=table(['配置','断言','主臂判断','同批真章','相对真章','另臂判断','检索 1 / 3','空材料','字数 主 / 另','P50 ms'],
      rows.flatMap(r=>[r.metrics.A,r.metrics.B].filter(Boolean).map(x=>[r.name,x.n,fmt(x.balanced),fmt(x.reference),fmt(x.attainment),fmt(x.alternate?.balanced),
        fmt(x.top1)+' / '+fmt(x.top3),num(x.empty),num(x.chars)+' / '+num(x.alternate?.chars),num(x.p50,2)])));
    ref='主臂固定取表列配置。另臂交换单章与三章，仅看同题变化。';
  }
  if(b.type==='decoyOnly')body=grid(['诱饵 Top-1','诱饵 Top-3','P50 ms'],m=>[fmt(m.top1),fmt(m.top3),num(m.p50,2)]);
  if(b.type==='paired'){
    body=grid(['有效','全量','有效题','上游 / 安全','共同答对','净胜全文','输入','省 Token','P50 ms'],m=>[
      fmt(m.effective,1),fmt(m.overall,1),m.ok+'/'+m.valid,num(m.upstream)+' / '+num(m.safety),m.commonOk+'/'+m.commonN,signed(m.deltaPp),token(m.tokens),fmt(m.saving,1),num(m.p50,2)]);
    const m=rows[0].metrics;
    ref='全文 '+token(a.tokens)+' Token，抽样 '+a.n+' 题。三方共同有效 '+m.commonN+' 题，全文答对 '+m.fullOk+' 题（'+fmt(m.full,1)+'），上游失败 '+a.upstream+' 次，确认安全拦截 '+a.safety+' 次。';
    body+=table(['全量分项','用户','跨会话','偏好','时间','更新','助手','不可答（有效）'],
      rows.map(r=>[r.name,...Object.values(r.metrics.byType).map(x=>fmt(x.overall,1)),fmt(r.metrics.abstention,1)]));
  }
  if(b.type==='overall'){
    body=grid(['原报 Overall','偏好','不可答','输入','省 Token','P50 ms','有效','共同 Δpp'],m=>[
      fmt(m.overall,1),fmt(m.pref,1),fmt(m.abstention,1),token(m.tokens),fmt(m.saving,1),num(m.p50,2),'N/A','N/A']);
    ref=!a?'缺同批全文，保留原报值。':a.n===101?'旧切片 '+fmt(rows[0].metrics.slice101,1)+'，全文 '+fmt(a.score,1)+'。缺共同有效题号，不折算净胜。':
      '原表全文 '+fmt(a.score,1)+'，'+a.n+' 题。原表差值 '+signed(rows[0].metrics.reportedDelta)+'，仅在原报告中解释。';
  }
  if(b.type==='core'){
    body=grid(['Core J','相对全文','输入','省 Token','正则','严判','假阳性','检索 P50 ms'],m=>[
      fmt(m.j),fmt(m.relative,1),token(m.tokens),fmt(m.saving,1),fmt(m.regex),fmt(m.strict),num(m.cat5?.fp),num(m.p50,2)]);
    ref=a?'本批全文 '+token(a.tokens)+' Token，Core J '+fmt(rows[0].metrics.full)+'。':'缺同批全文，对照比例不可计算。';
  }
  if(b.type==='golden')body=grid(['前五召回','误弃权','负例拒答','陈旧压制','否定','二跳','MRR@10','P95 ms'],m=>[
    fmt(m.recall),fmt(m.falseAbstain),fmt(m.negative),fmt(m.stale),fmt(m.negation),fmt(m.groupRecall[3]),fmt(m.mrr),num(m.p95,3)]);
  if(b.type==='legacy')body=grid(['历史原报值'],m=>[fmt(m.reported,1)]);
  if(b.type==='wave')body=grid(['轮数','请求','前缀复用','回查','隐式写回','泄漏检出'],m=>[m.turns,m.requests,fmt(m.prefix),m.verified+'/'+m.roundTrips,m.pollutions+'/'+m.feedback,m.detected+'/'+m.leaks]);
  if(b.type==='extended')body=grid(['BEAM 1M','BEAM 10M','BEAM 100K','BEAM 500K','PersonaMem-32K','LifeBench-EN','SDE-Bench','1M tok','10M tok'],m=>[
    fmt(m.beam1m,1),fmt(m.beam10m,1),fmt(m.beam100k,1),fmt(m.beam500k,1),fmt(m.personaMem32k,1),fmt(m.lifeBenchEn,1),fmt(m.sdeBench,1),token(m.beam1mTokens),token(m.beam10mTokens)]);
  return `<details ${b.scope==='live'?'open':''}><summary><b>${labels[b.scope]}</b> ${esc(b.ruler)}　<span>${esc(b.id)} · ${rows.length} 组</span></summary>
    <p>${esc(b.protocol)}　${esc(ref)}</p>${body}<ul>${b.notes.map(n=>'<li>'+esc(n)+'</li>').join('')}</ul>
    <small>依据　${esc(b.sources.join(' · '))}</small></details>`;
}
export function html(v,theme,svg){
  const p=palette(theme), trackNames=Object.keys(definitions);
  return `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">
<title>记忆基准全景 · AgentSoul v3.0 · ${theme==='void'?'深空':'瓷白'}</title>
<style>
*{box-sizing:border-box}body{margin:0;background:${p.bg};color:${p.ink};font:16px/1.7 "Microsoft YaHei","PingFang SC",system-ui,sans-serif}
main{max-width:1600px;margin:auto}svg{display:block;width:100%;height:auto}article{padding:1rem clamp(16px,2.4vw,40px) 5rem}
h1{margin:.2em 0}h2{margin:2em 0 .2em}span,p,li,small,.na{color:${p.muted}}small{overflow-wrap:anywhere}
details{background:${p.panel};border:1px solid ${p.line};border-radius:14px;padding:1rem 1.25rem;margin:.75rem 0}
summary{cursor:pointer;font-weight:650}summary span{font-size:14px;font-weight:400}b,a{color:${p.blue}}b{margin-right:1em}
.scroll{overflow:auto;margin:1rem 0}table{border-collapse:collapse;font-variant-numeric:tabular-nums;width:100%;font-size:14px}
td,th{padding:.7em .9em;white-space:nowrap;text-align:right;border-bottom:1px solid ${p.line}}thead th{background:${p.bg};color:${p.muted}}
tr>:first-child,tr>:nth-child(2){text-align:left}tbody tr:hover{background:${p.tint}}nav{display:flex;gap:.65rem;flex-wrap:wrap}
a{background:${p.panel};border-radius:9px;border:1px solid ${p.line};padding:.35rem .75rem;text-decoration:none}a:hover{border-color:currentColor}
@media(max-width:800px){.hero{overflow:auto}.hero svg{min-width:1120px}summary span{display:block}body{font-size:15px}}
@page{size:landscape;margin:5mm}@media print{article{display:none}svg{width:100%;max-height:97vh}body{print-color-adjust:exact}}
</style></head><body><main id="top"><div class="hero">${svg}</div><article>
<h1>查阅批次与依据</h1><p>${esc(v.boards[0].rankPolicy)} 每张表单独比较，展开查看原始分母和适用范围。${missing}</p>
<nav>${trackNames.map(t=>' <a href="#'+t+'">'+definitions[t][0]+'</a>').join('')}<a href="#glossary">读懂指标</a><a href="#coverage">六维覆盖</a></nav>
${trackNames.map(t=>`<section id="${t}"><h2>${definitions[t][0]} <span> / ${t}</span></h2><p>${definitions[t][2]}</p>${v.boards.filter(b=>b.track===t).map(record).join('')}</section>`).join('')}
<h2 id="coverage">六维覆盖</h2><p>每行描述一个配置。空缺、架构声明和实测值各自保留，不算总分。全文锚只作对照。</p>
${table(['配置','轴数',...axes.map(a=>a[1])],v.radar.systems.filter(r=>v.systems.find(s=>s.id===r.id).role!=='anchor').map(r=>[v.systems.find(s=>s.id===r.id).name,r.coverage+'/6',...r.values.map(x=>num(x,1))]))}
<h2 id="glossary">读懂指标</h2>${[...axes.map(a=>a.slice(1)),...Object.values(metrics)].map(([name,def,plain])=>`<details><summary>${name}　<span>${plain}</span></summary>${def}</details>`).join('')}
<a href="#top">回到全景</a></article></main></body></html>\n`;
}
