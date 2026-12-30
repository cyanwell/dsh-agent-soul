// This is a view of the bound Core. All results are drawn using text nodes.
import {control} from './ui-components.js';
export function mountMemoryHub({apiGet,apiPost,switchTab,tab}){
  const root='/api/echo/workspace';
  const $=id=>document.getElementById(id);
  const el=(kind,content,cls)=>{
    const node=document.createElement(kind);
    if(content!=null)node.textContent=String(content);
    if(cls)node.className=cls;
    return node;
  };
  const fmt=n=>typeof n==='number'&&Number.isFinite(n)?n.toLocaleString('zh-CN'):'—';
  const tabButtons=[...document.querySelectorAll('#echoTabs [data-tab]')];
  const nav=$('echo-flow');
  let data=null,loadId=0;
  function box(host,items){
    const grid=el('div',null,'eh-grid');
    for(const [label,value] of items){
      const tile=el('div');
      tile.append(el('span',label),el('b',value??'—'));
      grid.append(tile);
    }
    host.append(grid);
  }
  function summary(){
    const host=$('eh-delivery-report');host.replaceChildren();
    if(!data){host.append(el('p','本机概览不可用，暂时无法报告读数。'));return;}
    const {workspace:w,process:k,latest,ports}=data;
    host.append(el('h3','本工作区 · OneChat'));
    box(host,[['话题',fmt(w.topics)],['运行中',fmt(w.active)],['等你答复',fmt(w.waiting)],['待验收',fmt(w.pendingReview)]]);
    host.append(el('p','近 '+fmt(w.window)+' 次任务共选用 '+fmt(w.admitted)+' 条引文，预计占用 '+fmt(w.contextTokens)+
      ' tokens。验收 '+fmt(w.reviewed)+' 次，因来源或历史变化而暂停 '+fmt(w.rejected)+' 次。'));
    host.append(el('h3','当前内核进程 · ECHO'));
    box(host,[['召回请求',fmt(k.totalRecalls)],['保留候选',fmt(k.acceptedEchoItems)],
      ['未直接推送',fmt(k.cragAbstain)],['过滤自回声',fmt(k.selfEchoFiltered)],
      ['暂存回填',fmt(k.stagedColdPageIns)],['已提交回填',fmt(k.committedColdPageIns)],
      ['已撤销回填',fmt(k.revokedColdPageIns)],['拒绝回填',fmt(k.rejectedColdPageIns)]]);
    host.append(el('p','最近一次返回 '+fmt(latest.returnedCount)+' 条。耗时 '+fmt(latest.elapsedMs)+
      ' ms。横线表示无读数。会话统计与进程统计的时间范围不同。'));
    const names={source:'来源',ledger:'墨',graph:'关系图',dispatcher:'图脉冲',retrieval:'召回',context:'会话调度',
      verification:'送达复核',pulseReview:'约定复核',handoff:'换气交接',onechat:'OneChat'};
    const list=el('div',null,'eh-ports');
    for(const [id,label] of Object.entries(names)){
      const tag=el('span',label+(ports[id]?' · 已接入':' · 未接入'));
      tag.dataset.ok=String(!!ports[id]);list.append(tag);
    }
    host.append(list,el('small','已接入表示当前进程提供此接口，实际效果请在观测台核对。'));
  }
  function show(target){
    if(!data)return;
    const layer=data.layers.find(group=>group.tabs.includes(target));
    if(!layer)return;
    document.body.dataset.echoStage=layer.id;
    for(const b of nav.children)b.setAttribute('aria-pressed',String(b.dataset.step===layer.id));
    $('echo-why').textContent=layer.about;
    for(const b of tabButtons)b.hidden=!layer.tabs.includes(b.dataset.tab);
    if(target==='delivery')summary();
    if(target==='inheritance'&&!$('eh-question').value)$('eh-question').value=$('echoSearchInput').value.slice(0,768);
  }
  async function refresh(){
    const seq=++loadId;
    const res=await apiGet(root,{timeoutMs:8000});
    if(loadId!==seq)return;
    if(!res.ok||!res.layers?.length){
      data=null;delete document.body.dataset.echoStage;nav.replaceChildren();
      for(const b of tabButtons)b.hidden=false;
      $('echo-why').textContent='本机调度概览暂不可用，仍可通过原有标签查看各功能。';
      summary();return;
    }
    data=res;nav.replaceChildren();
    res.layers.forEach((group,n)=>{
      const b=control('navigation',{label:group.name});b.dataset.step=group.id;
      b.append(el('span',String(n+1).padStart(2,'0')),el('b',group.name));
      b.title=group.about;
      b.onclick=()=>switchTab(group.tabs[0]);nav.append(b);
    });
    show(tab());summary();
  }
  $('echo-overview-refresh').onclick=refresh;
  for(const b of document.querySelectorAll('[data-eh-jump]'))b.onclick=()=>switchTab(b.dataset.ehJump);
  $('eh-gap').onclick=$('eh-positive').onclick=e=>{
    $('eh-question').value='为什么把会议改到周五？';
    $('eh-source').value=e.currentTarget.id==='eh-gap'?'会议改到了周五。':'因为周四的场地临时维修，所以会议改到了周五。';
    $('eh-inspect').click();
  };
  let inspectId=0;
  const evidence=$('eh-evidence-report');
  for(const k of ['eh-question','eh-source'])$(k).oninput=()=>{inspectId++;evidence.replaceChildren();};
  $('eh-inspect').onclick=async()=>{
    const seq=++inspectId;
    const query=$('eh-question').value,passage=$('eh-source').value;
    if(!query.trim()||!passage.trim()){evidence.textContent='请填写问题与候选原话。';return;}
    evidence.textContent='正在比较…';
    const result=await apiPost(root,{action:'inspect',query,passage});
    if(seq!==inspectId)return;
    if(!result.ok){evidence.textContent='未能检查，请核对长度与本机服务。';return;}
    const r=result.report;
    evidence.replaceChildren();
    box(evidence,[['线索覆盖分',fmt(r.effectiveScore)],['估算 tokens',fmt(r.estimatedTokens)],
      ['冲突信号',r.contradiction?'需核对':'未检出'],['更正信号',r.correction?'有':'未检出']]);
    const note=r.suggestion==='compare'?'找到相互冲突的表述，请回查来源和更正顺序。':
      r.suggestion==='reopen'?'现有原话可能缺少回答所需的条件，请补充原文。':'暂未检出结构缺口，仍需人工核对依据。';
    evidence.append(el('p',note+' 覆盖分用于比较线索接近程度，不能当作正确概率。','as-ui-notice'));
  };
  const lab=$('eh-quality-report');let trialId=0;
  $('eh-pairs').oninput=()=>{trialId++;lab.replaceChildren();};
  $('eh-sample').onclick=()=>{
    $('eh-pairs').value='a01,时间,0.72,0.79\na02,关系,0.81,0.79\na03,时间,0.65,0.76\na04,更正,0.90,0.92';
    $('eh-compare').click();
  };
  $('eh-compare').onclick=async()=>{
    const seq=++trialId;
    const pairs=$('eh-pairs').value.trim().split(/\r?\n/).filter(s=>s.trim()).map(s=>{
      const [cluster,domain,a,b,...extra]=s.split(/[,，]/).map(x=>x.trim());
      return !a||!b||extra.length?null:{cluster,domain,before:Number(a),after:Number(b)};
    });
    if(!pairs.length||pairs.some(row=>!row)){lab.textContent='每行需要四项，请核对格式。';return;}
    const result=await apiPost(root,{action:'compare',pairs});
    if(seq!==trialId)return;
    if(!result.ok){lab.textContent='请核对样本编号是否重复、得分是否在 0 至 1 之间，最多 512 组。';return;}
    const r=result.report;
    lab.replaceChildren();
    box(lab,[['样本组',fmt(r.count)],['平均变化',fmt(r.meanDelta)],['联合下界',fmt(r.confidenceFloor)],['退化超限领域',fmt(r.regressions)]]);
    lab.append(el('p',(r.regressions?'至少一个领域出现明显退化。':'')+
      (r.statisticalReasons.length?'当前样本没有通过统计门槛。':'当前样本通过统计检查，仍待独立验证。')+
      ' 联合下界表示按当前方法保守估计的改善幅度。未写入参数。','as-ui-notice'));
  };
  const blocks=$('eh-blocks'), trial=$('eh-trial-result');
  let studyId=0;
  const headings=['新任务与旧题','主动对照','共同起点','向下一代迁移'];
  const keys=['S','h','D_F','D_T','I','A','J','J_plus','A_K'];
  blocks.oninput=()=>{studyId++;trial.replaceChildren();};
  $('eh-demo-trial').onclick=()=>{
    // Product improves against two controls, yet an identical starting point
    // gives no advantage. It would be wrong to claim a better editor here.
    blocks.value=Array.from({length:120},(_,i)=>'demo-'+(i+1)+',0.25,0,0.25,0.25,-0.05,-0.05,0.25,0.25,0.25').join('\n');
    $('eh-inspect-trial').click();
  };
  $('eh-inspect-trial').onclick=async()=>{
    const seq=++studyId;
    const rows=blocks.value.trim().split(/\r?\n/).filter(s=>s.trim()).map(line=>{
      const [cluster,...values]=line.split(/[,，]/).map(s=>s.trim());
      if(values.length===1&&values[0]==='缺测')return {cluster,infra_missing:true};
      if(![2,4,6,9].includes(values.length)||values.some(s=>!/^[-+]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(s)))return null;
      return {cluster,...Object.fromEntries(values.map((s,i)=>[keys[i],Number(s)]))};
    });
    trial.replaceChildren();
    if(!rows.length||rows.includes(null)){trial.textContent='请填完整的一组或多组数据。选填的各组对照也需要成对提供。';return;}
    const ids=new Set(rows.map(row=>row.cluster.normalize('NFKC').trim().toLowerCase()));
    if(ids.size!==rows.length||ids.has('')||rows.some(row=>row.cluster.length>72)){
      trial.textContent='每个样本组的编号必须唯一，不能为空，长度最多 72 个字符。';
      return;
    }
    if(rows.some(row=>keys.some(key=>key in row&&
      (!Number.isFinite(row[key])||Math.abs(row[key])>1||(key==='h'&&row.h<0))))){
      trial.textContent='旧题损失应在 0 到 1 之间，其他差值应在 −1 到 1 之间。';return;
    }
    const response=await apiPost(root,{action:'study',blocks:rows});
    if(seq!==studyId)return;
    if(!response.ok){trial.textContent='核对组编号、数据范围和长度。旧题损失应在 0 到 1 之间，其余差值应在 −1 到 1 之间。';return;}
    const r=response.report;
    const label=g=>g.state==='blocked'?'未继续':g.state==='missing'?'缺对照':g.passed?'通过':'未通过';
    box(trial,r.gates.map((g,i)=>[g.id+' · '+headings[i],label(g)]));
    const first=r.gates.findIndex(g=>!g.passed);
    const notices=[
      '先检查新任务的改善是否足够、旧题是否丢分，样本量也会影响判断。',
      '还不能确认这项改动比另外两套对照做得更好。',
      '从相同起点重新比较，还不能证明改进方法本身更有效。',
      '还不能确认下一代也能保留这项收益。',
    ];
    trial.append(el('p',r.count+' 个样本组，其中缺测 '+r.missing+' 组。'+(notices[first]||
      '四项条件均达到统计阈值。')+' 手填数据仅供复核，没有更新任何长期权重。','as-ui-notice'));
    for(const g of r.gates)if(g.state==='measured'){
      const row=el('small',g.id+'　'+Object.entries(g.metrics).map(([k,x])=>{
        const stat=x.e>1e5?x.e.toExponential(2):fmt(x.e);
        return (k==='h'?'−h':k)+'  '+stat+(x.passed?' ✓':'');
      }).join('　·　'));
      trial.append(row);
    }
    trial.append(el('p','上面各数是检验统计量 e，达到 20 表示该项通过。须按顺序逐项成立。重复对话、泄漏和自评会破坏依据。'));
  };
  $('eh-workflow').ontoggle=async()=>{
    const host=$('eh-steps');
    if(!$('eh-workflow').open||host.dataset.loaded)return;
    const result=await apiGet(root+'?workflow=1');
    if(!result.ok){host.textContent='流程暂不可用。';return;}
    host.dataset.loaded='true';
    host.replaceChildren(el('p',result.version+' · '+result.steps.length+' 个节点 · '+result.roles.length+
      ' 项分工。以下为规划参考，只有当前启用的本机能力可以执行任务。'));
    const tags={matched:'描述一致',absent:'未登记',different:'版本不一致',incomplete:'依赖未齐',unverified:'未核实'};
    const project=result.project;
    const status=new Map((project?.entries||[]).map(x=>[x.id,x.needsConfiguration?'待配置':tags[x.state]]));
    host.append(el('p',project?.state==='catalog'?
      '当前工作区有 '+project.matched+' 项模块描述与依赖相符。运行效果仍需分别验证。':
      project?.state==='unavailable'?'工作区模块信息暂不可读，以下仅展示规范。':'当前工作区未配置母版清单，以下是可选模块。'));
    for(const m of result.modules){
      const row=el('p');
      row.append(el('b',m.id+'  '),document.createTextNode(m.summary+(m.requires.length?'　依赖 '+m.requires.join('、'):'')+
        (status.has(m.id)?'　· '+status.get(m.id):'')));
      host.append(row);
    }
  };
  const build=$('eh-version');
  if(build)build.textContent=window.__SOUL_VERSION?'AGS  /  '+window.__SOUL_VERSION:'AgentSoul';
  refresh();
  return {show,refresh};
}
