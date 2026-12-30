"""Raw-message and source-reference track for Memory Brain."""
import sys,datetime
def create_retriever(work,arm,docs,queries,dim,tmp,guards):
    base=work/'thirdparty'/'memory-brain'
    if str(base) not in sys.path:sys.path.insert(0,str(base))
    from xiaojiu_brain.storage import Store
    from xiaojiu_brain.retrieval import Retriever
    db=Store(str(tmp/'memory.sqlite'));guards.callback(db.close)
    mapping={}; owner=docs[0]['scope']
    asof=datetime.datetime.fromisoformat(docs[-1]['timestamp'].replace('Z','+00:00')).timestamp()+60
    class Encoder:
        model='relay-encoder-'+str(dim)
        cache={q['query']:q['vector']for q in queries}
        def embed_many(self,items):return [self.cache[t] for t in items]
    enc=None if arm.endswith('_lexical') else Encoder()
    for d in docs:
        row=db.ingest(owner,d['session'],d['id'],'user',d['text'],recorded_at=d['timestamp'],metadata={'skip_derivation':True})
        assert row['accepted']
        for key in row['document_ids']:
            mapping[key]=d['id']
            if enc: db.set_vector(owner,key,d['vector'],enc.model)
    engine=Retriever(db,embedder=enc,allow_cross_conversation=True)
    def recall(q):
        x=engine.recall(owner,None,q['query'],token_budget=1200,as_of=asof,automatic=arm.endswith('_auto'))
        if enc and any('embed' in str(t) or 'vector' in str(t) for t in x.get('degraded',[])):raise RuntimeError('vector route unavailable')
        return [mapping[r['document_id']] for r in x['evidence']]
    return recall
