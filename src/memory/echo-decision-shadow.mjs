// Research-only, in-process API. No endpoints, no model tools, no default activation.
// Only a trusted host may provision the executable, snapshot reader and typed inputs.
import { spawn } from 'node:child_process';
import path from 'node:path';

const schema = 'echo-decision/1';
const capIn = 8 * 1024 * 1024;
const capOut = 512 * 1024 + 1;
const bits = { shadow: true, applied: false, grantsPermission: false, automaticDelivery: false };
const failure = error => ({ schema, ok: false, error, ...bits });
const opaque = x => typeof x === 'string' && /^[a-zA-Z0-9_.:-]{1,80}$/.test(x);
const same = (a,b) => a && b && a.scope === b.scope && a.policy === b.policy && a.epoch === b.epoch;

function runLocal(binary, bytes, ms) {
  return new Promise(resolve => {
    // Avoid leaking credentials, proxy settings, model configuration or a store path.
    const env = {};
    if (process.platform === 'win32') {
      for (const k of ['SystemRoot','WINDIR']) if (process.env[k]) env[k]=process.env[k];
    }
    const child = spawn(binary, ['--echo-decision'], {
      shell:false, windowsHide:true, env, cwd:path.dirname(binary), stdio:['pipe','pipe','ignore']
    });
    let done=false, length=0;
    const chunks=[];
    const finish=(data=null)=>{
      if (done) return;
      done=true;
      clearTimeout(timer);
      if (child.exitCode===null && child.signalCode===null) child.kill();
      resolve(data);
    };
    const timer=setTimeout(()=>finish(),ms);
    child.on('error',()=>finish());
    child.stdin.on('error',()=>finish());
    child.stdout.on('error',()=>finish());
    child.stdout.on('data',chunk=>{
      length+=chunk.length;
      if(length>capOut) return finish();
      chunks.push(chunk);
    });
    child.once('close',code=>{
      if(code!==0 || !length || length>capOut) return finish();
      try { finish(JSON.parse(Buffer.concat(chunks).toString('utf8'))); }
      catch { finish(); }
    });
    child.stdin.end(bytes);
  });
}

// currentStamp must synchronously reflect ALL relevant ledger, ACL, binding and
// price changes. An unavailable stamp leaves ordinary recall alone and disables
// review. No query, text, session, trace id or returned pointer enters stdin.
export function createDecisionShadow(config) {
  if (!config || typeof config.currentStamp !== 'function' ||
      typeof config.kernelPath !== 'string' || !path.isAbsolute(config.kernelPath) ||
      /[\r\n\0]/.test(config.kernelPath) ||
      (process.platform==='win32' && (!/^[A-Za-z]:[\\/]/.test(config.kernelPath) ||
           !/\.exe$/i.test(config.kernelPath)))) {
    throw new TypeError('ECHO_DECISION_HOST_REQUIRED');
  }
  const { currentStamp, kernelPath }=config;
  const timeoutMs=config.timeoutMs??5000;
  if(!Number.isSafeInteger(timeoutMs)||timeoutMs<1||timeoutMs>30000)
    throw new TypeError('ECHO_DECISION_TIME_LIMIT');
  const latest=new Map();
  let busy=false, closed=false;
  function stamp(sessionId) {
    if (closed || typeof sessionId!=='string' || !sessionId) return null;
    try {
      const {scope,epoch,policy}=currentStamp(sessionId);
      if(opaque(scope)&&opaque(policy)&&Number.isSafeInteger(epoch)&&epoch>0)
        return Object.freeze({scope,epoch,policy});
    } catch { /* no snapshot authority */ }
    return null;
  }
  // Beginning a new recall invalidates the previous local token, even if the
  // new call fails or an older request happens to finish afterwards.
  function begin(sessionId) {
    if(closed||typeof sessionId!=='string') return null;
    latest.delete(sessionId);
    const issued=stamp(sessionId);
    if(!issued) return null;
    if(latest.size>=64) latest.delete(latest.keys().next().value);
    const ticket={sessionId,issued};
    latest.set(sessionId,ticket);
    return ticket;
  }
  function record(ticket,trace,counters) {
    if(!ticket || closed || latest.get(ticket.sessionId)!==ticket ||
      trace.sessionId!==ticket.sessionId || typeof trace.traceId!=='string' ||
      !same(ticket.issued,stamp(ticket.sessionId))) return;
    ticket.traceId=trace.traceId;
    ticket.observation=Object.freeze({
      returnedCount:Number.isSafeInteger(trace.returnedCount)?trace.returnedCount:null,
      abstained:trace.abstained===true, cacheHit:trace.cacheHit===true,
      rawCandidates:counters?.rawCandidates??null, selfEchoDropped:counters?.selfEchoDropped??null
    });
  }
  async function reviewDecision({sessionId,traceId,op,input}={}) {
    const ticket=latest.get(sessionId);
    const current=()=>{
      if(!ticket || !ticket.observation || ticket.traceId!==traceId || latest.get(sessionId)!==ticket) return false;
      if(same(ticket.issued,stamp(sessionId))) return true;
      // Once observed stale this ticket is gone, even on a later host rollback.
      if(latest.get(sessionId)===ticket) latest.delete(sessionId);
      return false;
    };
    if(!current()) return failure('STALE_RECEIPT');
    if(!['impact','screen','plan','gaps','bounds'].includes(op)||!input||typeof input!=='object'||Array.isArray(input)||
       Object.hasOwn(input,'stamp')) return failure('INVALID_INPUT');
    if(busy) return failure('REVIEW_BUSY');
    busy=true;
    try {
      // An ordinary data-only object. Force the trusted stamp after copying.
      const body=structuredClone(input);
      const bytes=Buffer.from(JSON.stringify({schema,request:{op,input:{...body,stamp:ticket.issued}}}));
      if(bytes.length>capIn) return failure('BYTE_LIMIT');
      if(!current()) return failure('STALE_RECEIPT');
      const result=await runLocal(kernelPath,bytes,timeoutMs);
      if(!current()) return failure('STALE_RECEIPT');
      if(result?.schema!==schema ||
         !Object.entries(bits).every(([k,v])=>result[k]===v)) return failure('KERNEL_UNAVAILABLE');
      if(result.ok===false && typeof result.error==='string' && /^[A-Z_]{1,70}$/.test(result.error))
        return failure(result.error);
      if(result.ok!==true || result.op!==op || !same(result.stamp,ticket.issued) ||
         !result.report || typeof result.report!=='object') return failure('INVALID_RECEIPT');
      return {schema,ok:true,...bits,op,stamp:ticket.issued,report:result.report,
        observation:ticket.observation};
    } catch {return failure('REVIEW_UNAVAILABLE');}
    finally {busy=false;}
  }
  return {begin,record,reviewDecision,clear(){latest.clear();},close(){closed=true;latest.clear();}};
}
