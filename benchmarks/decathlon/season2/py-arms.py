"""Offline Python runners, scope isolation is applied before any plugin call."""
import os, sys, json, time, hashlib, pathlib, socket, io, contextlib, traceback, logging
from pathlib import Path
import numpy as np
HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent.parent/'v4'/'cn-ecosystem'))
os.environ['MEM0_TELEMETRY']='False'
os.environ['POSTHOG_DISABLED']='true'
os.environ['DO_NOT_TRACK']='1'
os.environ['HF_HUB_OFFLINE']='1'
def offline(event,args):
    if event=='socket.connect':
        dst=args[1]
        if isinstance(dst,tuple) and dst[0] not in ('127.0.0.1','::1','localhost'):raise OSError('external connection disabled')
sys.addaudithook(offline)
import python_cn_bridge as catalog
def forbid(*a,**kw):raise ValueError("no synthetic vector fallback allowed")
catalog.base_bridge.fallback_deterministic_vec=forbid
spec=json.loads((HERE/'protocol.json').read_text('utf8'))
def load(inp,kind):
    raw=(inp/(kind+'.jsonl')).read_bytes().replace(b'\r\n',b'\n')
    assert hashlib.sha256(raw).hexdigest()==spec['hashes'][kind]
    return [json.loads(s)for s in raw.decode().splitlines()]
def run():
    work=Path(sys.argv[1])
    lane=sys.argv[2]
    wanted=sys.argv[3].split(',')
    count=int(sys.argv[4])
    trial=sys.argv[5]
    assert lane in ('shared','local') and 1<=count<=100
    inp=work/'corpus'
    docs,queries=load(inp,'documents'),load(inp,'queries')
    dest=work/trial/lane
    dest.mkdir(exist_ok=True,parents=True)
    enc=work/'vec'/lane
    profile=json.loads((enc/'encoder.json').read_text('utf8'))
    assert profile['source']==spec['hashes']
    dim=profile['dim']
    def rows(k,src,n,i):
        matrix=np.fromfile(enc/(k+'-%03d.f32'%i),dtype='<f4').reshape(n,dim)
        assert np.isfinite(matrix).all() and np.all(np.abs(np.linalg.norm(matrix,axis=1)-1)<.025)
        return [{**w,'vector':vec.tolist(),**({'topK':6} if k=='queries' else {})} for w,vec in zip(src[i*n:(i+1)*n],matrix)]
    for arm in wanted:
        try:
            out=dest/arm
            out.mkdir(exist_ok=True)
            start=time.time()
            for i in range(count):
                output=out/('%03d.json'%i)
                if output.exists():continue
                d=rows('documents',docs,150,i)
                q=rows('queries',queries,100,i)
                assert len({x['scope'] for x in d+q})==1
                docids={x['id'] for x in d}
                inputs={'command':'evaluate_retrieval','dimension':dim,'documents':d,'queries':q,'arms':[arm],'track':'blind','defaultTopK':6,'scopeMode':'scoped_to_target_doc'}
                with contextlib.redirect_stdout(io.StringIO()):
                    if arm in ('synapsevault_tier0','synapsevault_tier1_bge','scope_recall_lexical','scope_recall_hybrid','memory_brain_lexical','memory_brain_hybrid','memory_brain_auto'):
                        from external_plugins import run_external
                        results=run_external(work,arm,d,q,dim)
                    else:results=catalog.handle_request(inputs)['arms'][arm]
                assert 'error' not in results,str(results.get('error',''))[:200]
                rowmap={v['queryId']:v for v in results['results']}
                assert len(rowmap)==len(q)==len(results['results'])
                found=[]
                for query in q:
                    v=rowmap[query['id']];ids=[h['id']for h in v['hits']]
                    assert len(ids)<=6 and len(set(ids))==len(ids) and all(x in docids for x in ids)
                    found.append([query['id'],ids,round(float(v.get('latencyMs',0)),4)])
                summary={'arm':arm,'lane':lane,'room':i,'source':profile['source'],'model':profile['sha256'],'indexMs':results.get('indexMs'),'elapsedMs':results.get('elapsedMs'),'results':found}
                tmp=out/('%03d.tmp'%i)
                tmp.write_text(json.dumps(summary,separators=(',',':'),ensure_ascii=False),encoding='utf8')
                tmp.replace(output)
                if i==0 or (i+1)%5==0: print(arm,lane,i+1,'nonempty',sum(bool(z[1])for z in found),'elapsed',round(time.time()-start,1),flush=True)
            print('COMPLETE',arm,lane,count,flush=True)
        except Exception as e:
            print('ERROR',arm,lane,type(e).__name__,str(e)[:220],flush=True)
            traceback.print_exc()
if __name__=='__main__':run()
