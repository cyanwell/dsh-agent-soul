import {initShell} from './shell.js';
import {control} from './ui-components.js';
import {apiGet,apiPost} from './api.js';

initShell({active:'chat',title:'OneChat',subtitle:'同一入口，各自推进'});
const $=name=>document.getElementById('oc-'+name);
const el=(tag,text,cls)=>{
  const x=document.createElement(tag);
  if(text!==null&&text!==undefined)x.textContent=String(text);
  if(cls)x.className=cls;
  return x;
};
const button=(text,click,cls='as-ui-button')=>control('button',{text,click,cls});
const format=t=>t?new Date(t).toLocaleTimeString('zh-CN',{hour:'2-digit',minute:'2-digit'}):'';
const labels={running:'运行中',waiting:'等你回复',paused:'暂停',review:'待验收',complete:'已完成',stopped:'已停止'};
const reasons={
  'review-returned':'已自查，请核对结果后验收','user-input':'需要你补充信息','repeat-limit':'连续三次结果重复，已暂停',
  'time-limit':'达到时间上限','round-limit':'达到轮数上限','operator-resumed':'已恢复','operator-accepted':'你已验收',
  'history-changed':'历史已变，请核对后另开任务','reference-changed':'引用的原话已变，请重新选择',
  'backend-unsupported':'当前执行器无法逐步复核引文与持续任务，请改用内置模型接口',
  'goal-changed':'任务目标已变，需重新确认','runtime-guard':'需检查工具授权或运行限制',
  'restart-review':'服务已重启，未自动恢复','tool-unverified':'工具尚无成功回执，请先核对','user-pause':'已手动暂停',
  'missing-receipt':'未收到结束标记，请核对内容','missing-output':'没有找到可复核的输出','turn-error':'本轮遇到错误，请检查模型设置与回执',
  'operator-intervened':'原会话收到新消息','self-review':'正在复核','continuation':'继续推进','turn-finished':'本轮结束',
  'core-closed':'服务暂停','draining':'服务正在退出','user-stop':'已手动停止','started':'任务已接收',
};
const errors={
  INVALID_MESSAGE:'消息或请求编号无效',INVALID_LIMITS:'请使用 1 至 30 轮和 1 至 240 分钟的整数',
  INELIGIBLE_SESSION:'只允许接入这个工作区里可读取的原生会话',SOURCE_UNAVAILABLE:'话题已移除或不可读取',
  TOPIC_BUSY:'话题仍在执行，稍后再试',CAPACITY:'并行位置已满，请等一条任务结束',TASK_NEEDS_DECISION:'请先处理这个话题里未结束的持续任务',
  STALE_RUN:'任务已更新，请核对最新状态',LIMIT_REACHED:'已达到上限，请结束旧任务后另行启动',
  UNSUPPORTED_CONTEXT_BACKEND:'当前执行器不支持逐步复核，请改用内置模型接口，或取消引文和持续模式',
  MODEL_NOT_READY:'模型还未就绪，请先在设置中检查连接',HISTORY_CHANGED:'会话已变，更改没有应用',
  REFERENCE_CHANGED:'引文已变更、被撤回或超过预算，请重新选择',PARENT_REQUIRED:'这条结论依赖其他原话，请一并选择上游依据',ANSWER_REQUIRED:'请在输入框补充回复后再继续',
  REVIEW_REQUIRED:'请先核对原会话和实际产物',SOUL_READONLY:'当前是只读模式',DRAINING:'服务正在退出',
  INVALID_STORE:'本机话题索引不可用，原会话保留在常规对话中',HEADER_TOKEN_REQUIRED:'登录凭据已失效，请刷新页面',
  REQUEST_RETIRED:'这条请求已处理并移出近期记录，请核对原会话。需要新任务时重新编辑草稿。',
  REQUEST_ID_REUSED:'提交内容与上次请求不同，请核对话题记录',TOPIC_CAPACITY:'请先移除不需要的话题',
};
const fail=reply=>errors[reply?.data?.code||reply?.code||reply?.error]||
  (reply?.status===0?'请求未确认。请刷新并核对话题记录，保留当前草稿。':'暂时无法完成操作，请刷新后核对。');
const S={topic:null,pinned:false,topics:[],revision:-1,active:0,locked:false,fresh:false,
  drafts:new Map(),run:null,refs:[],preview:null,ready:false,readonly:true,mode:'chat',messageKey:'',
  route:null,forced:null,version:0,undo:null,request:null,writing:false};
const topic=id=>S.topics.find(t=>t.id===id);
const current=()=>topic(S.topic);
const target=()=>S.forced==='new'?null:(S.forced||(S.pinned?S.topic:null));
const api='/api/onechat';
const action=(name,data={})=>apiPost(api,{action:name,...data},{timeoutMs:15000});
const short=s=>String(s||'').slice(0,30);
function notice(msg='',bad=false){
  $('notice').textContent=msg;$('notice').hidden=!msg;$('notice').dataset.state=bad?'error':'info';
}
function showPane(pane){
  S.mode=pane;document.getElementById('onechat').dataset.pane=pane;
  document.querySelectorAll('#oc-tabs [data-pane]').forEach(b=>{
    if(b.dataset.pane===pane)b.setAttribute('aria-current','page');else b.removeAttribute('aria-current');
  });
}
const linkId=new URLSearchParams(location.hash.slice(1)).get('link');
$('link').hidden=!/^s_[A-Za-z0-9_-]{1,96}$/.test(linkId||'');
if(linkId)history.replaceState(null,'',location.pathname);
for(const b of document.querySelectorAll('#onechat button[data-pane]'))b.addEventListener('click',()=>showPane(b.dataset.pane));
function pending(r){return !!r&&(r.status==='running'||r.persistent&&!['complete','stopped'].includes(r.status));}
function travel(id,manual=true) {
  if(S.writing)return;
  S.drafts.set(S.topic||'home',{text:$('text').value,refs:S.refs,persist:$('persist').checked,
    rounds:$('rounds').value,minutes:$('mins').value,undo:S.undo,request:S.request});
  S.topic=id;S.pinned=!!id&&manual;S.route=null;S.forced=null;S.preview=null;
  const draft=S.drafts.get(id||'home')||{};
  $('text').value=draft.text||'';S.refs=draft.refs||[];S.undo=draft.undo||null;S.request=draft.request||null;
  $('rounds').value=draft.rounds??'8';$('mins').value=draft.minutes??'30';
  $('persist').checked=draft.persist===true;$('revert').hidden=!S.undo;$('preview').hidden=true;
  S.version++;S.messageKey='';S.fresh=false;S.run=null;
  $('log').replaceChildren();$('job').hidden=true;
  notice();showPane('chat');renderInput();refresh();refreshContext();debounceRoute();
}
function starField(hero=false){
  // Coordinates are only illustrative. Every clickable node below is a real topic.
  const svg=document.createElementNS('http://www.w3.org/2000/svg','svg');
  svg.setAttribute('viewBox','0 0 250 210');svg.setAttribute('aria-hidden','true');
  svg.setAttribute('preserveAspectRatio',hero?'xMidYMid meet':'none');
  const draw=(name,attrs)=>{
    const x=document.createElementNS(svg.namespaceURI,name);
    for(const [k,v] of Object.entries(attrs))x.setAttribute(k,String(v));
    svg.append(x);
  };
  for(let i=0;i<(hero?91:29);i++)draw('circle',{cx:(13+43*i+i*i*3)%249,cy:(37+i*71)%210,r:i%6===0?1.45:.62,
    fill:'currentColor',opacity:.22+(i%5)*.1});
  for(const [k,r] of (hero?[31,39,58,70,85,103,123]:[40,57,81,101]).entries()){
    draw('ellipse',{cx:125,cy:103,rx:r,ry:r*(hero?.61:.78),transform:'rotate(-28 125 103)',
      fill:'none',stroke:'currentColor','stroke-width':k===2?1.1:.6,opacity:k===2?.64:.33,'stroke-dasharray':k%3?'none':'2 4'});
  }
  if(hero){
    for(let i=0;i<15;i++)draw('ellipse',{cx:125,cy:103,rx:44,ry:43-i*2,transform:'rotate('+(24+i*3)+' 125 103)',fill:'none',stroke:'var(--accent-ice)',opacity:.66,'stroke-width':.85});
    for(const [cx,cy,r] of [[60,150,5],[168,33,2],[41,96,2],[157,64,4],[100,177,2]])draw('circle',{cx,cy,r,fill:'var(--accent-ice)'});
  }
  return svg;
}
function drawTopics(){
  $('home').setAttribute('aria-pressed',String(!S.pinned));$('count').textContent=S.topics.length+' 个';
  const orbit=$('orbit'),hub=el('span','主');hub.id='oc-hub';hub.setAttribute('aria-hidden','true');
  orbit.replaceChildren(starField(),hub);
  $('topics').replaceChildren();
  if(!S.topics.length)$('topics').append(el('p','发送第一条消息，或用上方的加号创建话题。'));
  S.topics.forEach((t,i)=>{
    const status=t.run?labels[t.run.status]||'待查看':'尚无任务';
    if(i<5){
      const [x,y]=[[27,22],[70,21],[81,58],[51,82],[18,62]][i];
      const letters=Array.from(t.title);
      const head=letters.slice(0,2).join('');
      const collision=S.topics.slice(0,5).some(x=>x.id!==t.id&&x.title.startsWith(head));
      const tail=letters.slice(-2).join('');
      const tag=collision?(S.topics.slice(0,5).some(x=>x.id!==t.id&&x.title.endsWith(tail))?String(i+1):tail):head;
      const b=button(tag,()=>travel(t.id),'oc-node');
      b.title=t.title+' · '+status;b.setAttribute('aria-label',b.title);b.setAttribute('aria-pressed',String(t.id===S.topic));
      b.style.left=x+'%';b.style.top=y+'%';b.dataset.running=!!t.active;
      orbit.append(b);
    }
    const line=button(null,()=>travel(t.id),'oc-item');
    line.append(el('b',t.title),el('time',format(t.updatedAt)),el('small',status+(t.run?.persistent?' · 持续 '+t.run.round+'/'+t.run.maxRounds:'')));
    line.setAttribute('aria-current',String(t.id===S.topic));line.title=t.title;
    $('topics').append(line);
  });
}
function drawStream(rows){
  const key=JSON.stringify([S.topic,rows]);
  if(S.messageKey===key)return;
  const old=$('reader'),atEnd=!S.messageKey||old.scrollHeight-old.scrollTop-old.clientHeight<68;
  S.messageKey=key;
  const log=$('log');log.replaceChildren();
  if(!rows.length){
    const start=el('section',null,'oc-welcome');
    start.append(starField(true),el('div',S.topic?'TOPIC  /  01':'ONECHAT  /  ECHO','oc-caption'),
      el('h2',S.topic?'从这个话题开始。':'所有话题，一个入口。','as-ui-title'),
      el('p',S.topic?'这里有独立的对话记录。需要别处的资料时，可以选择引文。':'输入第一条消息。匹配到明确话题就接着聊，拿不准时由你选择。'));
    log.append(start);
  }
  for(const r of rows){
    const article=el('article',null,'oc-msg');article.dataset.side=r.role;article.dataset.retired=!!r.retired;
    const meta=el('header');
    if(r.topic)meta.append(button(short(topic(r.topic)?.title),()=>travel(r.topic),'as-ui-status'));
    meta.append(el('b',r.role==='user'?'你':'AgentSoul'),el('time',format(r.at)));
    if(r.retired)meta.append(el('span','原话已退出引用'));
    article.append(meta,el('div',r.text,'oc-content'));log.append(article);
  }
  if(atEnd)old.scrollTop=old.scrollHeight;
}
function renderInput(){
  const pick=target(),automatic=!pick&&S.forced!=='new';
  const decided=S.route?.topic;
  const provisional=pick||decided;
  const dest=topic(provisional);
  const same=S.topic&&S.topic===pick;
  const needsReply=!!same&&S.run?.persistent&&S.run.status==='waiting'&&S.run.reason==='user-input';
  const canSend=S.ready&&!S.readonly&&S.fresh&&!S.writing&&!!$('text').value.trim()&&
    (!pending(dest?.run)||needsReply)&&(!S.refs.length||S.preview?.ok)&&(!needsReply||!S.refs.length);
  $('send').disabled=!canSend;
  $('send').textContent=needsReply?'回复并继续':automatic&&S.route?.decision==='choose'?'选择话题':'发送 ↗';
  $('persist').disabled=S.readonly||S.writing||needsReply;
  $('bounds').hidden=!$('persist').checked||needsReply;
  $('text').readOnly=S.writing;
  $('new').disabled=S.readonly||S.writing;
  $('link').disabled=S.readonly||S.writing;
  $('pick').disabled=$('select').disabled=S.writing||S.topics.every(t=>t.id===pick)||needsReply;
  $('advice').disabled=S.writing||S.locked;
  $('revert').hidden=!S.undo;
  $('mode').hidden=!S.topic;
  $('mode').textContent=S.pinned?'切回自动':'固定话题';
  $('archive').hidden=!S.topic;
  $('archive').disabled=S.writing||S.readonly||!!current()?.active;
  let label=S.forced==='new'?'新建独立话题':dest?(pick?'已固定 · ':'将接续 · ')+short(dest.title):
    S.route?.decision==='choose'?'仍需选择话题':S.route?.decision==='new'?'将新建话题':'自动分流';
  $('destination').textContent=S.readonly?'只读模式':!S.fresh?'正在读取话题…':!S.ready?'当前模型未就绪，请检查设置':label;
  $('route-tag').textContent=S.pinned?'PINNED  /  固定话题':'ONECHAT  /  自动分流';
  $('title').textContent=current()?.title||'主对话';
  $('subtitle').textContent=S.pinned?'本轮只进当前话题':S.topic?'正在查看上次回复，下条消息将重新判断话题':'合并显示近期消息，模型只读取分配给它的话题';
  if(needsReply)$('destination').textContent='输入你的答复，继续原任务';
  const here=$('attachments');
  here.hidden=!S.refs.length;here.replaceChildren();
  S.refs.forEach((r,i)=>{
    const chip=button((topic(r.topic)?.title||'来源已变化')+' #'+r.seq+' ×',()=>{
      S.refs.splice(i,1);S.request=null;refreshContext();
    });
    chip.disabled=S.writing;chip.title='移除引文';here.append(chip);
  });
  const sources=$('sources');
  let sourceLabel=S.refs.length
    ? S.preview?.ok?S.refs.length+' 条引文 · 约 '+S.preview.tokens+' / '+S.preview.budget+' tokens':
      S.preview===null?'正在核对原话…':'引文已失效或超出预算，请移除后重新选择'
    :'未携带其他话题的原文';
  sources.replaceChildren(el('p',sourceLabel));
  const last=S.run;
  if(last?.linked)sources.append(el('small','最近任务选中 '+last.linked+' 条引文，约 '+last.contextTokens+' tokens。'));
  if(!S.refs.length)sources.append(el('small','可临时引用同一工作区的原话。每轮重新核对，撤回后暂停使用。'));
  else for(const r of S.refs)sources.append(el('small',(topic(r.topic)?.title||'不可用')+' #'+r.seq+' · '+short(r.preview)));
}
function drawStatus(){
  const r=S.run;
  $('load').textContent='运行中 '+S.active+' / '+S.limit;
  const jobs=S.topics.filter(t=>pending(t.run));
  $('jobs').replaceChildren();
  if(!jobs.length)$('jobs').append(el('p','没有未完成的任务。开启持续模式后，可以在这里跟进。'));
  for(const t of jobs){
    const j=button(t.title,()=>travel(t.id),'oc-task');
    j.append(el('small',labels[t.run.status]+' · '+t.run.round+' / '+t.run.maxRounds+' 轮'));
    $('jobs').append(j);
  }
  const job=$('job');job.replaceChildren();job.hidden=!r||!pending(r)&&r.status!=='paused'&&r.status!=='waiting';
  if(!job.hidden){
    const row=el('div',null,'oc-controls');
    row.append(el('strong',labels[r.status]+' · '+r.round+'/'+r.maxRounds+' 轮'));
    const controlButton=(cmd,label)=>{
      const b=button(label,()=>command(cmd,r));b.dataset.cmd=cmd;b.disabled=S.writing||S.readonly;
      row.append(b);
    };
    if(r.status==='running'&&r.persistent)controlButton('pause','暂停');
    const ended=r.round>=r.maxRounds||r.deadline<=Date.now()||r.reason==='repeat-limit';
    if(!ended&&r.persistent&&['waiting','paused','review'].includes(r.status)&&r.reason!=='user-input')controlButton('resume','继续');
    if(r.status==='review')controlButton('accept','确认验收');
    if(pending(r))controlButton('stop','停止');
    job.append(row,el('small',(reasons[r.reason]||labels[r.status])+(ended&&r.status!=='review'?' · 已达上限，请结束后另开任务。':'')));
  }
  const work=$('work');work.replaceChildren();
  if(!r){
    work.append(el('p','发送后可查看任务分解、建议角色和核查步骤。'));
  }else{
    work.append(el('p',r.persistent?'持续任务 · 截止 '+format(r.deadline):'单轮对话 · '+labels[r.status]));
    const groups=(r.trace||[]).filter(s=>[r.step,'E02','E06','E07','R01','R13'].includes(s.id));
    for(const stage of groups) {
      const line=el('div',stage.id+' · '+stage.title,'oc-step');line.dataset.now=stage.id===r.step;
      work.append(line);
    }
    if(r.roles?.length)work.append(el('small','建议分工 · '+r.roles.join('、')));
    if(r.methods?.length)work.append(el('small','方法 · '+r.methods.map(m=>m.name).join('、')));
    work.append(el('small','分工和检查项仅作建议，实际执行以会话回执为准。'));
  }
  work.append(button('查看流程节点',()=>showWorkflow(r?.step||'E02')));
}
let refreshNo=0,refNo=0,routeNo=0,routeTimer,tickTimer;
async function refresh(){
  clearTimeout(tickTimer);
  const id=S.topic,seq=++refreshNo;
  const result=await apiGet(api+(id?'?topic='+encodeURIComponent(id):'?timeline=1'));
  if(seq!==refreshNo||id!==S.topic)return;
  if(!result.ok){
    S.fresh=false;
    if(id&&result.data?.code==='SOURCE_UNAVAILABLE'){travel(null);notice('话题不可读取，已回到主对话。',true);return;}
    notice(fail(result),true);renderInput();scheduleTick();return;
  }
  Object.assign(S,{topics:result.topics,active:result.active,limit:result.maxParallel,revision:result.revision,
    readonly:result.readonly,ready:result.modelReady,fresh:true});
  S.run=current()?.run;
  drawTopics();drawStream(result.messages);drawStatus();renderInput();scheduleTick();
  if(!S.pinned&&!S.forced&&$('text').value.trim()&&!S.route)debounceRoute();
}
function scheduleTick(){
  clearTimeout(tickTimer);
  if(document.hidden)return;
  tickTimer=setTimeout(async()=>{
    const seq=refreshNo;
    const result=await apiGet(api+'?tick=1',{timeoutMs:6500});
    if(seq!==refreshNo)return;
    if(!result.ok||!S.fresh||result.revision!==S.revision||result.active!==S.active)return refresh();
    scheduleTick();
  },S.active?1250:16000);
}
const links=()=>S.refs.map(({topic,seq,stamp})=>({topic,seq,stamp}));
async function refreshContext(){
  const seq=++refNo;S.preview=null;renderInput();
  if(!S.refs.length)return;
  const result=await action('preview',{refs:links(),topic:target()||S.route?.topic||null});
  if(seq!==refNo)return;
  S.preview=result;renderInput();
}
function choices(route){
  const box=$('routing');
  const veto=route.reason==='routing-constraint';
  box.hidden=false;box.replaceChildren(el('span',veto?'这条消息限制了去向。请选择话题或另开一条。':'这条消息要接在哪儿？'));
  const choose=id=>{
    S.forced=id;S.route=null;S.request=null;box.hidden=true;refreshContext();
    $('text').focus();
  };
  for(const item of route.options||[]){
    if(!topic(item.id))continue;
    const b=button(short(topic(item.id).title),()=>choose(item.id));
    b.title='重合线索 · '+(item.matched||[]).slice(0,6).join('、');box.append(b);
  }
  if(!route.options?.length)for(const t of S.topics.slice(0,3))box.append(button(short(t.title),()=>choose(t.id)));
  box.append(button('新话题',()=>choose('new')));
}
function debounceRoute(){
  const seq=++routeNo;clearTimeout(routeTimer);S.route=null;$('routing').hidden=true;
  const text=$('text').value;
  renderInput();
  if(!text.trim()||S.pinned||S.forced||!S.fresh||S.writing)return;
  routeTimer=setTimeout(async()=>{
    const result=await action('route',{text});
    if(seq!==routeNo||text!==$('text').value||S.writing||!result.ok)return;
    S.route=result.route;
    if(S.route.decision==='choose')choices(S.route);
    else if(S.route.topic){
      const matched=S.route.options?.[0]?.matched?.slice(0,4)||[];
      const note=el('small','匹配线索 · '+(matched.join('、')||'当前仅一个话题'));
      $('routing').replaceChildren(note,button('改选',()=>choices(S.route)));$('routing').hidden=false;
    }
    refreshContext();
  },340);
}
function dialog(title,label,onConfirm){
  const dlg=$('dialog'),body=$('body'),go=$('confirm');
  body.replaceChildren();$('dialog-title').textContent=title;$('issue').hidden=true;
  go.disabled=false;go.hidden=!onConfirm;go.textContent=label||'确认';
  $('cancel').textContent=onConfirm?'取消':'关闭';
  go.onclick=async()=>{
    go.disabled=true;
    try{if((await onConfirm())!==false)dlg.close();}
    catch(e){$('issue').textContent=e.message;$('issue').hidden=false;}
    finally{go.disabled=false;}
  };
  if(!dlg.open)dlg.showModal();
  return body;
}
async function showWorkflow(id){
  const body=dialog('万我工作流');
  const host=el('div');body.append(host);
  const load=async name=>{
    const seq=host.dataset.seq=crypto.randomUUID();
    const reply=await apiGet(api+'?step='+encodeURIComponent(name));
    if(seq!==host.dataset.seq)return;
    if(!reply.ok){host.replaceChildren(el('p',fail(reply)));return;}
    const node=reply.step;
    host.replaceChildren(el('b',node.id+'  '+node.title),el('p','流程图用于核对分工、条件和下一步。查看节点不会触发操作。'));
    if(node.gate)host.append(el('small',typeof node.gate==='string'?node.gate:'此节点设有核查条件。'));
    for(const n of node.next)host.append(button((n.payload||n.id)+' → '+n.to,()=>load(n.to)));
    if(name!=='E02')host.append(button('回到任务入口',()=>load('E02')));
    if(name!=='R01')host.append(button('转到研究入口',()=>load('R01')));
  };
  await load(id);
}
function createTopic(existing){
  const input=el('input');input.placeholder='例如  云南旅行';input.maxLength=60;
  input.setAttribute('aria-label','话题名称');
  const body=dialog(existing?'接入常规会话':'新建独立话题',existing?'确认接入':'创建',async()=>{
    if(!input.value.trim())throw Error('请填写话题名。');
    const reply=await action('topic',{title:input.value.trim(),...(existing?{sessionId:linkId}:{})});
    if(!reply.ok)throw Error(fail(reply));
    if(existing)$('link').hidden=true;
    travel(reply.topic.id);
  });
  body.append(el('p',existing?'接入后，可从主对话路由到这个会话。记录仍归原会话所有。':'创建后会为这个话题保留独立的会话和上下文。'),input);
  input.addEventListener('keydown',e=>{if(e.key==='Enter'&&!e.isComposing){e.preventDefault();$('confirm').click();}});
  input.focus();
}
function removeTopic(){
  const t=current();if(!t)return;
  const body=dialog('移除话题','确认移除',async()=>{
    const result=await action('archive',{topic:t.id});
    if(!result.ok)throw Error(fail(result));
    travel(null);S.drafts.delete(t.id);
  });
  body.append(el('p','从 OneChat 移除「'+t.title+'」及其任务索引。当前未发送草稿会清空，原会话和对话记录保留。'));
}
function pickSources(){
  const before=S.topic;
  const refs=S.refs.slice();
  const body=dialog('引用其他话题中的原话','加入本轮',async()=>{
    if(before!==S.topic)throw Error('话题已切换，请重选。');
    const preview=await action('preview',{topic:target()||S.route?.topic||null,refs:refs.map(({topic,seq,stamp})=>({topic,seq,stamp}))});
    if(!preview.ok)throw Error(fail(preview));
    S.refs=refs;S.request=null;S.preview=preview;refNo++;renderInput();showPane('chat');
  });
  const list=el('select');list.setAttribute('aria-label','选择话题');
  const query=$('text').value.trim();
  if(query)list.append(new Option('ECHO · 按当前草稿找依据','suggest'));
  for(const t of S.topics)if(t.id!==(target()||S.route?.topic))list.append(new Option(t.title,t.id));
  const quotes=el('div'),count=el('p');
  const update=()=>{count.textContent='已选 '+refs.length+' / 6 条 · 本轮上限约 900 tokens';};
  const filter=el('div',null,'oc-search-source'),field=el('input');
  field.type='search';field.id='oc-source-search';field.maxLength=768;
  field.placeholder='按关键词或 #序号查更早的原话';
  field.setAttribute('aria-label','在所选话题查原话');
  field.addEventListener('keydown',event=>{
    if(event.key==='Enter'&&!event.isComposing&&event.keyCode!==229){event.preventDefault();load();}
  });
  filter.append(field,button('查找',()=>load()));
  body.append(el('p','只显示可核验的用户原话。每次引用整条，勾选前请核对内容及接收模型。'),list,filter,quotes,count);
  update();
  let epoch=0;
  async function load(){
    const read=++epoch;
    const id=list.value;if(!id){quotes.replaceChildren(el('p','没有其他可供引用的话题'));return;}
    quotes.replaceChildren(el('p','正在回读…'));
    const suggestion=id==='suggest';
    filter.hidden=suggestion;
    const searching=field.value.trim();
    const result=suggestion
      ?await action('recommend',{text:query,topic:target()||S.route?.topic||null})
      :await action('quotes',{topic:id,text:searching});
    if(id!==list.value||epoch!==read||before!==S.topic||!list.isConnected)return;
    quotes.replaceChildren();
    const rows=suggestion?result.items:result.anchors?.slice().reverse();
    if(result.ok&&!suggestion)quotes.append(el('small','已查 '+result.scanned+' 帧。'+
      (result.truncated?'仅检查了最近一段历史。':'')+(searching?'按关键词与证据覆盖排列。':'列出最近的原话。')));
    if(!result.ok||!rows?.length){quotes.append(el('p',result.ok?'没有匹配的可用原话，可换个关键词或话题。':fail(result)));return;}
    if(suggestion){
          if(result.grantsPermission!==false||result.requiresSelection!==true){
            quotes.append(el('p','当前服务未返回可核验的候选原话。'));return;
          }
          quotes.append(el('p',Number.isSafeInteger(result.scanned)
            ?'接续查证已检查 '+result.scanned+' 条记录。'+(result.partial?'部分材料不完整。':'')+'请核对原话后手动选择。'
            :'按线索覆盖和篇幅排列。请核对原话后手动选择。'));
        }
    for(const ref of rows){
      const line=el('label',null,'oc-option'),box=el('input');box.type='checkbox';
      box.checked=refs.some(x=>x.stamp===ref.stamp);box.disabled=!!ref.tooLong;
      box.addEventListener('change',()=>{
        if(box.checked){
          if(refs.length>=6){box.checked=false;count.textContent='每轮最多引用六条原话。';return;}
          refs.push({topic:ref.topic,stamp:ref.stamp,seq:ref.seq,preview:ref.preview});
        }else{
          const i=refs.findIndex(x=>x.stamp===ref.stamp);if(i>=0)refs.splice(i,1);
        }
        update();
      });
      const reason=ref.tooLong?'原话过长，请回原会话查阅':ref.issue==='conflict'?'存在冲突':ref.issue==='needs-source'?'需要补证':
        ref.parents?.length?'同时需要 '+ref.parents.map(q=>'#'+q).join('、'):ref.suggested?'建议核对':'';
      const from=short(topic(ref.topic)?.title);
      const detail=el('span');
      detail.append(el('small',from+' #'+ref.seq+(reason?' · '+reason:'')),el('div',ref.text||ref.preview));
      line.append(box,detail);quotes.append(line);
    }
  }
  list.addEventListener('change',()=>{field.value='';load();});
  field.addEventListener('input',()=>{epoch++;quotes.replaceChildren(el('p','按回车或点击查找，确认所选话题的原话。'));});
  load();
}
function clearDraft(){
  S.request=null;S.refs=[];S.undo=null;S.forced=null;S.preview=null;S.route=null;S.version++;
  $('rounds').value='8';$('mins').value='30';
  $('text').value='';$('persist').checked=false;$('preview').hidden=true;$('routing').hidden=true;
}
function busy(write){S.writing=write;renderInput();drawStatus();}
async function perform(cmd,r,reply=''){
  if(S.writing||!r||r.topic!==S.topic)return;
  busy(true);
  const result=await action('control',{topic:r.topic,requestId:r.requestId,revision:r.revision,command:cmd,text:reply});
  if(result.ok&&reply)clearDraft();
  busy(false);await refresh();
  if(!result.ok)notice(fail(result),true);
  else notice(({stop:'已请求停止，已执行的动作不会回滚。',pause:'已暂停。',resume:'已继续原任务。',accept:'已记录本次验收。'})[cmd]);
}
function command(cmd,r){
  if(cmd==='stop'||cmd==='accept'){
    const stop=cmd==='stop';
    const body=dialog(stop?'停止本次任务':'验收本次结果',stop?'确认停止':'记录验收',()=>perform(cmd,r));
    body.append(el('p',stop?'将阻止后续轮次并尝试中止当前轮次。已经执行的操作仍然保留。':'请先检查输出和产物。验收仅记录本次任务结果，不会更改模型、提升记忆权重或发布内容。'));
  }else perform(cmd,r);
}
async function submit(){
  if($('send').disabled||S.writing)return;
  const text=$('text').value.trim();
  if(!text)return;
  if(S.pinned&&S.run?.persistent&&S.run.status==='waiting'&&S.run.reason==='user-input'){
    return perform('resume',S.run,text);
  }
  const persistent=$('persist').checked;
  if(persistent&&(!$('rounds').reportValidity()||!$('mins').reportValidity()||!$('rounds').value||!$('mins').value)){
    notice(errors.INVALID_LIMITS,true);return;
  }
  if(S.route?.decision==='choose'&&!target()&&!S.forced)return choices(S.route);
  const data={text,persistent,topic:target(),newTopic:S.forced==='new',refs:links(),
    ...(persistent?{maxRounds:Number($('rounds').value),maxMinutes:Number($('mins').value)}:{})};
  // A retry of the identical unconfirmed request uses the very same id.
  const sig=JSON.stringify(data);
  if(S.request?.sig!==sig)S.request={sig,id:crypto.randomUUID()};
  clearTimeout(routeTimer);routeNo++;notice();busy(true);
  const result=await action('send',{...data,requestId:S.request.id});
  busy(false);
  if(!result.ok){notice(fail(result),true);await refresh();return;}
  if(result.needsChoice){S.route=result.route;choices(result.route);renderInput();return;}
  const next=result.run.topic,wasPinned=S.pinned||!!S.forced;
  clearDraft();travel(next,wasPinned);$('text').focus();
}
async function advise(){
  if(S.locked||S.writing)return;
  const raw=$('text').value,sessionId=current()?.sessionId||'';
  if(!raw.trim()&&!sessionId)return notice('输入草稿，或先选一个话题查看本地建议。');
  S.locked=true;
  const seq=++S.version;
  renderInput();
  const result=await apiPost('/api/composer/'+(raw.trim()?'enhance':'predict'),{sessionId,text:raw,localOnly:true});
  S.locked=false;renderInput();
  if(seq!==S.version||raw!==$('text').value||S.writing)return;
  if(!result.ok)return notice(fail(result),true);
  const change=raw.trim()?result.enhanced:result.suggestion;
  if(!change||change===raw||change.length>24000)return notice('没有合适的补充，保留原稿。');
  S.undo={raw,change};$('text').value=change;
  if(result.checks){
    $('guide').replaceChildren(el('b',result.domains.map(d=>d.label).join('  ·  ')),
      ...result.checks.map(c=>el('p',c)),el('small','建议分工 · '+result.roles.join('、')));
    const append=line=>{
      if(S.version!==seq || S.writing || $('text').value.includes(line))return;
      const change=$('text').value+'\n'+line;
      if(change.length>24000)return notice('草稿过长，未追加。',true);
      $('text').value=change;
      S.undo={raw,change};
      debounceRoute();
      notice('已补充一条建议，原稿仍可恢复。');
    };
    for(const idea of result.suggestions||[]){
      if($('text').value.includes(idea.check))continue;
      const b=button(idea.label,()=>append(idea.check));b.title=idea.check;$('guide').append(b);
    }
    for(const group of result.dimensions||[]){
      const kind=el('details');kind.append(el('summary',group.title));
      for(const suggestion of group.choices)kind.append(button(suggestion,()=>append(suggestion)));
      $('guide').append(kind);
    }
    $('preview').hidden=false;
  }
  notice('已放入草稿，尚未发送。');debounceRoute();$('text').focus();
}
$('new').onclick=()=>createTopic(false);
$('link').onclick=()=>createTopic(true);
$('home').onclick=()=>travel(null);
$('archive').onclick=removeTopic;
$('mode').onclick=()=>{S.pinned=!S.pinned;S.forced=null;S.request=null;drawTopics();debounceRoute();refreshContext();};
$('refresh').onclick=async()=>{await refresh();refreshContext();};
$('dialog').addEventListener('close',()=>{$('body').replaceChildren();$('confirm').onclick=null;});
$('cancel').onclick=$('close').onclick=()=>$('dialog').close();
$('pick').onclick=$('select').onclick=pickSources;
$('advice').onclick=advise;
$('revert').onclick=()=>{
  if(S.undo&&$('text').value===S.undo.change)$('text').value=S.undo.raw;
  S.undo=null;S.version++;$('preview').hidden=true;notice();debounceRoute();
};
$('text').oninput=()=>{notice();S.version++;S.undo=null;S.forced=null;$('preview').hidden=true;debounceRoute();};
$('text').addEventListener('keydown',e=>{
  if(e.isComposing||e.keyCode===229||e.repeat)return;
  if(e.key==='Enter'&&!e.shiftKey&&!e.altKey&&!e.ctrlKey&&!e.metaKey){e.preventDefault();submit();}
  if(e.altKey&&e.shiftKey&&e.code==='KeyE'){e.preventDefault();advise();}
});
$('send').onclick=submit;
$('persist').onchange=renderInput;
document.addEventListener('visibilitychange',()=>{clearTimeout(tickTimer);if(!document.hidden)refresh();});
window.addEventListener('pagehide',()=>{clearTimeout(tickTimer);clearTimeout(routeTimer);});
await refresh();
