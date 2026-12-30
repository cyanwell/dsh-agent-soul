"""Finite, checkpointed DeepSeek answer sweep. No original text from plugins,
original historical conversations, answer keys or bench labels are submitted.
Supply only manifests and sealed synthetic histories from generate.mjs."""
import sys,os,sqlite3,json,re,requests,random,threading,time,hashlib,concurrent.futures,collections,unicodedata
from pathlib import Path
from answering import MODEL,HOST,RULE,request
HERE=Path(__file__).resolve().parent
spec=json.loads((HERE/'protocol.json').read_text('utf8'))
def sha(x):
    return hashlib.sha256(x.encode() if isinstance(x,str) else x).hexdigest()
def canon(x):
    return json.dumps(x,ensure_ascii=False,separators=(',',':'))
def read_only(folder,name):
    assert name in ('queries','documents')
    s=(folder/(name+'.jsonl')).read_bytes().replace(b'\r\n',b'\n')
    assert sha(s)==spec['hashes'][name]
    return {x['id']:x for x in map(json.loads,s.decode().splitlines())}
def init_database(file):
    db=sqlite3.connect(file,timeout=45)
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=NORMAL')
    db.execute('PRAGMA busy_timeout=42000')
    db.executescript('''
    CREATE TABLE IF NOT EXISTS responses (
     sig TEXT PRIMARY KEY, question TEXT NOT NULL, lane TEXT NOT NULL, prediction TEXT,
     batch TEXT NOT NULL, parse TEXT NOT NULL, position INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS calls (
     batch TEXT PRIMARY KEY, lane TEXT NOT NULL, returned TEXT NOT NULL, input INTEGER NOT NULL, output INTEGER NOT NULL,
     elapsed INTEGER NOT NULL, finish TEXT NOT NULL, sent INTEGER NOT NULL, ts INTEGER NOT NULL,
     rule TEXT NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS tasks (
     lane TEXT NOT NULL, arm TEXT NOT NULL, q TEXT NOT NULL, sig TEXT NOT NULL,
     PRIMARY KEY(lane,arm,q)
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS trials (
     lane TEXT NOT NULL, arm TEXT NOT NULL, manifest TEXT NOT NULL, PRIMARY KEY(lane,arm)
    ) WITHOUT ROWID;
    ''')
    return db
def prepare(work,lane,arms,db,source_lane=None,model=MODEL):
    source_lane=source_lane or lane
    queries=read_only(work/'corpus','queries')
    documents=read_only(work/'corpus','documents')
    assert lane in ('shared','local','actual') and source_lane in ('shared','local')
    cfg=json.loads((work/'vec'/source_lane/'encoder.json').read_text('utf8'))
    assert cfg['source']==spec['hashes']
    already={x[0] for x in db.execute('SELECT sig FROM responses WHERE lane=?',(lane,))}
    rule=sha(canon([spec['schema'],RULE,lane,model]))
    unique={}
    for arm in arms:
        assert arm in spec['activeArms']+spec['additionalModes']
        path=work/('windows' if lane=='actual' else 'results')/source_lane/arm
        seen=set()
        hashes=[]
        refs=[]
        for i in range(100):
            data=(path/('%03d.json'%i)).read_bytes()
            obj=json.loads(data)
            assert obj['source']==spec['hashes'] and obj['lane']==source_lane and obj['arm']==arm and obj['room']==i
            assert obj['model']==cfg['sha256'] and len(obj['results'])==100
            if lane=='actual':
                assert arm=='echo_preview2' and obj.get('retrieval')=='echo-native-window-adaptive'
            hashes.append(sha(canon([[q,ids] for q,ids,_ in obj['results']])))
            for q,ids,_ in obj['results']:
                assert q in queries and q not in seen
                seen.add(q)
                item=queries[q]
                assert len(ids)<=6 and len(ids)==len(set(ids))
                rows=sorted((documents[p] for p in ids),key=lambda x:x['order'])
                assert all(p['scope']==item['scope'] and len(p['text'])<=160 for p in rows)
                # Chronological order erases rank as a cue and keeps event order.
                # Both the evidence text and query are reconstructed from the locked corpus.
                blob={'q':item['query'],'e':[[p['order'],p['text']] for p in rows]}
                key=sha(canon([rule,q,blob]))
                refs.append((lane,arm,q,key))
                if key not in already and key not in unique:
                    unique[key]=(q,item['scope'],blob)
        assert len(seen)==10000
        trialHash=sha(canon([rule,hashes]))
        with db:
            db.execute('INSERT OR IGNORE INTO trials VALUES(?,?,?)',(lane,arm,trialHash))
            assert db.execute('SELECT manifest FROM trials WHERE lane=? AND arm=?',(lane,arm)).fetchone()[0]==trialHash,'changed retrieval output'
            db.executemany('INSERT OR IGNORE INTO tasks VALUES(?,?,?,?)',refs)
        print('SEALED',lane,arm,'questions',len(seen),'unique pending',len(unique),flush=True)
    return unique,rule
def batches(pending,size):
    byroom=collections.defaultdict(list)
    for sig,(q,w,x)in pending.items():byroom[w].append((sig,q,w,x))
    rng=random.Random(11082026)
    for group in byroom.values():rng.shuffle(group)
    while byroom:
        order=list(byroom);rng.shuffle(order);order.sort(key=lambda x:-len(byroom[x]))
        chosen=[]
        for w in order[:size]:
            chosen.append(byroom[w].pop())
            if not byroom[w]:del byroom[w]
        assert len(set(r[2] for r in chosen))==len(chosen)
        yield chosen
def parse(raw,n):
    rows={}
    for line in raw.splitlines():
        m=re.fullmatch(r'\s*(?:ID\s*)?(\d{1,2})(?:[.、:：)\]）\-]|\s)+\s*(.*?)\s*',line,re.I)
        if not m:continue
        k=int(m[1]);v=m[2].strip()
        if not (1<=k<=n):continue
        if k in rows:rows[k]=('', 'duplicate')
        elif not v or len(v)>160:rows[k]=('','bad-length')
        else:rows[k]=(v,'parsed')
    return [rows.get(k,('','missing')) for k in range(1,n+1)]
def collect(work,lane,arms,credential,*,source_lane=None,model=MODEL,temperature=0,reasoning=None,workers=4,width=15,limit=None):
    assert 1<=workers<=6 and 1<=width<=18
    assert credential and len(credential)>14
    base=work/'answers';base.mkdir(exist_ok=True)
    db=init_database(base/'responses.sqlite')
    unique,rule=prepare(work,lane,arms,db,source_lane,model)
    todo=len(unique)
    print('QUEUE',lane,len(arms),todo,'max parallel',workers,'width',width,flush=True)
    local=threading.local()
    stop=threading.Event()
    def perform(rows):
        if not getattr(local,'session',None):
            local.session=requests.Session()
        payload=[x[-1] for x in rows]
        # Backpressure applies to each independent worker. A temporary network
        # outage can last minutes and must never become a scored blank answer.
        for i in range(24):
            if stop.is_set():return None
            try:rec=request(payload,credential,local.session,model,temperature,reasoning)
            except (requests.RequestException,TimeoutError) as exc:
                rec={'error':type(exc).__name__}
            err=rec.get('error')
            if not err:
                if rec['returned'] not in (['deepseek-flash','deepseek-v4.1-flash'] if model==MODEL else ['gpt-6.3-astra','gpt-6.3','gpt-6.3-astra-2026-12-01']):
                    stop.set();return {'error':'unexpected_model'}
                if model==MODEL and rec['reasoning']:
                    stop.set();return {'error':'unexpected_reasoning'}
                return rec
            if err in ('http_400','http_401','http_402','http_403','http_404','http_413','http_422'):
                stop.set();return {'error':err+'_'+rec.get('category','unknown')}
            if i in (2,6,10,15,21):print('transport retry',err,i+1,flush=True)
            delay=min(20,(2**min(4,i))*(2 if err=='http_429' else .32))+random.random()*.6
            if err=='http_429' and rec.get('after','').isdigit():delay=max(delay,min(120,int(rec['after'])))
            stop.wait(delay)
        stop.set()
        return {'error':'connection-retries-exhausted'}
    start=time.monotonic();sent=0;answered=0;parsed=0;inp=0;out=0;errors=[]
    generator=iter(batches(unique,width))
    cap=limit if limit is not None else 10**8
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        futures={}
        while True:
            while not stop.is_set() and len(futures)<workers and sent<cap:
                data=next(generator,None)
                if data is None:break
                futures[pool.submit(perform,data)]=data;sent+=1
            if not futures:break
            done,_=concurrent.futures.wait(futures,return_when=concurrent.futures.FIRST_COMPLETED)
            for f in done:
                chunk=futures.pop(f);res=f.result()
                if res is None:continue
                if res.get('error'):
                    errors.append(res['error']);print('STOP',res['error'],flush=True);stop.set();continue
                batch=sha(canon([r[0]for r in chunk]))
                results=parse(res['text'],len(chunk))
                with db:
                    db.execute('INSERT INTO calls VALUES(?,?,?,?,?,?,?,?,?,?)',(batch,lane,res['returned'],res['in'],res['out'],res['latencyMs'],str(res['finish']),len(chunk),int(time.time()),rule))
                    db.executemany('INSERT INTO responses VALUES(?,?,?,?,?,?,?)',[(v[0],v[1],lane,pred,batch,status,k) for k,(v,(pred,status)) in enumerate(zip(chunk,results),1)])
                answered+=len(chunk);parsed+=sum(status=='parsed' for _,status in results)
                inp+=res['in'];out+=res['out']
                if answered<=width*4 or answered%(width*30)==0 or answered==todo:
                    print('WORK',lane,answered,'of',todo,'parsed',parsed,'tokens',inp,out,'seconds',round(time.monotonic()-start,2),flush=True)
    print('DONE',lane,answered,'of',todo,'parsed',parsed,'in',inp,'out',out,'errors',errors,flush=True)
    db.close()
    if errors:sys.exit(2)
if __name__=='__main__':
    work=Path(sys.argv[1])
    lane=sys.argv[2]
    if not __debug__ or lane not in ('shared','local') or not HOST:
        raise ValueError('Use standard Python and explicitly configure the evaluation endpoint')
    collect(work,lane,sys.argv[3].split(','),os.environ['BENCH_DEEPSEEK_KEY'].strip(),workers=int(sys.argv[4]),width=15,limit=int(sys.argv[5]) if len(sys.argv)>5 else None)
