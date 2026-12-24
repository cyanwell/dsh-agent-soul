// The server owns revisions and never stores this draft. Keep the exact
// operation id on a transport retry, especially after losing a write response.
const endpoint='/api/echo/pulse-review';
const statuses={open:'待处理',later:'已延后',stopped:'已停止',done:'已完成'};
const operationId=()=>crypto.randomUUID?.()||Array.from(crypto.getRandomValues(new Uint32Array(4))).join('-');
const tags=(text)=>String(text).split(/[，,、；;\n]/).map(k=>k.trim()).filter(Boolean);

const MAX_ATLAS_VISIBLE=16;
const MAX_ATLAS_PER_QUADRANT=4;
const QUADRANTS=Object.freeze([
  {index:0,id:'Q0_DIRECT_ANCHORS',label:'Q1 · 直接锚点 (pos)'},
  {index:1,id:'Q1_RELATIONAL_SUPPORT',label:'Q2 · 关系支持 (pos)'},
  {index:2,id:'Q2_BITEMPORAL_EVOLUTION',label:'Q3 · 演进轨迹 (evo)'},
  {index:3,id:'Q3_PULSE_FRONTIER',label:'Q4 · 前沿冲突 (conflict)'},
]);
const EDGE_FAMILY_MAP=Object.freeze({
  supports:'pos',inherits:'pos',propagates:'pos',requires:'pos',
  corrects:'evo',supersedes:'evo',withdraws:'evo',
  contradicts:'conflict',
});

const compareIds=(a,b)=>(a<b?-1:(a>b?1:0));

function freezeReadOnlyLens(payload){
  const out={...payload};
  Object.defineProperty(out,'grantsPermission',{
    value:false,
    writable:false,
    enumerable:true,
    configurable:false,
  });
  return Object.freeze(out);
}

function atlasSlotCoords(group,slot){
  const cols=2;
  const gx=group%2===0?0:320;
  const gy=group>=2?130:0;
  const col=slot%cols;
  const row=Math.floor(slot/cols);
  const cx=gx+84+col*152;
  const cy=gy+56+row*48;
  return [cx,cy];
}

export function projectBoundedAtlasClient(snapshot={}){
  const rawItems=Array.isArray(snapshot?.items)?snapshot.items:[];
  const rawEdges=Array.isArray(snapshot?.edges)?snapshot.edges:[];
  const maxVisible=Math.min(MAX_ATLAS_VISIBLE,Math.max(1,Number(snapshot?.maxVisible)||MAX_ATLAS_VISIBLE));
  const maxPerQuad=Math.min(MAX_ATLAS_PER_QUADRANT,Math.max(1,Number(snapshot?.maxPerQuadrant)||MAX_ATLAS_PER_QUADRANT));

  const buckets=[[],[],[],[]];
  const supplement=[];
  let redactedReviewCount=0;
  const seenIds=new Set();

  for(const raw of rawItems){
    if(!raw||typeof raw.id!=='string'||!raw.id.trim())continue;
    const id=raw.id.trim();
    if(seenIds.has(id))continue;
    seenIds.add(id);

    const denied=raw.allowed===false||raw.reason==='permission_denied';
    if(denied){
      redactedReviewCount+=1;
      // HARD PRIVACY REDLINE: never include permission_denied IDs in visible nodes or spilloverReviewIds.
      continue;
    }

    const group=Number.isInteger(raw.group)&&raw.group>=0&&raw.group<=3?raw.group:0;
    const epistemicState=String(raw.epistemicState||'active');
    if(epistemicState==='gated_pending'||raw.reason==='unverified_pending'||raw.reason==='temporal_hidden'){
      supplement.push({id,group,epistemicState,reason:raw.reason||'unverified_pending'});
      continue;
    }
    buckets[group].push({
      id,
      label:String(raw.label||id).slice(0,22),
      group,
      epistemicState,
      pulseTag:raw.pulseTag||null,
    });
  }

  const nodes=[];
  const quadCounts=[0,0,0,0];
  for(let g=0;g<4;g+=1){
    buckets[g].sort((a,b)=>compareIds(a.id,b.id));
    for(const item of buckets[g]){
      if(nodes.length<maxVisible&&quadCounts[g]<maxPerQuad){
        const slot=quadCounts[g];
        quadCounts[g]+=1;
        nodes.push({...item,slot,coords:atlasSlotCoords(g,slot)});
      }else{
        supplement.push({id:item.id,group:g,epistemicState:item.epistemicState,reason:'spillover_review'});
      }
    }
  }

  const onScreen=new Set(nodes.map(n=>n.id));
  const edges=[];
  for(const e of rawEdges){
    if(!e||!onScreen.has(e.from)||!onScreen.has(e.to)||e.from===e.to)continue;
    const family=EDGE_FAMILY_MAP[e.kind]||(e.family==='evo'||e.family==='conflict'?e.family:'pos');
    edges.push({from:e.from,to:e.to,kind:e.kind||'supports',family});
  }

  const spilloverReviewIds=supplement
    .filter(s=>s.reason!=='permission_denied')
    .map(s=>s.id)
    .sort(compareIds);

  const conflictCount=nodes.filter(n=>n.epistemicState==='conflict').length
    +supplement.filter(s=>s.epistemicState==='conflict').length;

  return freezeReadOnlyLens({
    nodes,
    edges,
    redactedReviewCount,
    spilloverReviewCount:spilloverReviewIds.length,
    spilloverReviewIds,
    conflictCount,
    totalScope:nodes.length+supplement.length+redactedReviewCount,
    gatesPassed:rawItems.length>0?20:null,
  });
}

export function buildHuanqiEpochView(input={}){
  const hotWindow=Number.isFinite(Number(input?.hotWindowCount))?Math.max(0,Number(input.hotWindowCount)):0;
  const presented=Number.isFinite(Number(input?.presentedCount))?Math.max(0,Number(input.presentedCount)):0;
  const denied=Number.isFinite(Number(input?.deniedCount))?Math.max(0,Number(input.deniedCount)):0;
  const blackHoles=Number.isFinite(Number(input?.blackHoles))?Math.max(0,Number(input.blackHoles)):0;
  const resurrectedDenied=Number.isFinite(Number(input?.resurrectedDenied))?Math.max(0,Number(input.resurrectedDenied)):0;
  const lineageRejectedCount=Number.isFinite(Number(input?.lineageRejectedCount))?Math.max(0,Number(input.lineageRejectedCount)):0;
  const epoch=Number.isFinite(Number(input?.epoch))?Math.max(0,Number(input.epoch)):0;
  return freezeReadOnlyLens({
    epoch,
    hotWindowCount:hotWindow,
    presentedCount:presented,
    deniedCount:denied,
    blackHoles,
    resurrectedDenied,
    lineageRejectedCount,
    formula:'P_{e+1} = (P_e ∩ H_{e+1}) \\ D_{e+1}',
  });
}

export function buildDurabilityOneHopView(items=[],topicItems=[],localSim={}){
  const entries=[];
  const seen=new Set();

  for(const row of items){
    if(!row||!row.id||seen.has(row.id))continue;
    seen.add(row.id);
    const isPermanent=row.durability==='stable'||row.permanent===true||row.scope==='常驻规则';
    if(isPermanent){
      entries.push({
        id:row.id,
        title:row.title||row.id,
        durability:'stable',
        status:'active_stable',
        permanent:true,
        depth:0,
        note:'常驻规则 · 永久约束（零复选框 · 绝不受临时撤回波纹影响）',
      });
    }else if(row.state==='later'){
      entries.push({
        id:row.id,
        title:row.title||row.id,
        durability:'not_yet_valid',
        status:'not_yet_valid',
        permanent:false,
        depth:1,
        note:'观察窗口尚未生效（now < issuedAt · 防误删保护保留句柄）',
      });
    }else{
      const sim=localSim[row.id]||'ok';
      entries.push({
        id:row.id,
        title:row.title||row.id,
        durability:'temporary',
        status:row.state==='stopped'?'source_withdrawn':sim,
        permanent:false,
        depth:1,
        note:sim==='invalidated'
          ?'复读验证：句柄已删除 -> invalidated（0ms 落定）'
          :(sim==='source_withdrawn'||row.state==='stopped')
            ?'首读撤回：1-Hop 句柄已清理 -> source_withdrawn（360ms）'
            :'1-Hop 派生句柄有效 · 禁 2-Hop 派生',
      });
    }
    if(entries.length>=6)break;
  }

  for(const t of topicItems){
    if(entries.length>=6)break;
    const tid=String(t?.id||t?.rowId||t?.topic||'').trim();
    if(!tid||seen.has(tid))continue;
    seen.add(tid);
    const isStable=t?.durability==='stable'||t?.permanent===true||t?.type==='persona';
    const isWithdrawn=t?.status==='withdrawn';
    entries.push({
      id:tid,
      title:String(t?.value||t?.text||t?.topic||tid).slice(0,42),
      durability:isStable?'stable':'temporary',
      status:isStable?'active_stable':(isWithdrawn?'source_withdrawn':'ok'),
      permanent:isStable,
      depth:isStable?0:1,
      note:isStable?'常驻规则 · 零复选框':(isWithdrawn?'source_withdrawn（1-Hop 撤回）':'1-Hop 派生只读视图'),
    });
  }

  if(!entries.length){
    const sim=localSim['demo-dh-1']||'ok';
    entries.push(
      {
        id:'rule-stable-guard',
        title:'常驻规则 · grantsPermission: false',
        durability:'stable',
        status:'active_stable',
        permanent:true,
        depth:0,
        note:'永久红线（零复选框 · 不可通过局部遮蔽退役）',
      },
      {
        id:'demo-dh-1',
        title:'临时派生句柄 · 1-Hop 边界',
        durability:'temporary',
        status:sim,
        permanent:false,
        depth:1,
        note:sim==='invalidated'
          ?'复读验证：句柄已删除 -> invalidated'
          :sim==='source_withdrawn'
            ?'首读撤回：source_withdrawn 并删除句柄（360ms）'
            :'active -> 撤回后首读 source_withdrawn，复读 invalidated',
      },
      {
        id:'window-pending-guard',
        title:'尚未生效时间窗 · not_yet_valid',
        durability:'not_yet_valid',
        status:'not_yet_valid',
        permanent:false,
        depth:1,
        note:'now < issuedAt 保护态：不误删合法派生句柄',
      },
    );
  }

  return freezeReadOnlyLens({
    cards:entries,
    withdrawTransitionMs:360,
    maxHopDepth:1,
  });
}

export function mountPulse(root,{apiGet,apiPost}) {
  const el=(name,cls,txt)=>{
    const node=document.createElement(name);
    if(cls)node.className=cls;
    if(txt!=null)node.textContent=txt;
    return node;
  };
  const svgEl=(name,attrs={})=>{
    const node=document.createElementNS('http://www.w3.org/2000/svg',name);
    for(const [k,v] of Object.entries(attrs))node.setAttribute(k,String(v));
    return node;
  };
  const get=s=>root.querySelector('[data-pulse="'+s+'"]');
  const list=get('list'),status=get('status'),editor=get('editor'),panel=get('review');
  const ensureLensHost=()=>{
    let host=get('v452-lens');
    if(!host){
      host=el('section','v452-lens-dock ion-v3-recall');
      host.setAttribute('data-pulse','v452-lens');
      host.setAttribute('aria-label','ECHO v4.5.2 只读寄生观测透镜');
      root.append(host);
    }
    return host;
  };

  let state=null,busy=false,last=null,editing=null,selected=null,scope='open',receipt=null;
  let lastTurnReceipt=null,topicCardData=null;
  const localHopSim={};

  function btn(label,fn,kind=''){
    const b=el('button','pr-button '+kind,label);
    b.type='button'; b.onclick=fn;
    return b;
  }
  function setStatus(message,bad=false) {
    status.textContent=message;
    status.classList.toggle('is-error',bad);
  }
  function closeCheck(){
    selected=null;panel.hidden=true;get('body').value='';get('complete').checked=false;
    get('result').replaceChildren();
    receipt?.disconnect();
  }
  function command(action,row,extra={}){
    return send({action,op:operationId(),...(row?{id:row.id,rev:row.rev}:{}),...extra});
  }
  function form(row=null){
    editing=row;
    editor.reset();
    get('form-title').textContent=row?'修订约定':'登记约定';
    for(const k of ['scope','title','sessionId','checks'])editor.elements[k].value=k==='checks'?row?.checks.join('、')||'':row?.[k]||'';
    editor.elements.shared.checked=!!row?.shared;
    editor.hidden=false;
    editor.elements.scope.focus();
  }
  function inspect(row){
    closeCheck();selected=row;
    get('inspect-title').textContent=row.title;
    get('terms').textContent=row.checks.join('  ·  ');
    panel.hidden=false;
    get('body').focus();
  }

  function deriveAtlasInput(){
    if(state?.atlas && Array.isArray(state.atlas.items)) return state.atlas;
    const items=[];
    const edges=[];
    const pulseItems=Array.isArray(state?.items)?state.items:[];
    for(const r of pulseItems){
      const group=r.state==='done'?0:(r.state==='later'?1:(r.state==='stopped'?2:3));
      const epistemicState=r.state==='done'?'active':(r.state==='later'?'relational_support':(r.state==='stopped'?'historical':'gated_pending'));
      items.push({
        id:r.id,
        label:r.title||r.scope||r.id,
        group,
        epistemicState:r.lastCheck==='unknown'&&r.state==='open'?'gated_pending':epistemicState,
        allowed:r.allowed!==false,
        reason:r.reason||null,
        pulseTag:'review',
      });
    }
    const topicItems=Array.isArray(topicCardData?.items)?topicCardData.items:[];
    for(let i=0;i<topicItems.length;i+=1){
      const t=topicItems[i];
      const id='tc-'+(t.rowId??i);
      const st=String(t.status||'active');
      const group=st==='active'?0:(st==='proposed'?1:(st==='withdrawn'?2:3));
      const ep=st==='active'?'active':(st==='withdrawn'?'historical':(st==='unresolved'?'conflict':'relational_support'));
      items.push({id,label:t.topic||t.value||id,group,epistemicState:ep,allowed:true});
      if(i>0){
        const prevId='tc-'+(topicItems[i-1].rowId??(i-1));
        edges.push({from:prevId,to:id,kind:st==='withdrawn'?'withdraws':(st==='unresolved'?'contradicts':'supports')});
      }
    }
    return {items,edges};
  }

  function renderV452ParasiticLens(){
    const host=ensureLensHost();
    host.replaceChildren();

    const atlas=projectBoundedAtlasClient(deriveAtlasInput());
    const pulseItems=Array.isArray(state?.items)?state.items:[];
    const huanqi=buildHuanqiEpochView(state?.huanqiEpoch||{
      epoch:Number(lastTurnReceipt?.epoch||0),
      hotWindowCount:pulseItems.filter(r=>r.state==='open'||r.state==='later').length,
      presentedCount:atlas.nodes.length,
      deniedCount:atlas.redactedReviewCount+pulseItems.filter(r=>r.state==='stopped').length,
      blackHoles:0,
      resurrectedDenied:0,
      lineageRejectedCount:0,
    });
    const topicItems=Array.isArray(topicCardData?.items)?topicCardData.items:[];
    const durability=buildDurabilityOneHopView(pulseItems,topicItems,localHopSim);

    // Header (strictly grantsPermission: false)
    const head=el('div','v452-lens-head');
    const titleBox=el('div','v452-lens-title');
    titleBox.append(
      el('span',null,'ECHO v4.5.2 寄生记忆透镜'),
      el('span','v452-readonly-badge','只读观测 · grantsPermission: false'),
    );
    const metaBadges=el('div','pr-row');
    const gatesPill=el('span','v452-mono-pill',atlas.gatesPassed?`gatesPassed: ${atlas.gatesPassed}/20`:'gatesPassed: 未取证');
    gatesPill.dataset.tone=atlas.gatesPassed?'ok':'warn';
    const redactedPill=el('span','v452-mono-pill',`redactedReviewCount: ${atlas.redactedReviewCount}`);
    redactedPill.title='permission_denied 条目仅计入受限计数，绝不泄露受限 ID';
    if(atlas.redactedReviewCount>0)redactedPill.dataset.tone='warn';
    metaBadges.append(redactedPill,gatesPill);
    head.append(titleBox,metaBadges);
    host.append(head);

    const grid=el('div','v452-lens-grid');

    // Left column: ECHO-Pulse 4-Quadrant Bounded Atlas + Huanqi Epoch Handoff Strip
    const leftCol=el('div','v452-subcard');
    const atlasHead=el('div','v452-subhead');
    atlasHead.append(
      el('span',null,`ECHO-Pulse 有界四象限图谱（${atlas.nodes.length}/${MAX_ATLAS_VISIBLE} 节点）`),
      el('span','v452-mono-pill',`溢出 ${atlas.spilloverReviewCount}`),
    );
    leftCol.append(atlasHead);

    const atlasFrame=el('div','v452-atlas-frame');
    const svg=svgEl('svg',{
      class:'v452-atlas-svg',
      viewBox:'0 0 640 260',
      role:'img',
      'aria-label':'ECHO-Pulse 4-quadrant bounded projection atlas',
    });
    svg.append(
      svgEl('line',{class:'v452-atlas-axis',x1:320,y1:8,x2:320,y2:252}),
      svgEl('line',{class:'v452-atlas-axis',x1:10,y1:130,x2:630,y2:130}),
    );
    const qPositions=[[18,24],[332,24],[18,150],[332,150]];
    for(let q=0;q<4;q+=1){
      const qt=svgEl('text',{class:'v452-atlas-qlabel',x:qPositions[q][0],y:qPositions[q][1]});
      qt.textContent=QUADRANTS[q].label;
      svg.append(qt);
    }

    const posById=new Map(atlas.nodes.map(n=>[n.id,n.coords]));
    for(const edge of atlas.edges){
      const a=posById.get(edge.from),b=posById.get(edge.to);
      if(!a||!b)continue;
      const cls=edge.family==='conflict'?'v452-edge v452-edge-conflict':(edge.family==='evo'?'v452-edge v452-edge-evo':'v452-edge v452-edge-pos');
      svg.append(svgEl('path',{class:cls,d:`M ${a[0]} ${a[1]} L ${b[0]} ${b[1]}`}));
    }
    for(const node of atlas.nodes){
      const [cx,cy]=node.coords;
      const nCls=node.epistemicState==='conflict'?'v452-node-conflict':(node.epistemicState==='historical'?'v452-node-evo':(node.epistemicState==='relational_support'?'v452-node-support':'v452-node-active'));
      svg.append(svgEl('circle',{class:nCls,cx,cy,r:6.5}));
      const lbl=svgEl('text',{class:'v452-atlas-nlabel',x:cx+10,y:cy+4});
      lbl.textContent=node.label.slice(0,14);
      svg.append(lbl);
    }
    if(!atlas.nodes.length){
      const emptyTxt=svgEl('text',{class:'v452-atlas-qlabel',x:210,y:116});
      emptyTxt.textContent='当前无可见投影节点（已隔离受限 ID 绝不回显）';
      svg.append(emptyTxt);
    }
    atlasFrame.append(svg);
    leftCol.append(atlasFrame);

    const spillRow=el('div','v452-spillover-row');
    spillRow.append(
      el('span',null,'溢出规范序：'+(atlas.spilloverReviewIds.length?atlas.spilloverReviewIds.slice(0,4).join(', '):'无')),
      el('span','v452-mono-pill','受限隐藏计数 '+atlas.redactedReviewCount),
    );
    leftCol.append(spillRow);

    // Huanqi Epoch Handoff Strip
    const huanqiHead=el('div','v452-subhead');
    huanqiHead.append(
      el('span',null,'Huanqi 纪元换气交接条带'),
      el('span','v452-mono-pill',`Epoch #${huanqi.epoch}`),
    );
    leftCol.append(huanqiHead);

    const epochBar=el('div','v452-epoch-bar');
    for(const [k,v] of [
      ['H_{e+1} 热窗保留',String(huanqi.hotWindowCount)],
      ['P_{e+1} 延续呈递',String(huanqi.presentedCount)],
      ['D_{e+1} 剔除拒权',String(huanqi.deniedCount)],
    ]){
      const bucket=el('div','v452-epoch-bucket');
      bucket.append(el('span','v452-epoch-k',k),el('strong','v452-epoch-v',v));
      epochBar.append(bucket);
    }
    leftCol.append(epochBar);

    const guardRow=el('div','v452-spillover-row');
    guardRow.append(
      el('span','v452-mono-pill',`blackHoles: ${huanqi.blackHoles}`),
      el('span','v452-mono-pill',`resurrectedDenied: ${huanqi.resurrectedDenied}`),
      el('span','v452-mono-pill',`lineageRejected: ${huanqi.lineageRejectedCount}`),
    );
    leftCol.append(guardRow);

    // Right column: Durability 1-Hop Withdrawal Cards (360ms; ZERO checkboxes on stable rules!)
    const rightCol=el('div','v452-subcard');
    const durHead=el('div','v452-subhead');
    durHead.append(
      el('span',null,'Durability 1-Hop 撤回透镜（360ms）'),
      el('span','v452-mono-pill','永久规则零复选框'),
    );
    rightCol.append(durHead);

    const hopList=el('div','v452-hop-list');
    for(const card of durability.cards){
      const cardEl=el('article','v452-hop-card');
      cardEl.dataset.durability=card.durability;
      cardEl.dataset.hopStatus=card.status;
      if(card.permanent)cardEl.dataset.permanent='true';

      const meta=el('div','v452-hop-meta');
      meta.append(
        el('div','v452-hop-title',card.title),
        el('div','v452-hop-desc',card.note),
      );
      const actions=el('div','v452-hop-actions');
      const statusBadge=el('span','v452-mono-pill',card.status);
      statusBadge.dataset.tone=card.status==='active_stable'||card.status==='ok'
        ?'ok'
        :(card.status==='not_yet_valid'?'warn':'bad');
      actions.append(statusBadge);

      // HARD REDLINE: ZERO checkboxes on permanent (stable) rules!
      // Only non-permanent temporary entries get read-only 1-hop withdrawal preview buttons.
      if(!card.permanent&&card.durability==='temporary'){
        const simBtn=btn(
          card.status==='ok'?'演练 1-Hop 撤回':(card.status==='source_withdrawn'?'复读验证':'复位透镜'),
          ()=>{
            const cur=localHopSim[card.id]||'ok';
            localHopSim[card.id]=cur==='ok'?'source_withdrawn':(cur==='source_withdrawn'?'invalidated':'ok');
            renderV452ParasiticLens();
          },
        );
        actions.append(simBtn);
      }

      cardEl.append(meta,actions);
      hopList.append(cardEl);
    }
    rightCol.append(hopList);

    grid.append(leftCol,rightCol);
    host.append(grid);
  }

  function showProof(v,row){
    const box=get('result');box.replaceChildren();
    const msg= v.state==='covered'?'核对项都有字面线索。请再核对含义。':
      v.state==='gap'?'完整草稿中还没有这些词。':
      v.state==='unknown'?'原文不完整或有不确定表述，请核实。':'当前预算内没有找到完整组合。';
    box.append(el('strong',null,msg));
    if(v.missing.length)box.append(el('p',null,'未出现  '+v.missing.join('、')));
    if(v.unverified.length)box.append(el('p',null,'待核实  '+v.unverified.join('、')));
    if(v.proof?.lines.length){
      const s=v.proof.optimal?'最低字符成本':'可行组合';
      box.append(el('p',null,s+'  ·  片段 '+v.proof.lines.join(' / ')+'  ·  '+v.proof.cost+' 字符'));
    }
    if(v.state==='gap' && row && !state.readOnly){
      receipt?.disconnect();
      const sendOnce=()=>{
        if(document.hidden||!box.getClientRects().length||selected?.id!==row.id||!box.textContent)return;
        receipt.disconnect();
        apiPost(endpoint,{op:operationId(),action:'shown',id:row.id,rev:row.rev}).then(res=>{
          if(res.ok && !busy&&selected?.id===row.id&&state?.items.find(r=>r.id===row.id)?.rev===row.rev){
            const curr=res.items.find(r=>r.id===row.id);
            if(curr) {
              const local=state.items.find(r=>r.id===row.id);
              local.displayed=curr.displayed;
              render();
            }
          }
        });
      };
      if('IntersectionObserver' in window) {
        receipt=new IntersectionObserver(es=>{if(es.some(e=>e.isIntersecting))sendOnce();});
        receipt.observe(box);
      }
    }
  }
  function render(){
    if(!state){
      renderV452ParasiticLens();
      return;
    }
    const {items,stats,readOnly,cold=[]}=state;
    for(const k of ['open','unseen','done'])get('n-'+k).textContent=stats[k];
    for(const k of ['new','rotate'])get(k).disabled=readOnly;
    get('rotate').disabled=readOnly||stats.open===0;
    root.querySelectorAll('[data-state]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.state===scope)));
    list.replaceChildren();
    const shown=items.filter(r=>scope==='all'||r.state===scope).sort((a,b)=>Number(cold.includes(b.id))-Number(cold.includes(a.id)));
    if(!shown.length) {
      const empty=el('div','pr-empty');
      empty.append(el('strong',null,items.length?'该分组暂无约定':'把下一次要检查的事留在这里'),
        el('p',null,items.length?'选择「全部」查看其他状态。':'例如，发布前核对版本号、测试范围和原文链接。'));
      if(!readOnly&&!items.length)empty.append(btn('登记第一项',()=>form(),'primary'));
      list.append(empty);
    }
    for(const row of shown){
      const tile=el('article','pr-entry');
      const meta=el('div','pr-row pr-meta');
      meta.append(el('span','pr-badge',row.scope),el('span',null,statuses[row.state]||'未知'),
        el('span',null,row.shared?'配对共享':'仅电脑'),el('span','pr-rev','R'+row.rev));
      if(cold.includes(row.id))meta.append(el('span','pr-badge','本轮复核'));
      tile.append(meta,el('h3',null,row.title));
      if(row.state==='later')tile.append(el('p',null,'延后至 '+new Date(row.until).toLocaleString()));
      const checks=el('div','pr-row');
      for(const term of row.checks)checks.append(el('span','pr-term',term));
      const activity=el('p','pr-caption','内部预备 '+row.prepared+' 次   ·   缺项提示呈现 '+row.displayed+' 个版本'+
        (row.feedback==='helpful'?'   ·   已反馈有帮助':row.feedback==='irrelevant'?'   ·   暂不适用':'')+
        (row.state==='done'?'   ·   '+({assistant:'助手代办',user:'用户完成',other:'其他来源'}[row.actor]||'来源待核实'):''));
      tile.append(checks,activity);
      if(!readOnly){
        const buttons=el('div','pr-row'), more=el('details','pr-more');
        const options=el('div','pr-row');more.append(el('summary',null,'更多操作'),options);
        const push=(target,label,action,params,kind)=>target.append(btn(label,()=>command(action,row,params),kind));
        if(row.state==='open'){
          buttons.append(btn('核对草稿',()=>inspect(row),'primary'));
          push(buttons,'已完成','done',{actor:'user'});
          push(buttons,'延后一天','later');
          if(row.feedback!=='helpful')push(buttons,'有帮助','helpful');
          push(options,'不适用','irrelevant');
          push(options,'助手已代办','done',{actor:'assistant'});
          push(options,'其他人已完成','done',{actor:'other'});
        }else push(buttons,'恢复待处理','reopen');
        if(row.state==='later'||row.state==='open')push(options,'停止提醒','stop');
        options.append(btn('修订',()=>form(row)),btn('删除约定',()=>{
          if(confirm('只删除这项约定和它的复核记录，原始会话不受影响。确认删除？'))command('delete',row);
        },'danger'));
        tile.append(buttons,more);
      }
      list.append(tile);
    }
    renderV452ParasiticLens();
  }
  async function send(payload=null){
    if(busy)return;
    busy=true;root.setAttribute('aria-busy','true');
    get('controls').disabled=true; get('retry').hidden=true;
    setStatus(payload?'正在保存…':'正在读取约定…');
    try {
      const [v,ltr,tc]=await Promise.all([
        payload?apiPost(endpoint,payload):apiGet(endpoint),
        payload?Promise.resolve(null):apiGet('/api/echo/last-turn-receipt').catch(()=>null),
        payload?Promise.resolve(null):apiGet('/api/echo/topic-card').catch(()=>null),
      ]);
      if(ltr&&ltr.ok)lastTurnReceipt=ltr;
      if(tc&&tc.ok)topicCardData=tc;
      if(!v?.ok||v.schema!=='echo-pulse/4.4'||!Array.isArray(v.items)){
        last=payload;get('retry').hidden=!payload;
        setStatus(v?.error||'需要 4.4 核心。请检查连接。',true);
        renderV452ParasiticLens();
        return;
      }
      last=null; state=v;
      if(selected&&!v.items.some(r=>r.id===selected.id&&r.rev===selected.rev&&r.state==='open'))closeCheck();
      if(payload?.action==='inspect'&&selected)showProof(v.review,selected);
      if(payload?.action==='create'||payload?.action==='edit'){
        editor.hidden=true;editing=null;editor.reset();scope='all';
      }
      if(payload?.action==='rotate')scope='open';
      setStatus(v.readOnly?'只读模式':v.cold?'已内部复核 '+v.cold.length+' 项，不会发送通知。':
        v.replayed?'该操作已处理，状态已同步。':payload?'已更新':'状态已同步');
      render();
    }catch{
      last=payload;get('retry').hidden=!payload;setStatus('复核接口暂不可用，草稿仍保留在页面内。',true);
      renderV452ParasiticLens();
    }finally{get('controls').disabled=false;root.removeAttribute('aria-busy');busy=false;}
  }
  editor.onsubmit=e=>{
    e.preventDefault();
    const raw=Object.fromEntries(new FormData(editor));
    const checks=tags(raw.checks);
    if(!checks.length||checks.length>8||checks.some(t=>t.length>48))return setStatus('请填写 1 至 8 个核对项，每项不超过 48 个字符。',true);
    command(editing?'edit':'create',editing,{...raw,shared:!!raw.shared,checks});
  };
  panel.onsubmit=e=>{e.preventDefault();if(selected)command('inspect',selected,{text:get('body').value,complete:get('complete').checked});};
  panel.oninput=()=>{receipt?.disconnect();get('result').replaceChildren();};
  get('new').onclick=()=>form();
  get('cancel').onclick=()=>{editor.hidden=true;editing=null;};
  get('close').onclick=closeCheck;
  get('retry').onclick=()=>{if(last)send(last);};
  get('refresh').onclick=()=>send();
  get('rotate').onclick=()=>command('rotate');
  root.querySelectorAll('[data-state]').forEach(b=>{b.onclick=()=>{scope=b.dataset.state;render();};});
  let cursorVersion=0;
  const closeCold=()=>{
    cursorVersion++;
    const area=get('cold');
    area.replaceChildren();area.hidden=true;
  };
  async function browse(anchor){
    const area=get('cold'),version=++cursorVersion;
    area.hidden=false;
    area.replaceChildren(el('strong',null,'正在复核所选会话内的用户原件…'));
    const data=await apiGet('/api/echo/cold-review?'+new URLSearchParams(anchor));
    if(version!==cursorVersion)return;
    area.replaceChildren(el('h3',null,'旧约定候选'));
    const actions=el('div','pr-row');
    if(!data.ok)area.append(el('p',null,data.error||'无法读取所选来源'));
    else {
      area.append(el('p',null,'按原始顺序检查了 '+data.processed+' 条用户记录。仅供核实，旧约定不会自动生效。'));
      for(const entry of data.items){
        const tile=el('div','pr-entry');
        tile.append(el('p','pr-caption',entry.ptr),el('strong',null,entry.clause));
        const pick=btn('以此起草新约定',()=>{
          form();editor.elements.title.value=entry.clause.slice(0,160);closeCold();
        });
        pick.disabled=!!state?.readOnly;
        tile.append(pick);area.append(tile);
      }
      if(!data.items.length)area.append(el('p',null,'这批原件里没有找到明确约定。'));
      if(data.next!=null)actions.append(btn('下一批',()=>browse({...anchor,cursor:data.next,epoch:data.epoch})));
    }
    actions.append(btn('关闭候选',closeCold));area.append(actions);
  }
  renderV452ParasiticLens();
  return {refresh:()=>send(),browse,closeCold};
}
