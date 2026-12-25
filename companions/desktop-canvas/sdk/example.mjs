/** Receive exactly one pending input. The example never requests screen pixels or sends data elsewhere. */
import {status,take} from './canvas.mjs'
import {setTimeout as delay} from 'node:timers/promises'
if(!(await status()).pending){
  console.log('先在桌面输入框选择「外接宿主」，开启后发送一条演练消息。')
  process.exit(0)
}
const board=await take()
const {geometry}=await board.beginOutput()
if(!geometry.muted&&!geometry.cleared){
  const chosen=geometry.library.preferred_theme || 'river'
  const result=await board.draw({
    theme:chosen,
    pieces:[
      {id:'view',size:[218,218],min_scale:.68,max_busy:.1,part:{type:'image',src:'@scene',radius:18}},
      {id:'sign',size:[218,66],max_busy:.15,ink:[{op:'write',text:'你好 Canvas',path:'pen',x:8,y:8,size:28,cps:8}]}
    ],
    reply:{id:'body',size:[424,216],max_busy:.3,reading:{start:'first'}}
  })
  if(!result.cleared){
    await board.text('**画层已连接**\n\n',{cps:18})
    await delay(160)
    await board.text('宿主已收到本轮输入。本示例只使用当前屏幕的几何信息。',{cps:30})
    if(result.placed?.some(part=>part.id==='body')){
      await board.theme('body',chosen,{themeFrame:'bay.frame'})
    }
  }
}
await board.finish()
console.log('Desktop Canvas · done')
