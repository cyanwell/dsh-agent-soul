import {memoryOverview,inspectEvidence,compareMemoryTrials} from '../../memory/echo-hub.mjs';
import {inspectLocalKit} from '../../harness/wanwo-kit.mjs';
import {evaluateTrialBlocks} from '../../harness/wanwo-trials.mjs';
import {reviewEvolution,workflow} from '../../harness/wanwo-workflow.mjs';

export function createEchoWorkspaceRoute({ports,auth,isLoopbackReq,readBody,json,workspace:project}){
  return async function workspace(req,res,url){
    const send=(code,data)=>json(res,code,data,{'Cache-Control':'no-store'});
    if(!isLoopbackReq(req))return send(403,{ok:false,code:'LOOPBACK_ONLY'});
    if(url.searchParams.has('token')||!auth.okHeaderOnly(req))return send(401,{ok:false,code:'HEADER_TOKEN_REQUIRED'});
    if(req.method==='GET'){
      if(url.searchParams.get('workflow')==='1'){
        return send(200,{ok:true,project:await inspectLocalKit(project?.()),modules:workflow.catalog,groups:workflow.groups,steps:workflow.nodes.map(n=>({
          id:n.id,title:n.title,kind:n.kind,gate:!!workflow.rules[n.id]})),
          roles:workflow.roles.map(r=>({id:r.id,name:r.name})),version:workflow.protocol,grantsPermission:false});
      }
      return send(200,{ok:true,...memoryOverview(ports())});
    }
    if(req.method!=='POST')return send(405,{ok:false,code:'METHOD_NOT_ALLOWED'});
    try{
      const data=await readBody(req,{maxBytes:96*1024});
      if(data?.action==='inspect')return send(200,{ok:true,report:inspectEvidence(data)});
      if(data?.action==='study')return send(200,{ok:true,report:evaluateTrialBlocks(data)});
      if(data?.action==='compare')return send(200,{ok:true,report:compareMemoryTrials(data,reviewEvolution)});
      return send(400,{ok:false,code:'UNKNOWN_ACTION'});
    }catch(e){
      return send((e?.statusCode??e?.status)===413?413:400,{ok:false,code:'INVALID_SAMPLE'});
    }
  };
}
