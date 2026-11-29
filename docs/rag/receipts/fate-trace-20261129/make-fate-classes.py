"""Machine-readable fate table for both depths (no prose)."""
import json, glob, collections
H='/home/masis/.cache/zvec-grep'
BENCH=[('v31',f'{H}/rag-narrow-recall-20261127/benchmark-v3.1.json'),
       ('B64',f'{H}/rag-blind-b64-20261127/batch.json'),
       ('H1',f'{H}/rag-answerability-20261128/benchmark-holdout.json'),
       ('H2',f'{H}/rag-answerability-20261128/benchmark-holdout2.json'),
       ('H3',f'{H}/rag-answerability-20261128/benchmark-holdout3.json')]
gold={}
for coh,p in BENCH:
    d=json.load(open(p)); cs=d['cases'] if isinstance(d,dict) else d
    for c in cs:
        gold[f"{coh}-{c['id']}"]=[(r['path'],s['content_start_byte_offset'],s['content_end_byte_offset'])
            for r in (c.get('source_refs') or []) for s in (r.get('spans') or [])]
def merge(iv):
    out=[]
    for x,y in sorted(iv):
        if out and x<=out[-1][1]: out[-1]=(out[-1][0],max(out[-1][1],y))
        else: out.append((x,y))
    return out
def cov(iv,a,b): return sum(max(0,min(b,y)-max(a,x)) for x,y in merge(iv))
out={}
for tag,dirn in (('d50','compact'),('d200','compact200')):
    per=[]; cnt=collections.Counter()
    for f in sorted(glob.glob(f'{dirn}/*.json')):
        d=json.load(open(f)); key=d['key']
        if tag=='d50' and not d.get('pack_sha_match'): continue
        by=collections.defaultdict(list)
        for s in d['sel']: by[s['path']].append((s['a'],s['b']))
        ceil=max((s['rank'] for s in d['sel']), default=0)
        for i,(path,a,b) in enumerate(gold.get(key,[])):
            tot=b-a
            if tot<=0: continue
            c=cov(by.get(path,[]),a,b)
            if c>=tot: cls='full'
            else:
                cands=[g for g in d['gci'] if g['path']==path and min(b,g['b'])>max(a,g['a'])]
                cls='no-window' if not cands else ('in-ceiling' if min(x['rank'] for x in cands)<=ceil else 'outside-slice')
            cnt[cls]+=1
            per.append({'case':key,'span':i,'path':path,'a':a,'b':b,'class':cls,'lost':max(0,tot-c),'ceiling':ceil})
    out[tag]={'counts':dict(cnt),'spans':per,'total':sum(cnt.values())}
json.dump(out, open('/home/masis/src/zvec-grep/docs/rag/receipts/fate-trace-20261129/fate-classes.json','w'), indent=0)
for tag in out: print(tag, out[tag]['counts'], 'total', out[tag]['total'])
