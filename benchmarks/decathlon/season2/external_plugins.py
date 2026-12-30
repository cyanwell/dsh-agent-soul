"""Optional open-source plugins. Only the selected implementation is imported."""
from pathlib import Path
import sys,os,time,tempfile,array,json,contextlib,hashlib
def run_external(work,arm,docs,queries,dim):
    start=time.perf_counter()
    with tempfile.TemporaryDirectory(prefix="decathlon-") as scratch,contextlib.ExitStack() as guards:
        if arm.startswith("synapsevault"):
            root=Path(os.environ['BENCH_EXTERNAL_REPOS'])/'SynapseVault'
            if str(root) not in sys.path:sys.path.insert(0,str(root))
            from llm_memory.core.store import MemoryStore
            from llm_memory.core.retrieval import AdaptiveRetriever
            from llm_memory.core.vector_cache import logical_embedding_fingerprint
            class Provider:
                def __init__(self):
                    self.dim=dim
                    enc=json.loads((work/'vec'/('shared' if dim==512 else 'local')/'encoder.json').read_text())
                    self.model=enc['model']
                    self._fingerprint=logical_embedding_fingerprint(model_name=self.model,model_sha256=enc['sha256'],dim=dim,pooling=enc['pooling'],norm='l2')
                    self.v={d['text']:d['vector'] for d in docs}
                    self.q={d['query']:d['vector'] for d in queries}
                def embed_documents(self,texts):return [array.array('f',self.v[x])for x in texts]
                def embed_query(self,text):return array.array('f',self.q[text])
                @property
                def fingerprint(self):return self._fingerprint
            p=Provider() if arm!='synapsevault_tier0' else None
            store=MemoryStore(Path(scratch)/'index.sqlite')
            if callable(getattr(store,'close',None)):guards.callback(store.close)
            mapping={};vectors=[]
            for d in docs:
                rec=store.add_memory(d['text'],kind='episode',scope='personal',session_ref=d['id'],source_client='benchmark',machine='synthetic')
                k=int(rec['id'])
                mapping[k]=d['id']
                if p:vectors.append({'memory_id':k,'content_version':int(rec.get('version') or 1),'fingerprint':p.fingerprint,'vector':d['vector']})
            assert len(mapping)==len(docs)
            if p:store.vectors.save_batch(vectors,lambda x:x)
            engine=AdaptiveRetriever(store,embedding_provider=p)
            def recall(q):
                value=engine.search(q['query'],scope='personal',include_personal=True,limit=6,mmr=True,skip_small_talk=False,adaptive=True,deadline_ms=750)
                return [mapping[int(h['id'])]for h in value['results']]
        elif arm.startswith('memory_brain'):
            from brain_adapter import create_retriever
            recall=create_retriever(work,arm,docs,queries,dim,Path(scratch),guards)
        elif arm.startswith('scope_recall'):
            from scope_adapter import create_retriever
            recall=create_retriever(work,arm,docs,queries,dim,Path(scratch),guards)
        else:raise ValueError(arm)
        indexms=(time.perf_counter()-start)*1000;results=[]
        for q in queries:
            t=time.perf_counter()
            ids=list(dict.fromkeys(recall(q)))[:6]
            results.append({'queryId':q['id'],'hits':[{'id':hid} for hid in ids],'latencyMs':round((time.perf_counter()-t)*1000,3)})
        return {'results':results,'indexMs':round(indexms,2),'elapsedMs':round((time.perf_counter()-start)*1000,2)}
