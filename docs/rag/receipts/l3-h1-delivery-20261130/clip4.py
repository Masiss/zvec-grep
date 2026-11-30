"""L3/h1 with byte sets (simple and auditable). Control: |gold∩pre−post| must equal 20 525 B."""
import json,glob,collections
H='/home/masis/.cache/zvec-grep'
BENCH=[('v31',f'{H}/rag-narrow-recall-20261127/benchmark-v3.1.json'),('B64',f'{H}/rag-blind-b64-20261127/batch.json'),
       ('H1',f'{H}/rag-answerability-20261128/benchmark-holdout.json'),('H2',f'{H}/rag-answerability-20261128/benchmark-holdout2.json'),
       ('H3',f'{H}/rag-answerability-20261128/benchmark-holdout3.json')]
gold={}
for coh,p in BENCH:
    d=json.load(open(p)); cs=d['cases'] if isinstance(d,dict) else d
    for c in cs: gold[f"{coh}-{c['id']}"]=[(r['path'],s['content_start_byte_offset'],s['content_end_byte_offset'])
        for r in (c.get('source_refs') or []) for s in (r.get('spans') or [])]
PACK=H+'/profile-baseline-20261129/arm-fragment'
tot=0; cls=collections.Counter(); percase=collections.Counter(); examples=[]
for f in sorted(glob.glob(PACK+'/*/pack.json')):
    key=f.split('/')[-2]
    pk=json.load(open(f)); items=pk.get('items',[])
    d=json.load(open(f'{H}/fate-trace-20261129/compact/{key}.json'))
    pre=collections.defaultdict(set); post=collections.defaultdict(list)
    for s in d['sel']: pre[s['path']].update(range(s['a'],s['b']))
    for it in items:
        r=it['range']; post[it['relative_path']].append((r['start_byte_offset'],r['end_byte_offset']))
    for path,a,b in gold.get(key,[]):
        g=set(range(a,b))
        pre_c=pre.get(path,set())
        post_items=post.get(path,[])
        post_c=set()
        for x,y in post_items: post_c.update(range(x,y))
        lost=(g & pre_c) - post_c
        if not lost: continue
        tot+=len(lost); percase[key]+=len(lost)
        for byte in lost:
            culprits=[(x,y) for x,y in post_items if x<=byte<y]
            if not culprits: cls['lost_to_budget']+=1; continue
            x,y=culprits[0]
            isg=any(path==p and min(y,gb)>max(x,ga) for p,ga,gb in gold.get(key,[]))
            cls['clipped_culprit_gold' if isg else 'clipped_culprit_nongold']+=1
        if len(lost)>500: examples.append((key,path,len(lost)))
print('gold bytes pre-covered but not delivered:',tot)
print(dict(cls))
print('cases',len(percase),'top',sorted(examples,key=lambda x:-x[2])[:4])
json.dump({'total':tot,'split':dict(cls),'cases':len(percase)}, open('/home/masis/src/zvec-grep/.tmp/clip4.json','w'),indent=1)
