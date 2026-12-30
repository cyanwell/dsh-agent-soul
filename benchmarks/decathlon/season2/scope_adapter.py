"""Hermes Scope Recall, native capture and retrieval with its VectorPort.
The plugin receives the same normalized document/query vectors as other arms."""
import sys,types,time,datetime
import numpy as np
def create_retriever(work,arm,docs,queries,dim,tmp,guards):
    repo=work/'thirdparty'/'scope-recall-hermes'
    if 'scope_recall' not in sys.modules:
        ns=types.ModuleType('scope_recall');ns.__path__=[str(repo)];ns.__package__='scope_recall'
        sys.modules['scope_recall']=ns
    from scope_recall.contracts import InstanceBinding,TrustedContext
    from scope_recall.core import MemoryCore,CoreConfig
    from scope_recall.core.retrieval import CandidateRef,AUTOMATIC_PACKET_BUDGET_UNITS
    from scope_recall.core.recall_policy import SPACE_ID
    from dataclasses import replace
    sc=docs[0]['scope']
    binding=InstanceBinding('TEST-agent','TEST-installation',tmp/'TEST-relay',frozenset({sc}),True)
    viewer=TrustedContext(binding,'review',frozenset({sc}),'human_direct')
    clockNow=(datetime.datetime.fromisoformat(docs[-1]['timestamp'].replace('Z','+00:00'))+datetime.timedelta(minutes=1)).isoformat().replace('+00:00','Z')
    class Clock:
        def monotonic(self):return time.monotonic()
        def utc_now(self):return clockNow
    class Vectors:
        matrix=np.asarray([d['vector']for d in docs],dtype=np.float32)
        lookup={q['query']:np.asarray(q['vector'],dtype=np.float32) for q in queries}
        calls=0
        def search(self,context,*,limit,remaining_seconds):
            self.calls+=1
            scores=self.matrix@self.lookup[context.query]
            order=np.argsort(-scores,kind='stable')[:limit]
            return tuple(CandidateRef('event',refs[i],1,'vector',vector_id='p'+str(i),embedding_space=SPACE_ID,vector_score=float(scores[i])) for i in order)
    vectors=Vectors() if arm.endswith('_hybrid') else None
    core=MemoryCore(CoreConfig(binding),clock=Clock())
    core.initialize()
    from scope_recall.core.recall_log_writer import close_writers
    def close():
        if not close_writers(tmp,timeout=20):raise RuntimeError('diagnostic writer still busy')
    guards.callback(close)
    refs=[];mapping={}
    for d in docs:
        event=dict(protocol_version='1.1',source_event_key=d['id'],source_revision=1,origin='human_direct',
            role='user',content=d['text'],occurred_at=d['timestamp'],recorded_at=d['timestamp'],time_precision='instant',capture_state='complete',evidence_refs=[])
        receipt=core.record_event(replace(viewer,session_id=d['session']),event,scope_id=sc,remaining_seconds=10)
        assert receipt.durability=='persisted',receipt.durability
        first=receipt.event_refs[0].ref;refs.append(first);mapping[first]=d['id']
    core.recall_pipeline.vector_port=vectors
    def recall(q):
        req=dict(protocol_version='1.1',request_id=q['id'],query=q['query'],mode='current',max_items=6,budget_tokens=AUTOMATIC_PACKET_BUDGET_UNITS)
        res=core.recall(viewer,req,deadline_seconds=5)
        if q is queries[-1] and vectors and not vectors.calls:raise RuntimeError('No vector searches ran')
        return [mapping[x.ref]for x in res.items]
    return recall
