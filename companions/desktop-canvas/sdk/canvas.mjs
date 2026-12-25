/** Local, explicit Windows adapter. No session IDs, screenshots or text are placed on the command line. */
import {spawn} from 'node:child_process'
import {existsSync} from 'node:fs'
import {dirname,join} from 'node:path'
import {fileURLToPath} from 'node:url'
const root=fileURLToPath(new URL('../',import.meta.url))
const cli=join(root,'app','canvas_client.py')
const local=join(root,'.venv','Scripts','python.exe')
const python=process.env.CANVAS_PYTHONW ? join(dirname(process.env.CANVAS_PYTHONW),'python.exe') :
             existsSync(local) ? local : 'python.exe'

function rpc(op,turn=null,args={}){
  const data=Buffer.from(JSON.stringify({op,turn,args}))
  if(data.length>3350000)throw Error('A Canvas request is limited to 3.35 MB')
  return new Promise((resolve,reject)=>{
    const child=spawn(python,['-I','-B','-X','utf8',cli],{cwd:root,windowsHide:true,stdio:['pipe','pipe','ignore']})
    const chunks=[]
    let size=0
    const guard=setTimeout(()=>{child.kill();reject(Error('Canvas timeout. Check the current page before continuing.'))},45000)
    child.once('error',e=>{clearTimeout(guard);reject(e)})
    child.stdout.on('data',buf=>{
      size+=buf.length
      if(size>66000000){child.kill();return reject(Error('Canvas response limit exceeded'))}
      chunks.push(buf)
    })
    child.once('close',code=>{
      clearTimeout(guard)
      try{
        if(code!==0)throw Error('Windows adapter unavailable. Run check.cmd first.')
        const reply=JSON.parse(Buffer.concat(chunks).toString('utf8'))
        if(!reply.ok)throw Error(reply.error)
        resolve(reply.result)
      }catch(error){reject(error)}
    })
    child.stdin.on('error',()=>{})
    child.stdin.end(data)
  })
}

export const status=()=>rpc('status')
export async function take(){
  const {turn,...request}=await rpc('take')
  let serial=Promise.resolve()
  let done=false
  function call(op,args){
    if(done)throw Error('Turn closed')
    if(op==='finish')done=true
    const next=serial.then(()=>rpc(op,turn,args))
    serial=next.catch(()=>{})
    return next
  }
  return {
    request,
    check:()=>call('check'),
    beginOutput:({image=false}={})=>call('begin_output',{image}),
    draw:layout=>call('surface_draw',layout),
    change:actions=>call('surface_change',{actions}),
    theme:(id,theme,images={})=>call('surface_change',{actions:[{op:'theme',id,theme,images}]}),
    resize:(id,layout)=>call('surface_change',{actions:[{op:'reflow',id,layout}]}),
    text:(text,{messageId='body',phase='answer',cps=0,complete=false}={})=>
      call('text',{text,message_id:messageId,phase,cps,complete}),
    finish:()=>call('finish')
  }
}
