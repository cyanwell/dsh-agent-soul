// Dedicated local channel. Normal /api/turn and its SSE wire format do not change.
import path from 'node:path';
import {createOneChat} from '../../harness/onechat.mjs';
import {inspectStep,workflow} from '../../harness/wanwo-workflow.mjs';

export function makeOneChatRoutes({store,harnessRuntime,config,loop,auth,isLoopbackReq,json,readBody,
  readonly,invalidate,workspace,kernel=()=>null}) {
  let board;
  // Workspace changes take effect on Core restart, like the underlying session store.
  const boundWorkspace=path.resolve(config.workspace||workspace||path.join(config.dataDir,'workspace'));
  function get(){
    return board??=createOneChat({
      store,harnessRuntime,workspace:boundWorkspace,
      dataDir:config.dataDir,readonly,invalidate,contextScope:kernel()?.createContextScope?.(),
      ready:()=>!!(loop?.llm && (typeof loop.llm.ready==='function'?loop.llm.ready():typeof loop.llm.chat==='function')),
    });
  }
  async function handle(req,res,url){
    const send=(code,data)=>json(res,code,data,{'Cache-Control':'no-store'});
    if(!isLoopbackReq(req))return send(403,{ok:false,code:'LOOPBACK_ONLY'});
    if(url.searchParams.has('token')||!auth.okHeaderOnly(req))return send(401,{ok:false,code:'HEADER_TOKEN_REQUIRED'});
    try{
      if(req.method==='GET'){
        const step=url.searchParams.get('step');
        if(step){
          const result=inspectStep(step);
          return result?send(200,{ok:true,step:result}):send(404,{ok:false,code:'UNKNOWN_STEP'});
        }
        const api=get();
        if(url.searchParams.get('summary')==='1')return send(200,{ok:true,summary:api.summary(),
          governance:{source:workflow.author,steps:workflow.nodes.length,connections:workflow.edges.length,
            validators:Object.keys(workflow.rules).length,externalDispatch:false,autoPublish:false}});
        if(url.searchParams.get('tick')==='1')return send(200,{ok:true,...api.tick()});
        return send(200,{ok:true,...api.snapshot(url.searchParams.get('topic')||null,
          {timeline:url.searchParams.get('timeline')==='1'})});
      }
      if(req.method!=='POST')return send(405,{ok:false,code:'METHOD_NOT_ALLOWED'});
      // Read-only previews also accept POST to keep drafts out of request URLs.
      const body=await readBody(req,{maxBytes:128*1024});
      if(!body||typeof body!=='object'||Array.isArray(body))return send(400,{ok:false,code:'INVALID_BODY'});
      if(readonly()&&!['route','preview','recommend','quotes'].includes(body.action))return send(403,{ok:false,code:'SOUL_READONLY'});
      const api=get();
      switch(body.action){
        case 'quotes':return send(200,{ok:true,...api.quotes(body)});
        case 'recommend':return send(200,{ok:true,...api.recommend(body)});
        case 'preview':return send(200,api.previewContext(body));
        case 'route': return send(200,{ok:true,route:api.route(body.text,body.topic||null)});
        case 'topic': return send(201,{ok:true,topic:api.enroll(body)});
        case 'archive': return send(200,{ok:true,...api.archive(body.topic)});
        case 'send': {
          const result=api.send(body);
          return send(result.needsChoice?200:202,{ok:true,...result});
        }
        case 'control':return send(200,{ok:true,...api.control(body)});
        default:return send(400,{ok:false,code:'UNKNOWN_ACTION'});
      }
    }catch(e){
      // No local path, raw frame or provider exception is returned here.
      if(e instanceof RangeError)return send(400,{ok:false,code:'INVALID_LIMITS'});
      const candidate=e?.statusCode??e?.status;
      const status=Number.isSafeInteger(candidate)&&candidate>=400&&candidate<=599?candidate:500;
      const code=status!==500&&/^[A-Z_]{2,48}$/.test(e?.code||'')?e.code:'ONECHAT_UNAVAILABLE';
      return send(status,{ok:false,code,error:code});
    }
  }
  return {handle,workspace:()=>boundWorkspace,summary:()=>get().summary(),close:()=>board?.close(),isRunning:id=>board?.isRunning(id)||false};
}
