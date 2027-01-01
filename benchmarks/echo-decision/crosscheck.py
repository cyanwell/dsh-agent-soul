"""Independent check using sets and rational arithmetic. Input files are local."""
from collections import Counter, defaultdict
from fractions import Fraction as F
from hashlib import sha256
from itertools import combinations
from pathlib import Path
import csv
import json
import sys

if not __debug__:
    raise RuntimeError("Do not disable assertions")
base, report = map(Path, sys.argv[1:3])
def read(p):
    return json.loads(p.read_bytes())
def records(n):
    return [json.loads(z) for z in (base/n).read_bytes().splitlines() if z]
def table(name, fields):
    with (report/name).open(encoding="utf-8", newline="") as f:
        rows=list(csv.DictReader(f))
    ans={tuple(row[k] for k in fields):row for row in rows}
    assert len(rows)==len(ans)
    return ans
for name, digest in read(report/'inputs.json').items():
    assert sha256((base/name).read_bytes()).hexdigest()==digest
board=read(base/'standings/board.json')
pairs=table('pairs.csv',['lane','a','b'])
directed=table('directed.csv',['lane','primary','extra'])
assert len(pairs)==600 and len(directed)==1200
key={r['id']:r for r in records('judge.jsonl')}
qs=records('queries.jsonl')
n=len(qs)
assert n==10000
docs={(z['scope'],z['order']):z['id'] for z in records('documents.jsonl')}
cells={k:defaultdict(set) for k in ('dimlang','room','roomdim')}
truth=[]
for i,q in enumerate(qs):
    a=key[q['id']]
    truth.append(list(map(set,[a['required'],*a.get('alternatives',[])])))
    cells['dimlang'][a['dimension'],a['lang']].add(i)
    cells['room'][q['scope']].add(i)
    cells['roomdim'][q['scope'],a['dimension']].add(i)
def close(x,y):
    assert abs(float(x)-float(y))<1e-12, (x,y)
systems=sorted(r['id'] for r in board['systems'] if r['group']=='main')
for lane in ['shared','local']:
    ok,records_order,records_set,empty={},{},{},{}
    total=Counter()
    for name in systems:
        log=read(base/'standings'/lane/(name+'.json'))
        hits=set()
        for i,(rows,flag,_) in enumerate(log):
            got={docs[qs[i]['scope'],v] for v in rows}
            # Proof groups are sets of original handles, not absolute positions.
            full=any(s<=got for s in truth[i])
            assert flag==full
            if full: hits.add(i)
        ok[name]=hits
        records_order[name]=[tuple(r[0]) for r in log]
        records_set[name]=[frozenset(r[0]) for r in log]
        empty[name]={i for i,r in enumerate(log) if not r[0]}
    for a,b in combinations(systems,2):
        x,y=ok[a],ok[b]
        row=pairs[lane,a,b]
        assert list(map(int,[row['n11'],row['n10'],row['n01'],row['n00']]))==[
            len(x&y),len(x-y),len(y-x),n-len(x|y)]
        for field,lists in [('eqOrd',records_order),('eqSet',records_set)]:
            assert int(row[field])==sum(p==q for p,q in zip(lists[a],lists[b],strict=True))
        assert int(row['eqEmpty'])==len(empty[a]&empty[b])
        actual=F(len(x|y),n)
        guessed=1-F(len(x)-n,n)*F(len(y)-n,n)
        gap=guessed-actual
        for k,t in [('any',actual),('indAny',guessed),('cov',gap),('abs',abs(gap)),
                ('probBoth',F(len(x&y),n)),('indBoth',F(len(x)*len(y),n*n))]:
            close(row[k],t)
            total[k]+=t
        for g,part in cells.items():
            # Reconstruct the conditional chance of missing both lists.
            errors=F()
            for bucket in part.values():
                m=len(bucket)
                errors+=F(len(bucket-x)*len(bucket-y),n*m)
            w=1-errors-actual
            close(row[g+'Within'],w)
            close(row[g+'Between'],gap-w)
            total[g+'Within']+=w
            total[g+'Between']+=gap-w
        for u,v in [(a,b),(b,a)]:
            d=directed[lane,u,v]
            lo=F(len(ok[v]-ok[u]),n)
            hi=F((n-len(ok[u]))*len(ok[v]),n*n)
            close(d['extraWhole'],lo);close(d['predicted'],hi)
            close(d['signedError'],hi-lo);close(d['switchLength'],abs(hi-lo))
            # Integral of the loss over the interval where the decisions differ.
            loss=abs((hi*hi-lo*lo)/2-lo*(hi-lo))
            close(d['normalizedRegret'],loss)
            total['regret']+=loss/2
    result=read(report/'summary.json')['lanes'][lane]
    for k,val in total.items():
        field=result['normalizedRegret'] if k=='regret' else result['values'][k]
        close(field['mean'],val/300)
    print(lane, 'n=250000, pairs=300, ordered=600, exact mean gap=',total['cov']/300,
          'within room and dimension=',total['roomdimWithin']/300, 'PASS')
