"""Fate v3: delivered coverage from PACK items (post overlap-clip), reachability from candidate WINDOWS."""
import json,glob,re,collections,os
H='/home/masis/.cache/zvec-grep'; W='/home/masis/src/zvec-grep/.tmp/e13peek/dumps'
ENT=re.compile(r'byte_offset: (\d+)'); REL=re.compile(r'start_offset: (\d+), end_offset: (\d+)')
win={}
for f in glob.glob(W+'/*.jsonl'):
    key=os.path.basename(f)[:-6]
    for line in open(f):
        if '"stage":"ranked"' not in line: continue
        r=json.loads(line); er=[int(x) for x in ENT.findall(r.get('entity_range') or '')]
        if len(er)<2: continue
        es=er[0]; fr=r.get('fragment_range') or 'Full'
        if fr=='Full': ws,we=es,er[1]
        else:
            m=REL.search(fr)
            ws,we=(es+int(m.group(1)),es+int(m.group(2))) if m else (es,er[1])
        win[(key,r['fragment_id'])]=(ws,we)
BENCH=[('v31',f'{H}/rag-narrow-recall-20261127/benchmark-v3.1.json'),('B64',f'{H}/rag-blind-b64-20261127/batch.json'),
       ('H1',f'{H}/rag-answerability-20261128/benchmark-holdout.json'),('H2',f'{H}/rag-answerability-20261128/benchmark-holdout2.json'),
       ('H3',f'{H}/rag-answerability-20261128/benchmark-holdout3.json')]
gold={}
for coh,p in BENCH:
    d=json.load(open(p)); cs=d['cases'] if isinstance(d,dict) else d
    for c in cs: gold[f"{coh}-{c['id']}"]=[(r['path'],s['content_start_byte_offset'],s['content_end_byte_offset'])
        for r in (c.get('source_refs') or []) for s in (r.get('spans') or [])]
def merge(iv):
    out=[]
    for x,y in sorted(iv):
        if out and x<=out[-1][1]: out[-1]=(out[-1][0],max(out[-1][1],y))
        else: out.append((x,y))
    return out
def cov(iv,a,b): return sum(max(0,min(b,y)-max(a,x)) for x,y in merge(iv))
PACK=H+'/profile-baseline-20261129/arm-fragment'
rows=[]
for f in sorted(glob.glob(PACK+'/*/pack.json')):
    key=f.split('/')[-2]
    pk=json.load(open(f)); by=collections.defaultdict(list)
    for it in pk.get('items',[]):
        r=it['range']; by[it['relative_path']].append((r['start_byte_offset'],r['end_byte_offset']))
    comp=f'{H}/fate-trace-20261129/compact/{key}.json'
    d=json.load(open(comp)); cands=d['gci']; ceil=max((s['rank'] for s in d['sel']),default=0)
    for i,(path,a,b) in enumerate(gold.get(key,[])):
        tot=b-a
        if tot<=0: continue
        c=cov(by.get(path,[]),a,b)
        if c>=tot: rows.append({'case':key,'i':i,'cls':'full','lost':0}); continue
        reach=[]
        for g in cands:
            if g['path']!=path: continue
            w=win.get((key,g['fid']))
            if w and min(w[1],b)>max(w[0],a): reach.append(g['rank'])
        cls='no-window' if not reach else ('in-ceiling' if min(reach)<=ceil else 'outside-slice')
        rows.append({'case':key,'i':i,'cls':cls,'lost':tot-c,'path':path,'a':a,'b':b})
cnt=collections.Counter(r['cls'] for r in rows); byt=collections.Counter()
for r in rows: byt[r['cls']]+=r['lost']
print('classes',dict(cnt),'lost',dict(byt))
order=[r for r in rows if r['cls'] in ('in-ceiling','outside-slice')]
near=[r for r in order if r['lost']<=26]; mat=[r for r in order if r['lost']>26]
print('orderable',len(order),sum(r['lost'] for r in order),'| near',len(near),sum(r['lost'] for r in near),'| material',len(mat),sum(r['lost'] for r in mat))
print('material cases', len({r['case'] for r in mat}))
json.dump({'rows':rows,'counts':dict(cnt),'lost_bytes':dict(byt),
           'material':{'spans':len(mat),'bytes':sum(r['lost'] for r in mat),'cases':sorted({r['case'] for r in mat})}}, open('/home/masis/src/zvec-grep/.tmp/fate-v3.json','w'))
