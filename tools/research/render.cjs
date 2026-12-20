// Build a self-contained paper from the reviewed Markdown. Run from a checkout.
// Pass the website worktree as argv[2]. No external font or analytics requests.
const fs = require('node:fs');
const path = require('node:path');
const katex = require('katex');
const markdown = require('markdown-it')({html:false,linkify:false});
const figures = require('./figures.cjs');
const input = path.join(__dirname,'../../docs/v4/echo-huanqi-4.4.md');
const dest = path.resolve(process.argv[2] || path.join(__dirname,'../../build/paper'));
const raw = fs.readFileSync(input,'utf8').replace(/\r/g,'');
if(/^\s*\$\s*$/m.test(raw))throw Error('Use paired double-dollar fences for display equations');
const displayCount=raw.split('\n').filter(x=>x.trim()==='$$').length/2;
const [front,...content] = raw.split(/^## (\d\d)　/m);
const [title,subtitle]=front.replace(/^# /,'').trim().split(/\n\n/);
const escape = markdown.utils.escapeHtml;
const dist = path.dirname(require.resolve('katex'));
const fontCss=fs.readFileSync(path.join(dist,'katex.min.css'),'utf8').replace(
  /src:url\((fonts\/[^)]*\.woff2)\)[^;}]+/g,
  (_,f)=>'src:url(data:font/woff2;base64,'+fs.readFileSync(path.join(dist,f)).toString('base64')+') format("woff2")');
if(fontCss.includes('url(fonts/'))throw Error('font not embedded');
const read=file=>fs.readFileSync(path.join(__dirname,file),'utf8');
const categories=['证据与状态','信息与损失','检索与证明','预算与学习','提醒与效用','实现与验证','摘录与放行','文献与来源'];
const group = n=>categories[n<=4?0:n<=8?1:n<=12?2:n<=16?3:n<=20?4:n<=24?5:n<=28?6:7];
const parts=[], links=[];
let mathCount=0;
for(let j=0;j<content.length;j+=2){
  const id=content[j], n=Number(id), chunk=content[j+1].trim();
  if(n!==parts.length+1)throw Error('chapter order');
  const heading=chunk.split('\n')[0];
  const math=[];
  let body=chunk.slice(heading.length).replace(/\$\$([\s\S]*?)\$\$|\$([^\n$]+?)\$/g,(_,display,inline)=>{
    const eq=katex.renderToString((display||inline).trim(),{displayMode:Boolean(display),output:'htmlAndMathml',strict:'error',throwOnError:true,trust:false});
    mathCount++;
    math.push({eq,display:!!display});
    return 'MATHSTART'+(math.length-1)+'MATHEND';
  });
  body=markdown.render(body);
  body=n>=29 ? body.replace(/<li>\s*(?:<p>)?\[(\d+)\] /g,'<li id="ref-$1"><span class="ref">$1</span><p>')
    : body.replace(/\[(\d{1,2}(?:,\d{1,2})*)\]/g,(s,ids)=>'<sup>'+ids.split(',').map(x=>'<a href="#ref-'+x+'">['+x+']</a>').join('')+'</sup>');
  body=body
    .replace(/<p>MATHSTART(\d+)MATHEND<\/p>/g, (all,k)=>math[k].display?'<div class="eq">'+math[k].eq+'</div>':all)
    .replace(/MATHSTART(\d+)MATHEND/g,(_,k)=>math[k].eq)
    .replace(/<p>:::([a-z]+)<\/p>/g,(_,k)=>figures.chart(k))
    .replace(/<table>/g,'<div class="table"><table>').replace(/<\/table>/g,'</table></div>');
  if(body.includes('ref-0')) throw Error("bad reference");
  links.push(`<a href="#s${id}"><span>${id}</span>${escape(heading)}</a>`);
  parts.push(`<article class="sheet chapter ${n>=29?"bibliography":""}" id="s${id}" data-title="${escape(heading)}">
  <header><span>AGENTSOUL <i> / </i> RESEARCH</span><b>${group(n)}</b></header>
  <div class="pagebody"><h2><em>${id}</em>${escape(heading)}</h2><section class="copy">${body}</section></div>
  <footer><span>AS-TR-04.4　 ·　 ECHO　×　换气</span><a href="#contents">目录 ↑</a><b>${id} / 30</b></footer></article>`);
}
if(links.length!==30 || parts.join('').includes('MATHSTART') || parts.join('').includes(':::')) throw Error('unfinished content');
if((parts.join('').match(/<div class="eq">/g)||[]).length!==displayCount)throw Error('display equation count mismatch');
const nav=links.join('');
const license=fs.readFileSync(path.join(dist,'..','LICENSE'),'utf8').replaceAll('--','—');
const html=`<!doctype html>
<html lang="zh-CN">
<!-- Embedded KaTeX resources. ${license} -->
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>${escape(title)} | AgentSoul 技术研究</title>
<meta name="description" content="AgentSoul 4.4 技术报告。追溯原始证据，区分更正与矛盾，分析换气损失、图脉冲和主动提醒的因果边界。附缺答误送复盘、原句核查和未通过的实验。">
<style>${fontCss}
${read("paper.css")}</style>
</head>
<body>
<div class="bar"><nav><a class="brand" href="docs.html#echo-math"><span>‹</span> AgentSoul  ·  技术百科</a>
<a href="#contents">目录</a><button type="button" id="mode" aria-label="切换阅读底色">深色</button>
<a class="download" href="downloads/echo-huanqi-4.4.pdf" download>下载 PDF ↓</a></nav><div id="progress"></div></div>
<main>
<article class="sheet cover" id="top">
<div class="horizon" aria-hidden="true">${figures.sky()}</div>
<header><span>AGENTSOUL　/　RESEARCH</span><span>AS-TR-04.4</span></header>
<div class="covertext">
<div class="kicker"><span></span> MEMORY SYSTEMS　 /　 TECHNICAL REPORT</div>
<h1 aria-label="${escape(title)}"><span>ECHO</span> 与换气的<br>有向信息继承模型</h1>
<p>${escape(subtitle)}</p>
<a class="start" href="#s01">阅读论文 <span>↓</span></a>
</div>
<footer><div><b>AgentSoul</b><br>技术报告 · 4.4</div><div>2026.12.21<br>30 节　/　25 项参考资料</div></footer>
</article>
<article class="sheet toc" id="contents">
<header><span>AGENTSOUL <i> / </i> RESEARCH</span><b>阅读导航</b></header>
<div class="pagebody">
<div class="kicker">RESEARCH NOTES　 /　 01 – 08</div>
<h2>从原件到下一次行动</h2>
<p>哪些信息经过十次换气仍须保留？一条从未被引用的记忆，怎样证明它帮了忙？以下八组章节给出问题、方法和可证伪的条件。</p>
<div class="groups">${categories.map((g,i)=>`<div><h3><b>0${i+1}</b> ${g}</h3>${links.slice(i*4,i*4+4).join("")}</div>`).join("")}</div>
</div><footer><span>AS-TR-04.4</span><span>目录 / CONTENTS</span></footer>
</article>
<div class="paper"><aside><div class="navlabel">本文目录</div>${nav}</aside><div class="chapters">${parts.join("\n")}</div></div>
</main>
<script>${read("paper.js")}</script>
</body></html>`;
fs.mkdirSync(dest,{recursive:true});
fs.writeFileSync(path.join(dest,'echo-huanqi.html'),html);
console.log(JSON.stringify({pages:parts.length+2,mathCount,htmlBytes:Buffer.byteLength(html)}));
