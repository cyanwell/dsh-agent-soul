// Bound parallel auditors across sessions. Only data already available to
// the local caller crosses this boundary. No app credentials, LLM or store.
import {Worker, isMainThread} from 'node:worker_threads';

let running=0;
const notReady=reason=>({skipped:reason});
export async function runCompactionJob(payload,signal) {
  if(signal?.aborted)return notReady('compaction-cancelled');
  if(!isMainThread || (process.permission && !process.permission.has('worker')))return null;
  if(running>=2)return notReady('compaction-worker-busy');
  const ms=Number(payload.checkpointOpts?.auditDeadlineMs);
  const timeout=Number.isSafeInteger(ms)&&ms>0?Math.min(ms,60000):20000;
  const started=performance.now();
  running++;
  let worker=null,alarm,listener;
  try{
    try {
      worker=new Worker(new URL('./compaction-worker.mjs',import.meta.url),{
        workerData:payload,execArgv:[],
        env:{AGENT_SOUL_HUANQI_FIDELITY_GATE:process.env.AGENT_SOUL_HUANQI_FIDELITY_GATE||''},
        resourceLimits:{maxOldGenerationSizeMb:256,maxYoungGenerationSizeMb:32},
      });
    }catch(e){
      // A custom callback must execute in the main isolate. Never drop it.
      if(e?.name==='DataCloneError'||e?.code==='ERR_ACCESS_DENIED')return null;
      return notReady('compaction-worker-unavailable');
    }
    const result=await new Promise(resolve=>{
      const fail=code=>resolve(notReady(code));
      listener=()=>fail('compaction-cancelled');
      signal?.addEventListener?.('abort',listener,{once:true});
      worker.once('error',()=>fail('compaction-worker-failed'));
      worker.once('exit',()=>fail('compaction-worker-exited'));
      worker.once('message',resolve);
      alarm=setTimeout(()=>fail('compaction-worker-timeout'),timeout);
      if(signal?.aborted)listener();
    });
    if(signal?.aborted)return notReady('compaction-cancelled');
    return {...result,workerMs:Math.round(performance.now()-started)};
  } finally {
    clearTimeout(alarm);
    if(listener)signal?.removeEventListener?.('abort',listener);
    try {if(worker)await worker.terminate()} catch { /* worker may already have closed */ }
    running--;
  }
}
