"""Fate classes computed on candidate WINDOWS (fragment extent), not entity ranges.

gci in the compact dumps carries the entity range; the selector delivers the fragment window,
which inside a large entity is only a chunk. Fragment extents come from the e13 `ranked` stage
(`fragment_range`: `Full` or offsets relative to the entity start).
"""
import json, glob, re, collections, os
H='/home/masis/.cache/zvec-grep'
D='/home/masis/src/zvec-grep/.tmp/e13peek/dumps'
ENT=re.compile(r'byte_offset: (\d+)'); REL=re.compile(r'start_offset: (\d+), end_offset: (\d+)')
win={}
for f in glob.glob(D+'/*.jsonl'):
    key=os.path.basename(f)[:-6]
    for line in open(f):
        if '"stage":"ranked"' not in line: continue
        r=json.loads(line); er=[int(x) for x in ENT.findall(r.get('entity_range') or '')]
        if len(er)<2: continue
        es=er[0]; fr=r.get('fragment_range') or 'Full'
        if fr=='Full': ws,we=es,er[1]
        else:
            m=REL.search(fr)
            if m: ws,we=es+int(m.group(1)), es+int(m.group(2))
            else:
                b=[int(x) for x in ENT.findall(fr)]
                ws,we=(b[0],b[1]) if len(b)>=2 else (es,er[1])
        win[(key,r['fragment_id'])]=(ws,we)
print('windows', len(win))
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
out={}
for tag,dirn in (('d50','compact'),('d200','compact200')):
    cnt=collections.Counter(); byt=collections.Counter(); rows=[]
    for f in sorted(glob.glob(f'{dirn}/*.json')):
        d=json.load(open(f)); key=d['key']
        if tag=='d50' and not d.get('pack_sha_match'): continue
        by=collections.defaultdict(list)
        for s in d['sel']: by[s['path']].append((s['a'],s['b']))
        ceil=max((s['rank'] for s in d['sel']), default=0)
        for path,a,b in gold.get(key,[]):
            tot=b-a
            if tot<=0: continue
            c=cov(by.get(path,[]),a,b)
            if c>=tot: cnt['full']+=1; continue
            cands=[g for g in d['gci'] if g['path']==path]
            reach=[]
            for g in cands:
                w=win.get((key,g['fid']))
                if w and min(w[1],b)>max(w[0],a): reach.append((g['rank'],w))
            if not reach: cls='no-window'
            else:
                cls='in-ceiling' if min(r for r,_ in reach)<=ceil else 'outside-slice'
            cnt[cls]+=1; byt[cls]+=tot-c; rows.append({'case':key,'path':path,'a':a,'b':b,'class':cls,'lost':tot-c,'ceiling':ceil})
    out[tag]={'counts':dict(cnt),'lost_bytes':dict(byt),'total':sum(cnt.values()),'spans':rows}
    print(tag, dict(cnt), 'lost', dict(byt))
json.dump(out, open('/home/masis/src/zvec-grep/.tmp/fate-window.json','w'), indent=1)
