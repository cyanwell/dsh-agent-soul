// Construct one local chart, with a sandboxed document and optional vendored libraries.
import {readFileSync} from 'node:fs'
import {createHash} from 'node:crypto'
const file=name=>readFileSync(new URL(name,import.meta.url),'utf8')
const origin=JSON.parse(file('vendor/origin.json'))
const files=Object.assign({},...origin.map(lib=>lib.files))
function dependency(name){
  const data=readFileSync(new URL('vendor/'+name,import.meta.url))
  if(createHash('sha256').update(data).digest('hex')!==files[name])throw Error('图形依赖校验未通过')
  return data.toString()
}
const script=body=>'<script>'+body.replaceAll('</script','<\\/script')+'</script>'
const escape=text=>text.replaceAll('&','&amp;').replaceAll('"','&quot;').replaceAll('<','&lt;').replaceAll('>','&gt;')
export function prepare(fragment){
  if(typeof fragment!=='string'||!fragment.trim()||fragment.includes('\0')||
      Buffer.byteLength(fragment)>=1_000_000||/<(?:!doctype|\/?(?:html|body|head|iframe|base|object|embed|meta|form))\b/i.test(fragment))
    throw Error('仅接受小于 1 MB 的独立图表片段。')
  const plot=/\bPlot\./.test(fragment)||fragment.includes('canvas:plot')
  fragment=fragment.replace(/^[ \t]*import\s+\*\s+as\s+Plot\s+from\s+["']canvas:plot["'][ \t]*;?/gm,'const Plot = window.CanvasPlot;')
  const libs=[]
  if(fragment.includes('FloatingUIDOM'))libs.push('floating-ui.core.umd.min.js','floating-ui.dom.umd.min.js')
  if(fragment.includes('data-lucide'))libs.push('lucide.min.js')
  if(plot)libs.push('d3.min.js','plot.umd.min.js')
  let code=libs.map(name=>script(dependency(name))).join('')
  if(plot)code+=script(file('plot-local.js'))
  const policy="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'; worker-src 'none'"
  const report=script('addEventListener("securitypolicyviolation",e=>{document.documentElement.dataset.offlineViolation="1";document.documentElement.dataset.offlineDirective=e.effectiveDirective})')
  const doc=file('portable.html')
    .replace('<head>','<head><meta http-equiv="Content-Security-Policy" content="'+policy+'">')
    .replace('</head>',()=>code+'</head>')
    .replace('<body>','<body>'+report)
    .replace('<!--CONTENT-->',()=>fragment)
  const page='<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;overflow:hidden}iframe{width:100%;height:100vh;border:0;display:block}</style></head><body>'+
    '<iframe sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc="'+escape(doc)+'"></iframe></body></html>'
  return {page,plot,engine:'portable'}
}
