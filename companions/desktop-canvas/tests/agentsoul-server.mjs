// Loads the operator's unmodified AgentSoul checkout. Only model completions are simulated.
// Temporary state belongs to the test runner. Never open another AgentSoul profile.
import path from 'node:path'
import {pathToFileURL} from 'node:url'
import fs from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'
const [root,tmp]=process.argv.slice(2)
if(!path.isAbsolute(root)||!path.isAbsolute(tmp)||!fs.statSync(tmp).isDirectory()||fs.readdirSync(tmp).length) throw Error('An empty fixture root is required')
const load=file=>import(pathToFileURL(path.join(root,'src',file+'.mjs')))
const version=JSON.parse(fs.readFileSync(path.join(root,'package.json'),'utf8')).version
const {SessionStore}=await load('session/store'), {createMobileServer}=await load('chat/mobile'),
      {createChatPairing}=await load('chat/pairing'), {ToolRegistry}=await load('tools/registry'),
      {createQuestionStore}=await load('tools/ask'),{createHarnessRuntime}=await load('harness/session-runtime')
const store=new SessionStore(tmp), pairing=createChatPairing({dataDir:tmp}), tools=new ToolRegistry()
const questionStore=createQuestionStore({file:path.join(tmp,'questions.json')})
const config={dataDir:tmp,chat:{host:'127.0.0.1',port:0,auth:'pairing',remoteAcp:{enabled:true}},harness:{defaultPermissionMode:'default'}}
const runtime=createHarnessRuntime({store,tools,questionStore,config,loop:{async turn(){throw Error('No live model configured in this fixture')}}})
let runs=0
runtime.registerTurnBackend({
  id:'desktop-local-test',providerId:'acp:fixture',name:'Fixture',protocol:'acp-v1',
  listModels:()=>[{provider:'acp:fixture',providerName:'Local test',model:'canvas',label:'No network'}],
  async runTurn(ctx){
    runs++
    ctx.onEvent({kind:'delta',type:'reasoning',delta:'hidden reasoning'})
    ctx.onEvent({kind:'tool',callId:'sample',name:'sample_tool',args:{text:'hidden args'}})
    ctx.onEvent({kind:'tool_result',callId:'sample',name:'sample_tool',ok:true,content:'hidden return'})
    const body='**画层已连接**\n\n'+ctx.text
    for(const part of ['**画层','已连接**\n\n',ctx.text]){
      ctx.onEvent({kind:'delta',type:'text',delta:part})
      await delay(90)
    }
    return {ok:true,text:body,steps:1}
  }
})
const sid=store.create(path.join(tmp,'demo'),null,{}).id
const installed=runtime.setSessionModelConfig(sid,{provider:'acp:fixture',model:'canvas'})
if(!installed.ok)throw Error('Test backend rejected')
const server=createMobileServer({store,loop:null,config,pairing,harnessRuntime:runtime,questionStore})
await new Promise((res,rej)=>{server.on('error',rej);server.listen(0,'127.0.0.1',res)})
const {code}=pairing.newCode()
process.stdout.write(JSON.stringify({port:server.address().port,code,sid,version})+'\n')
process.stdin.once('end',()=>{
  server.acpWsServer?.dispose()
  server.closeAllConnections?.()
  server.close(()=>{process.stdout.write(JSON.stringify({runs})+'\n',()=>process.exit(0))})
})
process.stdin.resume()
