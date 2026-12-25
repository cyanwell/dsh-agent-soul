// Render a local Visualize fragment in a dedicated, disposable browser. Only pixels reach the canvas.
// CLI only. All document bytes travel over stdin and an anonymous CDP pipe.
import {spawn} from 'node:child_process'
import {existsSync, mkdtempSync, rmSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {setTimeout as delay} from 'node:timers/promises'
import {once} from 'node:events'
import {createInterface} from 'node:readline'
import {streamView} from './interactive.mjs'
import {prepare} from './offline.mjs'
const fail=reason=>{throw Error(reason)}
function browser() {
  // Some hosts trim ProgramFiles from tool subprocesses while keeping SystemDrive.
  const drive=process.env.SystemDrive||process.execPath.slice(0,2)
  const dirs=[process.env.ProgramFiles,process.env['ProgramFiles(x86)'],drive+'/Program Files',
              drive+'/Program Files (x86)',process.env.LOCALAPPDATA].filter(Boolean)
  for (const [owner,product,file] of [['Google','Chrome','chrome.exe'],['Microsoft','Edge','msedge.exe']]) {
    for (const root of dirs) {
      const bin=join(root,owner,product,'Application',file)
      if (existsSync(bin)) return bin
    }
  }
  fail('需要本机 Chrome 或 Edge 才能转成桌面视图。')
}
const selector=s=>typeof s==='string' && s.trim().length>0 && s.length<=220
async function render({path,options={},fragment,engine},stream=null) {
  const {width=480,selector:target='body',theme='light',steps=[{}],settle=180,scale=1}=options
  if (!Number.isInteger(width)||width<200||width>1600||!selector(target)||!['light','dark'].includes(theme)
      ||!Number.isInteger(settle)||settle<0||settle>1800||![1,1.5,2].includes(scale)
      ||!Array.isArray(steps)||!steps.length||steps.length>4||steps.some(s=>!s||typeof s!=='object'||
        (s.click!=null&&!selector(s.click))||(s.label!=null&&(typeof s.label!=='string'||s.label.length>20))))
    fail('请检查图表宽度、主题、目标和 1 到 4 个视图。')
  const doc=prepare(fragment)
  const executable=browser()
  const dir=mkdtempSync(join(tmpdir(),'canvas-viz-'))
  const child=spawn(executable,['--headless=new','--force-device-scale-factor='+scale,'--no-first-run','--no-default-browser-check',
    '--disable-background-networking','--disable-extensions','--disable-sync','--disable-component-update',
    '--disable-features=OptimizationHints,MediaRouter','--host-resolver-rules=MAP * ~NOTFOUND',
    '--disable-gpu','--mute-audio','--hide-scrollbars','--remote-debugging-pipe','--user-data-dir='+dir,'about:blank'],
    {windowsHide:true,stdio:['ignore','ignore','ignore','pipe','pipe']})
  let seq=0,buffer='',sessionId,frameSession,childReady=false,closed=false,blocked=false,exception=false
  const callbacks=new Map(),contexts=new Map()
  const timer=setTimeout(()=>child.kill(),stream?10500:31000)
  function closedPipe(){
    closed=true
    if(stream)stream.end('图表渲染进程已结束。')
    for(const {reject} of callbacks.values())reject(Error('图表浏览器未能完成渲染。'))
    callbacks.clear()
  }
  child.on('exit',closedPipe);child.on('error',closedPipe)
  child.stdio[3].on('error',closedPipe)
  function api(method,params={},session=sessionId) {
    if(closed)return Promise.reject(Error('图表浏览器已关闭。'))
    return new Promise((resolve,reject)=>{
      const id=++seq
      callbacks.set(id,{resolve,reject,method})
      child.stdio[3].write(JSON.stringify({id,method,params,sessionId:session||undefined})+'\0')
    })
  }
  async function protect(session) {
    await api('Page.enable',{},session)
    await api('Page.setInterceptFileChooserDialog',{enabled:true},session)
    await api('Network.enable',{},session)
    await api('Fetch.enable',{patterns:['http://*','https://*','file://*'].map(urlPattern=>({urlPattern}))},session)
    await api('Network.emulateNetworkConditions',{offline:true,latency:0,downloadThroughput:0,uploadThroughput:0},session)
    await api('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:theme},{name:'prefers-reduced-motion',value:'reduce'}]},session)
  }
  async function attach({sessionId:s,targetInfo}) {
    if(targetInfo.type!=='iframe')return api('Runtime.runIfWaitingForDebugger',{},s)
    if(frameSession)fail('仅支持单个预览画布。')
    frameSession=s
    await protect(s)
    await api('Runtime.enable',{},s)
    await api('Runtime.runIfWaitingForDebugger',{},s)
    childReady=true
  }
  child.stdio[4].setEncoding('utf8')
  child.stdio[4].on('data',chunk=>{
    buffer+=chunk
    while(true){
      let i=buffer.indexOf('\0')
      if(i<0)break
      const msg=JSON.parse(buffer.slice(0,i));buffer=buffer.slice(i+1)
      const p=msg.params
      if(callbacks.has(msg.id)){
        const {resolve,reject,method}=callbacks.get(msg.id);callbacks.delete(msg.id)
        if(msg.error)reject(Error('图表浏览器无法执行 '+method+'。'))
        else resolve(msg.result)
      }else if(msg.method==='Target.attachedToTarget')attach(p).catch(()=>{exception=true})
      else if(msg.method==='Page.screencastFrame')stream?.frame?.(p)
      else if(msg.method==='Page.fileChooserOpened'||msg.method==='Inspector.targetCrashed'){
        blocked=true
        stream?.end('不支持打开本地文件或未能保持图表运行。')
      }
      else if(msg.method==='Runtime.executionContextCreated'&&p.context.auxData?.isDefault)
        contexts.set(p.context.auxData.frameId,p.context.id)
      else if(msg.method==='Runtime.executionContextsCleared')contexts.clear()
      else if(msg.method==='Runtime.exceptionThrown'){exception=true;stream?.end('图表脚本运行出错。')}
      else if(msg.method==='Fetch.requestPaused'){
        blocked=true
        stream?.end('图表试图访问外部资源。请使用独立片段或本地 Plot。')
        api('Fetch.failRequest',{requestId:p.requestId,errorReason:'BlockedByClient'},msg.sessionId).catch(()=>{})
      }else if(msg.method==='Page.javascriptDialogOpening')
        api('Page.handleJavaScriptDialog',{accept:false}).catch(()=>{})
    }
  })
  const evaluate=async(expression,contextId)=>{
    const r=await api('Runtime.evaluate',{expression,contextId:contextId==='child'?undefined:contextId,
      returnByValue:true,awaitPromise:true,timeout:3500},contextId==='child'?frameSession:sessionId)
    if(r.exceptionDetails)fail('图表脚本、选择器或按钮无效。仅支持本地可独立运行的图表。')
    return r.result.value
  }
  try {
    const {targetId}=await api('Target.createTarget',{url:'data:text/html,<title>board</title>'})
    sessionId=(await api('Target.attachToTarget',{targetId,flatten:true})).sessionId
    await api('Browser.setDownloadBehavior',{behavior:'deny'},null)
    await api('Runtime.enable');await protect(sessionId)
    await api('Target.setAutoAttach',{autoAttach:true,waitForDebuggerOnStart:true,flatten:true,filter:[{type:'iframe'}]})
    await api('Emulation.setDeviceMetricsOverride',{width:stream?width:width+32,height:stream?options.height:1620,deviceScaleFactor:scale,mobile:false})
    const {frameTree:{frame}}=await api('Page.getFrameTree')
    await api('Page.setDocumentContent',{frameId:frame.id,html:doc.page})
    let ctx
    for(let i=0;i<70;i++) {
      await delay(45)
      const sub=(await api('Page.getFrameTree')).frameTree.childFrames?.find(f=>f.frame.url==='about:srcdoc')
      ctx=childReady?'child':sub && contexts.get(sub.frame.id)
      if(ctx&&await evaluate('location.href==="about:srcdoc" && document.readyState==="complete" && !!document.body',ctx)) break
      ctx=undefined
    }
    if(!ctx)fail('未找到本地图表画布。')
    if(stream){
      const run=expr=>evaluate(expr,ctx)
      await run('document.fonts.ready.then(()=>new Promise(ok=>requestAnimationFrame(()=>{window.dispatchEvent(new Event("resize"));requestAnimationFrame(()=>ok(1))})))')
      await delay(settle)
      if(exception||blocked)fail(stream.error||'图表脚本或依赖不受支持。')
      return await streamView({stream,api,run,options,doc,ready:()=>clearTimeout(timer)})
    }
  } finally {
    const exit=closed?Promise.resolve():once(child,'exit').catch(()=>{})
    if(!closed)api('Browser.close',{},null).catch(()=>{})
    const deadline=setTimeout(()=>{if(!closed)child.kill()},2200)
    await exit;clearTimeout(deadline);clearTimeout(timer)
    try{rmSync(dir,{recursive:true,force:true,maxRetries:6,retryDelay:120})}catch{}
  }
}
if(process.argv.includes('--live')){
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity})
  const queue=lines[Symbol.asyncIterator]()
  let resolve
  const stream={queue,stopped:new Promise(ok=>{resolve=ok}),end(error){
    if(stream.ended)return
    stream.ended=true;stream.error=error;resolve()
  }}
  lines.on('close',()=>stream.end())
  process.stdout.on('error',()=>stream.end())
  try{
    const input=await queue.next()
    if(input.done||input.value.length>2800000)fail('图表请求无效或过大。')
    await render(JSON.parse(input.value),stream)
    if(stream.error)fail(stream.error)
  }catch(e){
    process.stdout.write(JSON.stringify({error:String(e.message||'图表不可用。').slice(0,240)})+'\n')
    process.exitCode=1
  }finally{lines.close();process.stdin.destroy()}
}
