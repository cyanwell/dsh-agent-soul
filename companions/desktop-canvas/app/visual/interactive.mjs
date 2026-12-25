// Input and output are private anonymous pipes to the operator's desktop controller.
// The child document never receives a file path, a screen image, an RPC or a host handle.
import {setTimeout as delay} from 'node:timers/promises'
const fail=message=>{throw Error(message)}
const send=value=>process.stdout.write(JSON.stringify(value)+'\n')
const size=png=>{
  if(typeof png!=='string'||png.length>3000000)fail('图表像素过多，请缩小尺寸或减少纹理。')
  const raw=Buffer.from(png.slice(0,40),'base64')
  if(raw.toString('ascii',1,4)!=='PNG'||raw.length<24)fail('没有取得有效图像。')
  return [raw.readUInt32BE(16),raw.readUInt32BE(20)]
}
const limit=(n,min,max)=>Math.max(min,Math.min(n,max))
async function bounded(task,ms=3200) {
  let timer
  try{return await Promise.race([task,new Promise((_,reject)=>{
    timer=setTimeout(()=>reject(Error('图表暂时无法响应。')),ms)
  })])} finally{clearTimeout(timer)}
}
export async function streamView({stream,api,run,options,doc,ready}){
  const {width,height,scale=1}=options
  if(!Number.isInteger(height)||height<60||height>1100||width*height*scale*scale>2400000)
    fail('图表高度需在 60 到 1100 之间，请缩小视图。')
  const initial=await run('('+function(){
    const r=document.body.getBoundingClientRect()
    return {w:Math.ceil(Math.max(document.body.scrollWidth,r.width)),
      h:Math.ceil(Math.max(document.body.scrollHeight,r.height)),
      empty:!document.body.querySelector(':not(script,style,link,template)'),
      unfinished:!!document.querySelector('[data-visualize-await-ready]'),
      icons:!!document.querySelector('[data-lucide]:not(svg)'),
      offline:document.documentElement.dataset.offlineViolation==='1',
      policy:document.documentElement.dataset.offlineDirective,
      forbidden:!!document.querySelector('input[type=file],input[type=password],iframe,object,embed,form')}
  }.toString()+')()')
  if(stream.ended)fail(stream.error||'图表已结束。')
  if(initial.offline)fail('有内容违反离线限制，请去掉外部引用。'+(/^[a-z-]{1,35}$/.test(initial.policy)?initial.policy:''))
  if(initial.forbidden)fail('不支持文件、密码和表单提交。')
  if(initial.icons)fail('离线图表请使用内嵌图标或文字。')
  if(initial.unfinished)fail('图表初始化未完成，请核对 Plot 语法和数据。')
  if(initial.empty||initial.h<1)fail('图表没有可显示的内容，请检查高度。')
  if(initial.w>width+2||initial.h>height+2)
    fail('图表内容需要 '+initial.w+' × '+initial.h+'，请增大画面或精简内容。')
  let prev=(await api('Page.captureScreenshot',{format:'png',captureBeyondViewport:false})).data
  const [px,py]=size(prev)
  if(Math.abs(px-width*scale)>1||Math.abs(py-height*scale)>1)fail('图表像素比例无效。')
  let seq=1,down=false,pending=null,throttled=false,pressure=false
  const publish=data=>{
    if(stream.ended||data===prev)return
    const [w,h]=size(data)
    if(w!==px||h!==py)fail('图表尺寸发生变化，请固定可视区域。')
    prev=data
    pressure=!send({png:data,n:++seq})
  }
  function flush(){
    if(stream.ended||throttled||pressure||!pending)return
    const packet=pending
    pending=null;throttled=true
    try{publish(packet.data)}catch(e){stream.end(e.message);return}
    api('Page.screencastFrameAck',{sessionId:packet.sessionId}).catch(()=>stream.end('图表已关闭。'))
    setTimeout(()=>{throttled=false;flush()},42)
  }
  process.stdout.on('drain',()=>{pressure=false;flush()})
  // The compositor notifies us only when its pixels change. A slow reader cannot build an unbounded queue.
  stream.frame=p=>{
    if(pending)api('Page.screencastFrameAck',{sessionId:pending.sessionId}).catch(()=>{})
    pending=p;flush()
  }
  const script=async(event,data)=>{
    const value=JSON.stringify(data)
    if(Buffer.byteLength(value)>65536)fail('一次图表更新不得超过 64 KiB。')
    await run('window.dispatchEvent(new CustomEvent('+JSON.stringify(event)+',{detail:JSON.parse('+JSON.stringify(value)+')}))')
  }
  async function route(){
    for await(const line of stream.queue){
      if(stream.ended)return
      if(line.length>180000)fail('图表指令过大。')
      const msg=JSON.parse(line),kind=msg.kind
      if(kind==='close')return
      if(kind==='cancel'){
        if(down)await bounded(api('Input.dispatchMouseEvent',{type:'mouseReleased',x:-2,y:-2,buttons:0,button:'left',clickCount:1}))
        down=false
        continue
      }
      if(kind==='data'){
        await bounded(script('canvas:data',msg.data))
        continue
      }
      const type={down:'mousePressed',up:'mouseReleased',move:'mouseMoved',leave:'mouseMoved',wheel:'mouseWheel'}[kind]
      if(!type||!Number.isFinite(msg.x)||!Number.isFinite(msg.y))continue
      const exiting=kind==='leave'
      const x=exiting?-2:limit(msg.x*width,0,width-.5),y=exiting?-2:limit(msg.y*height,0,height-.5)
      if(kind==='down')down=true
      if(kind==='up')down=false
      const mouse={type,x,y,button:(down||kind==='up')?'left':'none',buttons:down?1:0}
      if(kind==='down'||kind==='up')mouse.clickCount=1
      if(kind==='wheel'){mouse.deltaX=0;mouse.deltaY=limit(-Number(msg.delta||0),-480,480)}
      await bounded(api('Input.dispatchMouseEvent',mouse))
    }
  }
  if(stream.ended)fail(stream.error||'图表连接已关闭。')
  send({ready:true,engine:doc.engine,plot:doc.plot,width,height,content:[initial.w,initial.h],scale,png:prev,n:1})
  await api('Page.startScreencast',{format:'png',everyNthFrame:1})
  ready()
  // Heartbeat also detects a failed or unresponsive renderer after the host has finished speaking.
  async function heartbeat(){
    while(!stream.ended){
      await delay(4500,undefined,{ref:false})
      if(stream.ended)return
      const valid=await bounded(run('location.href==="about:srcdoc"&&document.documentElement.dataset.offlineViolation!=="1"'))
      if(!valid)fail('图表访问了不可用的资源，已暂停。')
    }
  }
  try{await Promise.race([stream.stopped,route(),heartbeat()])}
  finally{stream.end()}
}
