#!/usr/bin/env python3
"""Analyze fresh d50 trace. All byte coverage uses content_range and delivered pack ranges."""
import collections, glob, json, pathlib, re, sys
ROOT=pathlib.Path(__file__).resolve().parents[4]; H=pathlib.Path('/home/masis/.cache/zvec-grep')
DATA=pathlib.Path(sys.argv[1]) if len(sys.argv)>1 else H/'l3-h1-delivery-20261130/raw'
OUTPUT=pathlib.Path(sys.argv[2]) if len(sys.argv)>2 else pathlib.Path(__file__).with_name('analysis.recomputed.json')
BYTE=re.compile(r'start_byte_offset: (\d+), end_byte_offset: (\d+)')
BENCH=[('v31',H/'rag-narrow-recall-20261127/benchmark-v3.1.json'),('B64',H/'rag-blind-b64-20261127/batch.json'),('H1',H/'rag-answerability-20261128/benchmark-holdout.json'),('H2',H/'rag-answerability-20261128/benchmark-holdout2.json'),('H3',H/'rag-answerability-20261128/benchmark-holdout3.json')]
gold={}
for cohort,p in BENCH:
 d=json.load(open(p)); cases=d['cases'] if isinstance(d,dict) else d
 for c in cases: gold[f'{cohort}-{c["id"]}']=[(r['path'],s['content_start_byte_offset'],s['content_end_byte_offset']) for r in (c.get('source_refs') or []) for s in (r.get('spans') or [])]
def merge(xs):
 out=[]
 for a,b in sorted((int(a),int(b)) for a,b in xs if int(b)>int(a)):
  if out and a<=out[-1][1]: out[-1]=(out[-1][0],max(out[-1][1],b))
  else: out.append((a,b))
 return out
def sub(xs,ys):
 out=[]
 for a,b in merge(xs):
  parts=[(a,b)]
  for c,d in merge(ys):
   new=[]
   for x,y in parts:
    if d<=x or c>=y: new.append((x,y)); continue
    if c>x:new.append((x,min(c,y)))
    if d<y:new.append((max(d,x),y))
   parts=new
  out.extend(parts)
 return merge(out)
def inter(xs,ys):
 out=[]
 for a,b in merge(xs):
  for c,d in merge(ys):
   lo=max(a,c); hi=min(b,d)
   if hi>lo:out.append((lo,hi))
 return merge(out)
def ln(xs):return sum(b-a for a,b in merge(xs))
def parse_range(s):
 m=BYTE.search(s or '')
 return (int(m.group(1)),int(m.group(2))) if m else None
rows=[]; errors=[]; agg=collections.Counter(); delta=collections.Counter(); range_delta_by_case=[]
for dump in sorted((DATA/'dumps').glob('*.jsonl')):
 key=dump.stem; cand=collections.defaultdict(list); selected=[]
 for line in open(dump):
  try:r=json.loads(line)
  except Exception:continue
  if r.get('stage')=='context_group_items':
   rg=parse_range(r.get('content_range'))
   if rg:cand[(r.get('path'),r.get('fragment_id'))].append(rg)
  elif r.get('stage')=='context_selected':
   rg=parse_range(r.get('content_range'))
   if rg:selected.append({'path':r.get('path'),'fid':r.get('fragment_id'),'range':rg,'rank':r.get('rank')})
 candpath=collections.defaultdict(list)
 for (p,_),rs in cand.items():candpath[p].extend(rs)
 selpath=collections.defaultdict(list); selid=collections.defaultdict(list)
 for s in selected:selpath[s['path']].append(s['range']);selid[(s['path'],s['fid'])].append(s['range'])
 pack=json.load(open(DATA/'packs'/f'{key}.pack.json')); packpath=collections.defaultdict(list)
 for it in pack.get('items',[]):
  rr=it['range'];packpath[it['relative_path']].append((rr['start_byte_offset'],rr['end_byte_offset']))
 canon=lambda x:sorted((int(a),int(b)) for a,b in x)
 for p in set(selpath)|set(packpath):
  if canon(selpath[p])!=canon(packpath[p]):errors.append((key,p,'selected content_range != pack ranges',len(selpath[p]),len(packpath[p])))
 row=collections.Counter(); delta_case=collections.Counter()
 for p,a,b in gold.get(key,[]):
  if b<=a:continue
  g=[(a,b)]; c=inter(g,candpath[p]); s=inter(g,selpath[p]); q=inter(g,packpath[p])
  row['spans']+=1; row['gold_bytes']+=b-a
  row['candidate_covered']+=ln(c); row['selected_covered']+=ln(s); row['pack_covered']+=ln(q)
  row['not_in_candidate']+=ln(sub(g,c)); row['candidate_not_selected']+=ln(sub(c,s)); row['selected_not_packed']+=ln(sub(s,q))
  row['candidate_and_selected']+=ln(inter(c,s)); row['selected_outside_candidate']+=ln(sub(s,c)); row['neither_candidate_nor_selected']+=ln(sub(g,merge(c+s)))
  if ln(sub(g,c))==0:row['candidate_full']+=1
  if ln(sub(g,s))==0:row['selected_full']+=1
  if ln(sub(g,q))==0:row['pack_full']+=1
 # Compare each candidate identity's source range with its final selected range.
 # This is descriptive only; it cannot identify whether selector or overlay caused the difference.
 grouped=collections.defaultdict(list)
 for s in selected:grouped[(s['path'],s['fid'])].append(s)
 ordered=sorted(selected,key=lambda x:x['rank'] if isinstance(x['rank'],int) else 10**9)
 first_rank={ident:min((s['rank'] for s in ss if isinstance(s['rank'],int)),default=10**9) for ident,ss in grouped.items()}
 for ident,ss in grouped.items():
  p,fid=ident; original=merge(cand.get(ident,[])); final=merge([s['range'] for s in ss]); removed=sub(original,final)
  if not removed:continue
  prior=[s for s in ordered if s['path']==p and isinstance(s['rank'],int) and s['rank']<first_rank[ident]]
  for gp,ga,gb in gold.get(key,[]):
   if gp!=p:continue
   rg=inter([(ga,gb)],removed)
   for x,y in rg:
    cover=inter([(x,y)],[s['range'] for s in prior])
    delta['same_identity_range_delta_gold_instances']+=y-x; delta_case['same_identity_range_delta_gold_instances']+=y-x
    delta['covered_by_earlier_final_selected']+=ln(cover); delta_case['covered_by_earlier_final_selected']+=ln(cover)
    delta['uncovered_by_earlier_final_selected']+=ln(sub([(x,y)],cover)); delta_case['uncovered_by_earlier_final_selected']+=ln(sub([(x,y)],cover))
    # assign covered bytes to first prior item; whether that item itself overlaps any gold span
    for a,b in cover:
     cuts={a,b}
     for u in prior:
      ua,ub=u['range']
      if ua<b and ub>a:
       cuts.add(max(a,ua)); cuts.add(min(b,ub))
     points=sorted(cuts)
     for lo,hi in zip(points,points[1:]):
      if hi<=lo:continue
      culprit=next((u for u in prior if u['range'][0]<=lo and u['range'][1]>=hi),None)
      isgold=culprit and any(p2==p and culprit['range'][0]<gb2 and culprit['range'][1]>ga2 for p2,ga2,gb2 in gold.get(key,[]))
      category='first_prior_gold_bearing_item' if isgold else 'first_prior_not_gold_bearing_item'
      delta[category]+=hi-lo; delta_case[category]+=hi-lo
      category='first_prior_direct_file_cover' if culprit and culprit['fid'] is None else 'first_prior_fragment_cover'
      delta[category]+=hi-lo; delta_case[category]+=hi-lo
 row['selected_items']=len(selected); row['selected_bytes']=sum(b-a for ss in selected for a,b in [ss['range']])
 row['pack_items']=len(pack.get('items',[])); row['direct_file_skipped_items']=pack.get('deduplicated',0)
 agg.update(row);rows.append({'case':key,**row}); range_delta_by_case.append({'case':key,**delta_case})
print('cases',len(rows),'trace-pack mismatches',len(errors))
if errors:print('mismatch examples',errors[:5])
print('coverage',dict(agg));print('same-identity range-delta retention',dict(delta))
json.dump({'per_case':rows,'aggregate':dict(agg),'range_delta_retention':dict(delta),'range_delta_by_case':range_delta_by_case,'mismatches':errors},open(OUTPUT,'w'),indent=1)
if errors:sys.exit(2)
if len(rows)!=240:sys.exit(3)
print('L3_ANALYSIS_OK')
