// Shared semantic controls. Caller-supplied text is never interpreted as
// markup. Layout and theme styles are resolved separately by preset-ui.js.
import './preset-catalog.js';
export const inventory=globalThis.AgentSoulPresetCatalog.components;
const titles={button:'主操作','icon-button':'图标按钮',field:'输入框',status:'状态标签',panel:'内容面板',
  navigation:'分段导航',meter:'用量表',notice:'操作回执'};
const tag={button:'button','icon-button':'button',field:'input',status:'span',panel:'section',
  navigation:'button',meter:'meter',notice:'div'};
const stateLabels={idle:'默认',hover:'悬停',focus:'焦点',active:'选中',disabled:'禁用',loading:'加载',error:'错误',empty:'空状态'};

export function control(kind,{label,text='',state='idle',selected,click,cls,value,max=100}={}){
  if(!inventory.includes(kind))throw new TypeError('Unknown control '+kind);
  if(!Object.hasOwn(stateLabels,state))throw new TypeError('Unknown state '+state);
  if(kind==='icon-button'&&!label)throw new TypeError('Icon button requires a name');
  const node=document.createElement(tag[kind]);
  node.className=cls||'as-ui-'+(kind==='icon-button'?'icon':kind);
  node.dataset.component=kind;
  if(state!=='idle')node.dataset.state=state;
  if(label)node.setAttribute('aria-label',label);
  if(state==='loading')node.setAttribute('aria-busy','true');
  if(tag[kind]==='button') {
    node.type='button';
    if(click)node.addEventListener('click',click);
    if(selected!=null||kind==='navigation')node.setAttribute('aria-pressed',String(selected??state==='active'));
  }
  if(state==='disabled'||state==='loading'){
    if('disabled' in node)node.disabled=true;
    else node.setAttribute('aria-disabled','true');
  }
  if(kind==='field'){
    node.type='text';
    if(state==='error')node.setAttribute('aria-invalid','true');
    node.placeholder=text;
  }else if(kind==='meter'){
    if(typeof value!=='number'||!Number.isFinite(value)||!Number.isFinite(max)||max<=0||value<0||value>max){
      const missing=control('status',{label,text:'暂无读数',state:'empty'});
      missing.dataset.component='meter';return missing;
    }
    node.min=0;node.max=max;node.value=value;
    node.setAttribute('aria-valuetext',String(value)+' / '+max);
  }else{
    node.textContent=String(text??'');
    if(kind==='notice'||kind==='status')node.setAttribute('role',state==='error'?'alert':'status');
  }
  return node;
}

// No timers, model calls or production writes. The component preview uses
// the exact same controls, layout variables and theme overlays as the app.
export function mountComponentGallery(host){
  if(!host)return;
  const el=(tag,text,css)=>{const n=document.createElement(tag);if(css)n.className=css;n.textContent=text||'';return n;};
  let mode='idle';
  const top=el('div',null,'as-sample-top');
  top.append(el('h2','组件预览','as-ui-title'));
  const states=el('div',null,'as-sample-states');
  const cards=el('div',null,'as-sample-grid');
  const result=el('p','切换状态或用 Tab 逐项检查，体验当前主题下的键盘反馈。');
  result.setAttribute('role','status');
  host.replaceChildren(top,states,cards,result);
  function render(){
    for(const n of states.children)n.setAttribute('aria-pressed',String(n.dataset.key===mode));
    const sample=mode==='loading'?'正在读取…':mode==='error'?'无法读取，请重试':mode==='empty'?'暂无记录':'一条已核实的原话';
    const labels={button:'查看原话','icon-button':'＋',field:'检索关键字',status:sample,panel:sample,
      navigation:'记忆',meter:'上下文水位',notice:mode==='idle'?'仅预览，不写入数据':sample};
    cards.replaceChildren();
    for(const kind of inventory){
      const demo=el('div',null,'as-sample');
      demo.append(el('small',titles[kind]));
      const name=kind==='icon-button'?'添加话题':titles[kind];
      const x=control(kind,{text:labels[kind],label:name,state:mode,
        value:['empty','loading','error'].includes(mode)?null:36,click:()=>{result.textContent='已触发「'+name+'」的本地交互。';}});
      if(kind==='meter'&&x.tagName==='METER')demo.append(el('small','36 / 100'));
      if(kind==='field')x.oninput=()=>{result.textContent=x.value?'本地输入 '+x.value.length+' 个字符。':'输入框已清空。';};
      demo.append(x);cards.append(demo);
    }
  }
  for(const key of globalThis.AgentSoulPresetCatalog.states){
    const select=control('navigation',{text:stateLabels[key],click:()=>{mode=key;render();}});
    select.dataset.key=key;states.append(select);
  }
  render();
}
