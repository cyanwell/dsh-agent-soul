// The server owns revisions and never stores this draft. Keep the exact
// operation id on a transport retry, especially after losing a write response.
const endpoint='/api/echo/pulse-review';
const statuses={open:'待处理',later:'已延后',stopped:'已停止',done:'已完成'};
const operationId=()=>crypto.randomUUID?.()||Array.from(crypto.getRandomValues(new Uint32Array(4))).join('-');
const tags=(text)=>String(text).split(/[，,、；;\n]/).map(k=>k.trim()).filter(Boolean);
export function mountPulse(root,{apiGet,apiPost}) {
  const el=(name,cls,txt)=>{
    const node=document.createElement(name);
    if(cls)node.className=cls;
    if(txt!=null)node.textContent=txt;
    return node;
  };
  const get=s=>root.querySelector('[data-pulse="'+s+'"]');
  const list=get('list'),status=get('status'),editor=get('editor'),panel=get('review');
  let state=null,busy=false,last=null,editing=null,selected=null,scope='open',receipt=null;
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
    if(!state)return;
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
  }
  async function send(payload=null){
    if(busy)return;
    busy=true;root.setAttribute('aria-busy','true');
    get('controls').disabled=true; get('retry').hidden=true;
    setStatus(payload?'正在保存…':'正在读取约定…');
    try {
      const v=payload?await apiPost(endpoint,payload):await apiGet(endpoint);
      if(!v?.ok||v.schema!=='echo-pulse/4.4'||!Array.isArray(v.items)){
        last=payload;get('retry').hidden=!payload;
        setStatus(v?.error||'需要 4.4 核心。请检查连接。',true);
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
  return {refresh:()=>send(),browse,closeCold};
}
