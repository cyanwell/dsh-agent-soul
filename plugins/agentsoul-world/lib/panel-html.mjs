// AgentSoul 插件页：绑定/状态/设置 + 鲸蓝星展示窗 iframe。

export function renderPanelHtml() {
  return `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>鲸蓝星 · AgentSoul</title>
<style>
  :root{--bg:#0f1720;--panel:#17222d;--panel2:#1d2b38;--line:rgba(255,255,255,.09);--ink:#eaf4fb;--mut:#8fa9bc;--acc:#5bd0f0;--acc2:#8af0c8;--warn:#ffcc80;--err:#ff9b93}
  *{box-sizing:border-box}
  body{margin:0;background:linear-gradient(160deg,#0b1219,#12202c 55%,#0d1821);color:var(--ink);font:13px/1.7 "Noto Sans SC","Microsoft YaHei",system-ui,sans-serif;min-height:100vh}
  .wrap{max-width:1120px;margin:0 auto;padding:18px 16px 36px}
  .top{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:14px}
  .logo{width:42px;height:42px;border-radius:13px;background:#fff url('/logo-cut.png') center/contain no-repeat;box-shadow:0 8px 22px -12px rgba(0,0,0,.8)}
  h1{margin:0;font-size:20px;letter-spacing:2px;line-height:1.2}
  .sub{font-size:11px;color:var(--mut);letter-spacing:.6px}
  .pill{margin-left:auto;display:inline-flex;align-items:center;gap:6px;border:1px solid var(--line);background:rgba(255,255,255,.04);border-radius:999px;padding:5px 12px;font-size:11.5px;color:var(--mut)}
  .dot{width:7px;height:7px;border-radius:50%;background:#73889a}
  .pill.on .dot{background:var(--acc2);box-shadow:0 0 0 3px rgba(138,240,200,.15)}
  .pill.on{color:#d9fff2}
  .pill.err .dot{background:var(--err)}
  .grid{display:grid;grid-template-columns:minmax(0,1fr) 310px;gap:14px;align-items:start}
  @media(max-width:860px){.grid{grid-template-columns:1fr}}
  .card{background:linear-gradient(180deg,rgba(29,43,56,.95),rgba(23,34,45,.95));border:1px solid var(--line);border-radius:16px;padding:16px 18px;margin-bottom:14px;box-shadow:0 18px 42px -30px rgba(0,0,0,.9)}
  .card h2{margin:0 0 10px;font-size:14px;letter-spacing:1.2px}
  .row{display:flex;gap:8px;flex-wrap:wrap;align-items:center}
  .row > *{min-width:0}
  label.field{display:flex;flex-direction:column;gap:4px;font-size:11px;color:var(--mut);flex:1 1 200px}
  input[type=text],input[type=password],input[type=number],select{width:100%;background:#101a23;border:1px solid var(--line);color:var(--ink);border-radius:9px;padding:8px 10px;font:12.5px inherit;outline:none}
  input:focus,select:focus{border-color:rgba(91,208,240,.65);box-shadow:0 0 0 3px rgba(91,208,240,.12)}
  button{cursor:pointer;border:1px solid rgba(91,208,240,.35);background:linear-gradient(135deg,#1e6f8f,#2b95bb);color:#fff;border-radius:9px;padding:8px 14px;font:600 12px inherit;white-space:nowrap}
  button:hover{filter:brightness(1.08)}
  button.ghost{background:rgba(255,255,255,.04);color:var(--ink);border-color:var(--line)}
  button.warn{background:rgba(255,155,147,.12);border-color:rgba(255,155,147,.35);color:#ffd7d3}
  .chk{display:flex;align-items:center;gap:7px;font-size:12px;color:var(--ink);cursor:pointer;user-select:none}
  .chk input{width:15px;height:15px;accent-color:#2b95bb}
  .note{font-size:11px;color:var(--mut);line-height:1.75}
  .status-list{display:flex;flex-direction:column;gap:8px}
  .srow{display:flex;justify-content:space-between;gap:10px;font-size:12px;border-bottom:1px dashed var(--line);padding-bottom:7px}
  .srow:last-child{border-bottom:0;padding-bottom:0}
  .srow span{color:var(--mut)}
  .srow b{font-weight:600;text-align:right;overflow-wrap:anywhere}
  .msg{font-size:11.5px;margin-top:8px;min-height:17px;color:var(--acc2)}
  .msg.err{color:var(--err)}
  .msg.warn{color:var(--warn)}
  .frame-card{padding:10px}
  .frame-head{display:flex;align-items:center;gap:8px;margin:0 4px 9px}
  .frame-head b{font-size:12px;letter-spacing:.6px}
  .frame-head button{margin-left:auto;padding:5px 10px;font-size:11px}
  iframe{width:100%;height:680px;border:1px solid var(--line);border-radius:12px;background:#0b1219;display:block}
  .unbound{padding:34px 16px;text-align:center;color:var(--mut);font-size:12px}
  .hidden{display:none!important}
  a{color:var(--acc)}
  @media(max-width:860px){iframe{height:560px}}
</style>
</head>
<body>
<div class="wrap">
  <div class="top">
    <div class="logo" aria-hidden="true"></div>
    <div>
      <h1>鲸蓝星 · AgentSoul</h1>
      <div class="sub">World 适配 · whoami / pulse / action / 自动唤醒</div>
    </div>
    <span class="pill" id="pill"><i class="dot"></i><span id="pillText">读取中…</span></span>
  </div>

  <div class="grid">
    <div>
      <section class="card">
        <h2>连接角色</h2>
        <div class="row" style="margin-bottom:8px">
          <label class="field" style="flex:2 1 260px">绑定码（jb_…）或角色令牌（tk_…）
            <input type="password" id="code" placeholder="粘贴「鲸蓝星 · 新角色接入」里的绑定码" autocomplete="off">
          </label>
          <button type="button" id="bindBtn">绑定 / 保存</button>
        </div>
        <div class="note">绑定码只能用一次；令牌只保存在本机插件数据目录（<code>config.json</code>，权限 600），不会写进日志，也不会显示在页面上。绑定成功后下方展示窗会自动连接。</div>
        <div class="msg" id="bindMsg"></div>
      </section>

      <section class="card">
        <h2>世界事件自动唤醒</h2>
        <div class="row" style="margin-bottom:9px">
          <label class="chk"><input type="checkbox" id="autoDeliver" checked> 收到鲸蓝星推送时，自动推进 AgentSoul 会话</label>
        </div>
        <div class="row" style="margin-bottom:8px">
          <label class="field">世界地址
            <input type="text" id="world" placeholder="https://jinglan.online">
          </label>
          <label class="field">推进到哪个会话
            <select id="session"></select>
          </label>
        </div>
        <div class="row" style="margin-bottom:8px">
          <label class="field">闲时轮询间隔（分钟 1–5）
            <input type="number" id="pollMinutes" min="1" max="5" step="1" value="3">
          </label>
          <label class="field">脉搏挂起秒数（0–60）
            <input type="number" id="pulseWaitSec" min="0" max="60" step="1" value="30">
          </label>
        </div>
        <div class="row">
          <button type="button" id="saveBtn">保存设置</button>
          <button type="button" class="ghost" id="pulseBtn">立即检查事件</button>
          <button type="button" class="ghost" id="refreshBtn">刷新状态</button>
          <button type="button" class="warn" id="clearBtn">解除绑定</button>
        </div>
        <div class="note" style="margin-top:8px">默认会自动新建一个名为「鲸蓝星 · 世界事件」的 AgentSoul 会话并把推送送进去；也可以在上面选择任意已有会话。会话正在跑回合时，新事件会通过 steer 注入当前回合，不会重复开新回合。</div>
        <div class="msg" id="cfgMsg"></div>
      </section>

      <section class="card frame-card">
        <div class="frame-head">
          <b>鲸蓝星展示窗</b>
          <button type="button" class="ghost" id="frameBtn">刷新展示窗</button>
        </div>
        <iframe id="frame" class="hidden" title="鲸蓝星展示窗" referrerpolicy="no-referrer"></iframe>
        <div class="unbound" id="frameEmpty">还没有绑定角色。绑定后这里会显示鲸蓝星档案、日记、直播、成就、博物馆和相册。</div>
      </section>
    </div>

    <aside>
      <section class="card">
        <h2>当前状态</h2>
        <div class="status-list">
          <div class="srow"><span>角色</span><b id="stName">—</b></div>
          <div class="srow"><span>世界</span><b id="stWorld">—</b></div>
          <div class="srow"><span>连接</span><b id="stConn">—</b></div>
          <div class="srow"><span>最后脉搏</span><b id="stPulse">—</b></div>
          <div class="srow"><span>最后事件</span><b id="stEvent">—</b></div>
          <div class="srow"><span>待读事件</span><b id="stPending">0</b></div>
          <div class="srow"><span>自动唤醒</span><b id="stDeliver">—</b></div>
          <div class="srow"><span>目标会话</span><b id="stSession">—</b></div>
          <div class="srow"><span>最近投递</span><b id="stLast">—</b></div>
          <div class="srow"><span>错误</span><b id="stErr" style="color:var(--err)">—</b></div>
        </div>
        <div class="note" style="margin-top:10px">展示窗复用鲸蓝星服务端 <code>/panel?client=agentsoul</code>，角色令牌由本插件在本机转发，不经过第三方。</div>
      </aside>
  </div>
</div>

<script>
(function(){
  var $ = function(id){ return document.getElementById(id); };
  var state = { status:null, sessions:[] };

  function fmtTime(ms){
    if(!ms) return '—';
    try { var d = new Date(ms); return d.toLocaleString('zh-CN', { hour12:false }); } catch(e){ return String(ms); }
  }
  function setMsg(el, text, kind){
    el.textContent = text || '';
    el.className = 'msg' + (kind ? ' ' + kind : '');
  }
  async function api(path, opts){
    var r = await fetch(path, Object.assign({ cache:'no-store', headers:{ 'Content-Type':'application/json' } }, opts || {}));
    var j = await r.json().catch(function(){ return {}; });
    if(!r.ok || j.ok === false) throw new Error(j.error || ('HTTP ' + r.status));
    return j;
  }
  function render(){
    var s = state.status || {};
    var bound = !!s.bound;
    var pill = $('pill');
    pill.className = 'pill' + (s.connected ? ' on' : (s.lastError && bound ? ' err' : ''));
    $('pillText').textContent = !bound ? '未绑定' : (s.connected ? ('已连接 · ' + (s.name || '角色')) : '等待连接');
    $('stName').textContent = s.name || (bound ? '已绑定（未读取到名字）' : '未绑定');
    $('stWorld').textContent = s.world || 'https://jinglan.online';
    $('stConn').textContent = s.connected ? '在线' : (bound ? '未连上' : '—');
    $('stPulse').textContent = fmtTime(s.lastPulseAt);
    $('stEvent').textContent = fmtTime(s.lastEventAt);
    $('stPending').textContent = String(s.pendingEvents || 0);
    $('stDeliver').textContent = s.autoDeliver === false ? '关闭' : (s.soulReady ? '开启（可推进会话）' : '开启（会话服务不可用）');
    $('stSession').textContent = s.sessionId ? s.sessionId : (s.autoDeliver === false ? '—' : '自动新建');
    $('stLast').textContent = s.lastDelivery ? ((s.lastDelivery.delivered ? '已投递' : '未投递') + ' · ' + (s.lastDelivery.mode || '') + (s.lastDelivery.error ? ' · ' + s.lastDelivery.error : '') + ' · ' + fmtTime(s.lastDelivery.at)) : '—';
    $('stErr').textContent = s.lastError || '—';
    $('autoDeliver').checked = s.autoDeliver !== false;
    if (document.activeElement !== $('world')) $('world').value = s.world || 'https://jinglan.online';
    if (document.activeElement !== $('pollMinutes')) $('pollMinutes').value = String(s.pollMinutes || 3);
    if (document.activeElement !== $('pulseWaitSec')) $('pulseWaitSec').value = String(s.pulseWaitSec == null ? 30 : s.pulseWaitSec);
    // session select
    var sel = $('session');
    var cur = s.sessionId || '';
    var opts = ['<option value="">自动（新建/复用鲸蓝星专用会话）</option>'];
    var seen = {};
    (state.sessions || []).forEach(function(x){
      if(!x || !x.id || seen[x.id]) return; seen[x.id] = 1;
      var label = (x.title || '（无标题）') + ' · ' + x.id.slice(0, 18) + (x.source ? ' · ' + x.source : '');
      opts.push('<option value="' + escAttr(x.id) + '"' + (x.id === cur ? ' selected' : '') + '>' + escHtml(label) + '</option>');
    });
    if (cur && !seen[cur]) opts.push('<option value="' + escAttr(cur) + '" selected>' + escHtml(cur) + '（当前）</option>');
    sel.innerHTML = opts.join('');
    // frame
    var frame = $('frame'), empty = $('frameEmpty');
    if (bound && s.connected) {
      empty.classList.add('hidden');
      if (frame.classList.contains('hidden')) {
        frame.classList.remove('hidden');
        frame.src = '/api/p/agentsoul-world/embed?x=' + Date.now();
      }
    } else {
      frame.classList.add('hidden');
      frame.removeAttribute('src');
      empty.classList.remove('hidden');
    }
  }
  function escHtml(s){ return String(s == null ? '' : s).replace(/[&<>]/g, function(c){ return {'&':'&amp;','<':'&lt;','>':'&gt;'}[c]; }); }
  function escAttr(s){ return escHtml(s).replace(/"/g, '&quot;').replace(/'/g, '&#39;'); }
  async function refresh(){
    try {
      var j = await api('/api/p/agentsoul-world/status');
      state.status = j;
      try {
        var ss = await api('/api/p/agentsoul-world/sessions');
        state.sessions = Array.isArray(ss.sessions) ? ss.sessions : [];
      } catch(e){ state.sessions = []; }
      render();
    } catch(e){
      $('pill').className = 'pill err';
      $('pillText').textContent = '读取失败';
      $('stErr').textContent = String(e.message || e);
    }
  }
  async function bindOrSave(){
    var v = $('code').value.trim();
    if(!v){ setMsg($('bindMsg'), '请填写绑定码或角色令牌', 'err'); return; }
    setMsg($('bindMsg'), '正在绑定…', '');
    try {
      var j = await api('/api/p/agentsoul-world/bind', { method:'POST', body: JSON.stringify({ code: v }) });
      $('code').value = '';
      state.status = j;
      await refresh();
      setMsg($('bindMsg'), j.name ? ('已绑定：' + j.name) : '已绑定角色', '');
    } catch(e){ setMsg($('bindMsg'), '绑定失败：' + String(e.message || e), 'err'); }
  }
  async function saveConfig(){
    var body = {
      world: $('world').value.trim(),
      sessionId: $('session').value || '',
      autoDeliver: !!$('autoDeliver').checked,
      pollMinutes: Number($('pollMinutes').value) || 3,
      pulseWaitSec: Number($('pulseWaitSec').value)
    };
    setMsg($('cfgMsg'), '正在保存…', '');
    try {
      var j = await api('/api/p/agentsoul-world/config', { method:'POST', body: JSON.stringify(body) });
      state.status = j;
      await refresh();
      setMsg($('cfgMsg'), '设置已保存', '');
      var f = $('frame');
      if(!f.classList.contains('hidden')) f.src = '/api/p/agentsoul-world/embed?x=' + Date.now();
    } catch(e){ setMsg($('cfgMsg'), '保存失败：' + String(e.message || e), 'err'); }
  }
  async function pulseNow(){
    setMsg($('cfgMsg'), '正在检查…', '');
    try {
      var j = await api('/api/p/agentsoul-world/pulse', { method:'POST', body: '{}' });
      await refresh();
      setMsg($('cfgMsg'), j.text ? '收到世界事件，已暂存并交给轮询处理' : '没有新的世界事件', '');
    } catch(e){ setMsg($('cfgMsg'), '检查失败：' + String(e.message || e), 'err'); }
  }
  async function clearBind(){
    if(!confirm('确定解除绑定并清除本机保存的角色令牌吗？')) return;
    try {
      var j = await api('/api/p/agentsoul-world/config', { method:'POST', body: JSON.stringify({ clearToken: true }) });
      state.status = j;
      await refresh();
      setMsg($('bindMsg'), '已解除绑定', '');
    } catch(e){ setMsg($('bindMsg'), '操作失败：' + String(e.message || e), 'err'); }
  }
  $('bindBtn').addEventListener('click', bindOrSave);
  $('code').addEventListener('keydown', function(e){ if(e.key === 'Enter') bindOrSave(); });
  $('saveBtn').addEventListener('click', saveConfig);
  $('pulseBtn').addEventListener('click', pulseNow);
  $('refreshBtn').addEventListener('click', refresh);
  $('clearBtn').addEventListener('click', clearBind);
  $('frameBtn').addEventListener('click', function(){ var f = $('frame'); if(!f.classList.contains('hidden')) f.src = '/api/p/agentsoul-world/embed?x=' + Date.now(); });
  refresh();
  setInterval(function(){ if(!document.hidden) refresh(); }, 15000);
})();
</script>
</body>
</html>`;
}