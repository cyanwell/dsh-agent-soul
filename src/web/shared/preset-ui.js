// Layout and theme have separate identities. This adapter never writes a
// palette, provider, window mode or Core preference.
import './preset-catalog.js';

export const catalog = globalThis.AgentSoulPresetCatalog;
export const STORAGE_KEY = 'agentsoul.workspace.layout.v1';
const list = catalog.presets;
const ids = new Map(list.flatMap(p => [p.id, ...p.aliases].map(id => [id, p])));
export function resolvePreset(name, fallback = catalog.defaultPreset) {
  return ids.get(String(name || '').toLowerCase().trim()) || ids.get(fallback) || list[0];
}
export function layoutState(raw, fallback = catalog.defaultPreset) {
  let saved = {};
  try { saved = JSON.parse(raw || '{}') || {}; } catch { /* keep the fallback */ }
  const current = resolvePreset(saved.current, fallback);
  const last = resolvePreset(saved.last, 'tide-arc');
  return {
    current: current.id,
    last: current.id !== 'classic' ? current.id : last.id === 'classic' ? 'tide-arc' : last.id,
  };
}
export function togglePreset(state) {
  return state.current === 'classic' ? state.last : 'classic';
}
export function presetVariables(p) {
  return Object.fromEntries(['gap','gutter','radius','controlHeight','rail','focusWidth','chamfer'].map(key => [
    '--as-ui-' + key.replace(/[A-Z]/g, m => '-' + m.toLowerCase()), p[key] + 'px',
  ]));
}
// Theme authors may only vary component-level details within the preset.
const bindingByTheme=new Map((catalog.families||[]).flatMap(group=>group.members.map(id=>[id,group])));
export function componentStyle(profile,themeId,motion='full'){
  const group=bindingByTheme.get(themeId);
  const style=group?.variants[profile.id]||{gap:profile.gap,radius:profile.radius,motionMs:160,readingWidth:760};
  return {...style,family:group?.family||'default',
    motionMs:motion==='off'?0:motion==='reduced'?Math.min(90,style.motionMs):style.motionMs};
}
export function applyThemeStyle(root,profile){
  const v=componentStyle(profile,root.dataset.theme,root.dataset.motion);
  root.dataset.asThemeFamily=v.family;
  for(const [k,value] of Object.entries({gap:v.gap+'px',radius:v.radius+'px',motion:v.motionMs+'ms','reading-width':v.readingWidth+'px'}))
    root.style.setProperty('--as-ui-'+k,value);
}
export function applyPreset(root, profile) {
  root.dataset.uiPreset = profile.id;
  root.dataset.uiSurface = profile.surface;
  for (const [k,v] of Object.entries(presetVariables(profile))) root.style.setProperty(k,v);
  applyThemeStyle(root,profile);
}

const sketch = {
  classic:'<path d="M3 6H49M14 8V29M39 8V29M17 23H36"/><path d="M6 11H10M6 15H10M6 19H10"/>',
  'tide-arc':'<path d="M14 2V30M5 9H10M5 14H10M5 19H10M5 24H10M18 7H39"/><path d="M18 27A29 29 0 0 1 48 15"/>',
  'ion-star-tide':'<path d="M8 5V27M12 8H16M12 16H19M12 24H16M22 9L26 5H44V22L40 26H22Z"/><circle cx="8" cy="16" r="2"/>',
};
const descriptions = {
  classic: '顶部标签 · 紧凑布局',
  'tide-arc': '侧边导航 · 留白阅读',
  'ion-star-tide': '深度导航 · 切角面板',
};
export function presetPicker(expanded = false) {
  return '<section class="as-ui-picker'+(expanded?' is-expanded':'')+'" aria-label="界面预设">'+
    '<header><strong>界面预设</strong><span>F8 往返</span></header>'+
    '<div class="as-ui-choices" role="group" aria-label="选择布局">'+list.map(p=>
    '<button class="as-ui-choice" type="button" data-as-preset="'+p.id+'" aria-pressed="false">'+
    '<svg width="52" height="32" viewBox="0 0 52 32" aria-hidden="true" stroke="currentColor" stroke-width="1.5" fill="none"><rect x="1" y="1" width="50" height="30" rx="4"/>'+sketch[p.id]+'</svg>'+
    '<span><b>'+(expanded?p.name:p.short)+'</b>'+(expanded?'<small>'+descriptions[p.id]+'</small>':'')+'</span></button>').join('')+
    '</div>'+(expanded?'<p>预设决定导航、空间关系与动效框架。主题在框架内调整样式和布局细节。窄屏使用横向导航。</p>':'')+'</section>';
}

// Palette values come from the active theme. The preset only controls layout.
export function attachPresetUi({root = document.documentElement, report = ()=>{}} = {}) {
  const hint = root.dataset.theme === 'tide-letter-r2' ? 'tide-arc' :
    root.dataset.theme && root.dataset.theme !== 'agentsoul-ion' ? 'classic' : catalog.defaultPreset;
  let raw = null;
  try { raw = window.localStorage.getItem(STORAGE_KEY); } catch {}
  let state = layoutState(raw,hint);
  // Persist the first resolution once. A later palette event, including
  // one delivered before navigation, must not change the layout on reload.
  if (!raw) try { window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state)); } catch {}
  const slot = document.querySelector('[data-as-layout-panel]');
  if (slot) slot.innerHTML = presetPicker(true);
  const sync = () => {
    for (const btn of document.querySelectorAll('button[data-as-preset]')) {
      btn.setAttribute('aria-pressed',String(btn.dataset.asPreset === state.current));
    }
  };
  function paint() {
    const profile = resolvePreset(state.current);
    applyPreset(root,profile);
    sync();
    window.dispatchEvent(new CustomEvent('as-ui-preset-change',{detail:{id:profile.id}}));
  }
  function set(id) {
    if (!ids.has(id)) return false;
    const next = resolvePreset(id);
    if (state.current === next.id) return true;
    state = {current:next.id,last:next.id==='classic'?state.last:next.id};
    let stored = true;
    try { window.localStorage.setItem(STORAGE_KEY,JSON.stringify(state)); }
    catch { stored = false; }
    paint();
    report(next.name + (stored?' · 主题保持不变':' · 未能持久保存'),stored?'ok':'warn',1550);
    return true;
  }
  const click=e=>{
    const btn=e.target?.closest?.('button[data-as-preset]');
    if (btn&&!btn.disabled) set(btn.dataset.asPreset);
  };
  const key=e=>{
    if (e.key !== 'F8' || e.repeat || e.defaultPrevented || e.isComposing || e.altKey || e.metaKey || e.ctrlKey || e.shiftKey) return;
    if(document.querySelector('dialog[open], [aria-modal="true"]:not([hidden]):not([aria-hidden="true"]).open'))return;
    e.preventDefault();
    set(togglePreset(state));
  };
  const storage=e=>{
    if(e.key!==STORAGE_KEY)return;
    state=layoutState(e.newValue,hint);
    paint();
  };
  const theme=()=>applyThemeStyle(root,resolvePreset(state.current));
  paint();
  window.addEventListener('as-theme-change',theme);
  document.addEventListener('click',click);
  document.addEventListener('keydown',key);
  window.addEventListener('storage',storage);
  return {set,get:()=>state.current,sync,destroy(){
    window.removeEventListener('as-theme-change',theme);
    document.removeEventListener('click',click);
    document.removeEventListener('keydown',key);
    window.removeEventListener('storage',storage);
  }};
}
