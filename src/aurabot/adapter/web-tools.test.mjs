import {test} from 'node:test'
import assert from 'node:assert/strict'
import {makeWebTool,webStats} from './web-tools.mjs'
import {diagnostics} from './web-panel.mjs'
import {createSocialSafeToolView} from './native-runtime.mjs'
import {createServer} from 'node:http'

test('QQ approved search, short cache, source-bound refs and isolated vision',async t=>{
 const original=globalThis.fetch
 t.after(()=>{globalThis.fetch=original})
 let calls=0
 globalThis.fetch=async()=>{calls++;return new Response('<div class="result"><a class="result__a" href="https://example.org/a">test</a><div class="result__snippet">snippet</div></div>')}
 const tool=makeWebTool({scope:'chat-A',page:async url=>({ok:true,url,text:'test body'})})
 const view=createSocialSafeToolView({}, {qq_web_search:tool},{approvedExtraCapabilities:{qq_web_search:true}})
 const args={query:'private-test-query'}
 const hit=await view.execute('qq_web_search',args)
 assert.ok(hit.ok)
 assert.equal((await tool.execute(args)).cached,true)
 assert.equal(calls,1)
 const ref=hit.results[0].ref
 const other=makeWebTool({scope:'chat-B'})
 assert.equal((await other.execute({action:'read',ref})).ok,false)
 assert.ok((await other.execute(args)).ok)
 assert.equal(calls,2)
 assert.match((await tool.execute({action:'read',ref})).content,/test body/)
 assert.equal((await tool.execute({action:'read',ref:'https://localhost'})).ok,false)
 assert.ok(!JSON.stringify(webStats()).includes(args.query))
 const img=makeWebTool({
  search:async()=>({ok:true,results:[
   {url:'https://example.org/1',imageUrl:'https://example.org/429.png'},
   {url:'https://example.org/2',imageUrl:'https://example.org/a.png'}
  ]}),
  image:async url=>url.includes('429')?{ok:false,error:'HTTP 429'}:{ok:true,dataUrl:'test-image'},
  vision:async data=>data==='test-image'?'角色描述':''
 })
 const imgRefs=(await img.execute({action:'images',query:'test'})).results.map(x=>x.ref)
 // 第一张图 429 失败不应消耗看图次数，换第二张应成功，成功后第三次才触发每轮上限
 assert.equal((await img.execute({action:'vision',ref:imgRefs[0]})).ok,false)
 assert.match((await img.execute({action:'vision',ref:imgRefs[1]})).content,/角色描述/)
 assert.equal((await img.execute({action:'vision',ref:imgRefs[1]})).ok,false)
})
test('diagnostic panel is local read-only and excludes keywords',async t=>{
 const server=createServer((req,res)=>diagnostics(req,res,req.url==='/web-diagnostics'))
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve))
 t.after(()=>server.close())
 const base='http://127.0.0.1:'+server.address().port
 const html=await (await fetch(base+'/web-diagnostics')).text()
 assert.match(html,/联网诊断/)
 assert.doesNotMatch(html,/private-test-query/)
 assert.equal((await fetch(base)).status,403)
 assert.equal((await fetch(base+'/web-diagnostics',{method:'POST'})).status,403)
})

