import {webStats} from './web-tools.mjs';

const escape=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;');
export function diagnostics(req,res,local) {
  if(!local||req.method!=='GET'||req.headers['sec-fetch-site']==='cross-site'){
    res.writeHead(403);res.end();return;
  }
  const {events,cached}=webStats();
  res.writeHead(200,{'content-type':'text/html; charset=utf-8','cache-control':'no-store',
    'content-security-policy':"default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'"});
  const rows=events.map(x=>'<tr><td>'+new Date(x.at).toLocaleTimeString('zh-CN')+'</td><td>'+escape(x.source)+'</td><td>'+escape(x.status)+'</td><td>'+x.ms+' ms</td><td>'+(x.count||'—')+'</td></tr>').join('');
  res.end(`<!doctype html><html lang="zh"><meta name="viewport" content="width=device-width"><title>Soul · 联网诊断</title>
  <style>body{margin:6vh auto;padding:0 4%;max-width:880px;background:#f3f7fb;color:#183249;font:15px/1.7 system-ui}small,a{color:#007369}a{float:right}h1{margin:5px 0}table{width:100%;background:white;border-collapse:collapse;text-align:left}td,th{padding:12px 8px;border-bottom:1px solid #dee6ec}th{background:#dcf4ef}p{color:#486278}section{overflow:auto}</style>
  <a href="">刷新记录</a><small>AgentSoul / QQ</small><h1>联网诊断</h1>
  <p>有效缓存 ${cached} 项 · 保留最近 60 条事件 · 不显示聊天内容、关键词和网址</p>
  <section><table><thead><tr><th>时间</th><th>来源或操作</th><th>状态</th><th>耗时</th><th>结果数</th></tr></thead>
  <tbody>${rows||'<tr><td colspan="5">暂无记录。先在 QQ 发起一次联网查询，再刷新此页。</td></tr>'}</tbody></table></section>
  <p>search 和 images 表示整次查询，cache 表示复用两分钟内的结果。重启服务后记录清空。</p></html>`);
}
