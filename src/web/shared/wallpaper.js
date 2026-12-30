// Third appearance layer. No calls to applyTheme(), palette setters or remote
// preferences. Store source keys, never user-provided URLs, CSS or image bytes.
export const WALL_KEY='agentsoul.appearance.wallpapers.v1';
const validId=s=>typeof s==='string'&&/^[a-z0-9][a-z0-9_-]{0,63}$/.test(s);
const safePath=s=>typeof s==='string'&&s.length<=220&&!s.includes('..')&&
  /^(?:[a-z0-9_-]+\/){0,3}[a-z0-9_-][a-z0-9_.-]*\.(?:png|jpe?g|webp)$/i.test(s);
const presets=['classic','tide-arc','ion-star-tide'];
export function wallpaperItems(themes) {
  const list=[],seen=new Set();
  for(const t of themes||[]){
    if(!validId(t?.id)||t.auditOk===false||t.audit?.ok===false||t.audit?.status==='fail')continue;
    const family=t.id==='agentsoul-ion'?'ION':t.id.startsWith('p3r-')?'P3R':'其他主题';
    const add=(key,label,asset)=>{
      if(seen.has(key)||typeof label!=='string'||!label.trim()||label.length>96)return;
      let url;
      if(/^\/assets\/[a-zA-Z0-9_-]+\.(png|jpe?g|webp)$/i.test(asset))url=asset;
      else if(safePath(asset)){
        if(t.assets?.files&&!Object.hasOwn(t.assets.files,asset))return;
        url='/api/themes/asset/'+t.id+'/'+asset.split('/').map(encodeURIComponent).join('/');
        if(/^[a-f0-9]{6,64}$/i.test(t.assetDigest||''))url+='?v='+t.assetDigest.slice(0,12);
      }else return;
      seen.add(key);
      list.push({key,label:label.trim(),url,family,owner:t.id});
    };
    if(Array.isArray(t.wallpaperGallery)&&t.wallpaperGallery.length<=32)
      for(const w of t.wallpaperGallery)if(validId(w?.id)&&safePath(w?.asset))add(t.id+'/'+w.id,w.label,w.asset);
    const label=t.meta?.name||t.name||t.id;
    const asset=t.backdrop?.image||t.backdrop?.fallbackAsset;
    if(asset)add(t.id+'/@default',label,asset);
  }
  return list;
}
export function wallChoices(input){
  let raw;
  try{raw=JSON.parse(input||'{}');}catch{return {};}
  const pref={};
  for(const k of presets){
    const id=raw?.[k];
    if(typeof id==='string'&&/^(?:none|[a-z0-9][a-z0-9_-]{0,63}\/(?:@default|[a-z0-9][a-z0-9_-]{0,63}))$/.test(id))pref[k]=id;
  }
  return pref;
}
const el=(tag,label,cls)=>{
  const x=document.createElement(tag);
  if(label)x.textContent=label;if(cls)x.className=cls;return x;
};
export function attachWallpaper({engine,layout,report=()=>{},root=document.documentElement}) {
  let saved={},seq=0,displayed='',timer=0,closed=false,group='全部',signature='';
  try{saved=wallChoices(localStorage.getItem(WALL_KEY));}catch{}
  const center=document.querySelector('[data-appearance-center]');
  const panel=center?.querySelector('[data-wallpaper-panel]');
  const family=layout.get;
  const cells=()=>wallpaperItems(engine.list());
  const mode=()=>saved[family()]||'';
  const page=()=>center?.dataset.appearanceLayer;
  function text(id,value){
    const node=center?.querySelector('[data-as-summary="'+id+'"]');
    if(node)node.textContent=value;
  }
  function sync(){
    if(!center)return;
    const preset=layout.get();
    text('preset',center.querySelector('[data-as-preset="'+preset+'"] b')?.textContent||preset);
    const active=engine.getActive();
    text('theme',active.theme?.meta?.name||active.activeThemeId);
    const list=cells(),which=mode(),current=list.find(i=>i.key===which);
    const label=!which?'随主题':which==='none'?'纯色背景':current?.label||'来源不可用，已回退';
    text('wallpaper',label);
    if(!panel||page()!=='wallpaper')return;
    const sig=JSON.stringify([group,list,which,active.activeThemeId,active.previewing]);
    if(sig===signature)return;
    signature=sig;
    const header=el('div',null,'as-wp-header');
    const intro=el('div');
    intro.append(el('h2','只换背景','as-ui-title'),el('p','保存在本机浏览器，按界面预设分别记住。配色、按钮、布局和动效保持原样。灵境的互动人物仍使用独立舞台。'));
    header.append(intro);
    const ops=el('div',null,'as-wp-options');
    const add=(host,title,active,click,cls='as-ui-button')=>{
      const btn=el('button',title,cls);
      btn.type='button';btn.setAttribute('aria-pressed',String(active));btn.onclick=click;host.append(btn);return btn;
    };
    add(ops,'随主题恢复',!which,()=>select('')).dataset.asWall='';
    add(ops,'不显示图片',which==='none',()=>select('none')).dataset.asWall='none';
    header.append(ops);
    const nav=el('div',null,'as-wp-filters');
    const groups=['全部',...new Set(list.map(x=>x.family))];
    if(!groups.includes(group))group='全部';
    for(const name of groups){
      const n=list.filter(i=>name==='全部'||i.family===name).length;
      add(nav,name+' · '+n,group===name,()=>{group=name;sync();});
    }
    const grid=el('div',null,'as-wp-grid');
    for(const item of list.filter(row=>group==='全部'||row.family===group)){
      const btn=add(grid,'',item.key===which,()=>select(item.key),'as-wp-tile');
      btn.dataset.asWall=item.key;btn.title=item.label+' · 只更改本预设的背景';
      const img=el('img');img.alt='';img.loading='lazy';img.decoding='async';img.src=item.url;
      const desc=el('span',item.label),mark=el('small',which===item.key?'当前背景':item.family);
      img.onerror=()=>{mark.textContent='图片暂不可用';btn.disabled=true;};
      btn.append(img,desc,mark);
    }
    if(!list.length)grid.append(el('p','没有已通过审核的本地背景。'));
    panel.replaceChildren(header,nav,grid);
  }
  function install(key,url){
    if(url){
      root.style.setProperty('--as-wallpaper-image','url("'+url+'")');
      root.dataset.asWallpaper=key;
    }else if(key==='none'){
      root.style.setProperty('--as-wallpaper-image','none');
      root.dataset.asWallpaper='none';
    }else{
      root.style.removeProperty('--as-wallpaper-image');delete root.dataset.asWallpaper;
    }
    displayed=url||key;
  }
  async function select(key,persist=true){
    if(persist)clearTimeout(timer);
    const pick=++seq,preset=family();
    if(!presets.includes(preset))return false;
    const item=key&&key!=='none'?cells().find(w=>w.key===key):null;
    if(key&&key!=='none'&&!item){
      if(!persist){install('','');sync();}
      return false;
    }
    if(item&&item.url!==displayed){
      const img=new Image();img.decoding='async';img.src=item.url;
      try{await img.decode();if(!img.naturalWidth)throw Error('image unavailable');}
      catch{
        if(closed||pick!==seq)return false;
        if(!persist)install('','');
        report('背景未能加载，已保留可用画面','warn',2300);return false;
      }
    }
    if(closed||pick!==seq||family()!==preset)return false;
    if(persist){
      const next={...saved};
      if(key)next[preset]=key;else delete next[preset];
      try{localStorage.setItem(WALL_KEY,JSON.stringify(next));}
      catch{report('本次背景仅在当前窗口生效','warn',1800);}
      saved=next;
    }
    install(key,item?.url);sync();
    if(persist)report(key==='none'?'已关闭背景图':item?'已只换背景 · '+item.label:'已恢复主题背景','ok',1800);
    return true;
  }
  function schedule(){
    clearTimeout(timer);
    // Theme preview can emit several notifications during a slider drag.
    timer=setTimeout(()=>{if(!closed){sync();select(mode(),false);}},40);
  }
  function storage(e){if(e.key===WALL_KEY||!e.key){saved=wallChoices(e.newValue);schedule();}}
  function switchLayer(which){
    if(!center||!['preset','theme','wallpaper'].includes(which))return;
    if(which!=='theme'&&engine.getActive().previewing)engine.cancelPreview();
    center.dataset.appearanceLayer=which;
    for(const b of center.querySelectorAll('[data-as-layer]'))b.setAttribute('aria-pressed',String(b.dataset.asLayer===which));
    for(const slot of center.querySelectorAll('[data-as-layer-body]')){
      slot.hidden=slot.dataset.asLayerBody!==which;
      slot.inert=slot.hidden;
    }
    sync();
  }
  const click=e=>{
    const b=e.target.closest?.('[data-as-layer]');
    if(b)switchLayer(b.dataset.asLayer);
  };
  if(center){
    center.addEventListener('click',click);
    const initial=location.hash.slice(1);
    switchLayer(['preset','wallpaper'].includes(initial)?initial:'theme');
  }
  schedule();
  window.addEventListener('storage',storage);
  window.addEventListener('as-ui-preset-change',schedule);
  window.addEventListener('as-theme-change',schedule);
  return {select,switchLayer,destroy(){
    seq++;closed=true;clearTimeout(timer);
    window.removeEventListener('storage',storage);
    window.removeEventListener('as-ui-preset-change',schedule);
    window.removeEventListener('as-theme-change',schedule);
    center?.removeEventListener('click',click);
  }};
}
