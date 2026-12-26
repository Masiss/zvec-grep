#!/usr/bin/env python3
"""Analyze 0146 ABBA arms; host conditions are reported as telemetry, never a gate."""
from __future__ import annotations
import hashlib, json, re
from pathlib import Path

ROOT=Path(__file__).resolve().parent
EXPECTED_BIN='bce022df6af92ff0db9469e50ebce3e705922456bd521ab74550c64fea739dfe'
EXPECTED_SDK={
 'baseline':'c5f6d8ee2c129d1281b27f31b55974c2d6a0f80f9d6d46707f80928d6f95467f',
 'candidate':'db7eb58fb704ac221d0745b11c749fe7687b436f9cf734b01274b7dda2969e11',
}
TAGS=['pair16-baseline','pair16-candidate','pair17-candidate','pair17-baseline']
METRICS=['mutation_to_mcp_reply_wall_ms','mcp_wall_ms','index_commit_ms','index_streaming_ms','index_optimize_ms','index_optimize_files_ms','index_flush_fragments_ms','index_flush_scalars_ms','index_forced_seal_fragments_ms','index_forced_build_fragment_indexes_ms','index_forced_seal_scalars_ms','index_forced_build_scalar_indexes_ms','process_write_bytes','pss_kb','rss_kb','swap_kb','inventory_net_growth_bytes']

def load(path): return json.loads(path.read_text())
def sha(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def psi(snapshot):
 out={}
 for name in ('cpu','io','memory'):
  text=snapshot.get('pressure_'+name, snapshot.get('pressure',{}).get(name,''))
  m=re.search(r'^some .*?avg10=([0-9.]+)', str(text), re.M)
  out[name]=float(m.group(1)) if m else None
 return out

def analyze(tag):
 p=ROOT/tag
 out={'tag':tag,'status':(p/'runner.status').read_text().strip() if (p/'runner.status').exists() else 'missing','runtime_maps':{},'operations':[],'host_telemetry':[]}
 if not (p/'config.json').exists():
  out['error']='config.json missing';return out
 cfg=load(p/'config.json');out['config']={k:cfg.get(k) for k in ('run_label','binary','binary_sha256','sdk','sdk_sha256','model','device','preserve_unselected_writer')}
 arm='candidate' if cfg.get('preserve_unselected_writer') else 'baseline'
 out['expected_identity']={'arm':arm,'binary_sha256':EXPECTED_BIN,'sdk_sha256':EXPECTED_SDK[arm]}
 out['binary_hash_ok']=cfg.get('binary_sha256')==EXPECTED_BIN
 out['sdk_hash_ok']=cfg.get('sdk_sha256')==EXPECTED_SDK[arm]
 for path in sorted(p.glob('*loaded-native-libraries.txt')):
  text=path.read_text(errors='replace'); expected=cfg.get('sdk','')
  expected=str(Path(expected)/'libzvec_c_api.so') if Path(expected).is_dir() else expected
  out['runtime_maps'][path.name]={'expected_path':expected,'expected_path_seen':expected in text,'text':text}
  out['sdk_hash_ok'] &= expected in text
 if (p/'model-source.json').exists() and (p/'model-copy.json').exists():
  src=load(p/'model-source.json');copy=load(p/'model-copy.json')
  payload=lambda manifest:{x['path']:(x['bytes'],x['sha256']) for x in manifest['files'] if not x['path'].endswith('.complete')}
  src_payload=payload(src);copy_payload=payload(copy)
  out['model_payload_sha']=hashlib.sha256(json.dumps(src_payload,sort_keys=True).encode()).hexdigest()
  out['model_payload_match']=src_payload==copy_payload
  out['runtime_completion_marker']={x['path']:{'source_bytes':x['bytes'],'source_sha256':x['sha256'],'copy_bytes':next((y['bytes'] for y in copy['files'] if y['path']==x['path']),None),'copy_sha256':next((y['sha256'] for y in copy['files'] if y['path']==x['path']),None)} for x in src['files'] if x['path'].endswith('.complete')}
 if (p/'large-4300.operations.json').exists():
  for op in load(p/'large-4300.operations.json'):
   if op.get('operation') not in ('initial','add','modify','delete'): continue
   row={'operation':op['operation']}
   for key in ('mutation_to_mcp_reply_wall_ms',): row[key]=op.get(key)
   result=load(p/op['result_file']);row['mcp_wall_ms']=result.get('mcp_wall_seconds',0)*1000
   timing={x['name']:x['duration_micros']/1000 for x in result.get('result',{}).get('timings',[])}
   for key in ('index_commit','index_streaming','index_optimize','index_optimize_files','index_flush_fragments','index_flush_scalars','index_forced_seal_fragments','index_forced_build_fragment_indexes','index_forced_seal_scalars','index_forced_build_scalar_indexes'):
    row[key+'_ms']=timing.get(key)
   before=op.get('process_before_mutation',{});after=op.get('process_after_quiet',{})
   row['process_write_bytes']=after.get('io',{}).get('write_bytes',0)-before.get('io',{}).get('write_bytes',0)
   sm=after.get('smaps_kb',{})
   for key in ('Pss','Rss','Swap'): row[{'Pss':'pss_kb','Rss':'rss_kb','Swap':'swap_kb'}[key]]=sm.get(key)
   row['inventory_net_growth_bytes']=result.get('index_inventory_delta',{}).get('net_size_delta_bytes')
   source=(op.get('mutation') or {}).get('source_manifest') or {}
   row['source_manifest_sha']=hashlib.sha256(json.dumps(source,sort_keys=True).encode()).hexdigest()
   out['operations'].append(row)
 for fname in ('large-4300.live-query-canaries.json','large-4300.post-restart-query-canaries.json'):
  if (p/fname).exists():
   data=load(p/fname)
   out.setdefault('canaries',{})[fname]={k:v.get('expected_text_present')==v.get('expected_present') for k,v in data.items() if isinstance(v,dict) and 'expected_present' in v}
 for path in sorted(p.glob('*.json')):
  if path.name in ('config.json',) or not ('host-' in path.name or 'host-before' in path.name or 'host-after' in path.name): continue
  try:d=load(path)
  except Exception:continue
  if isinstance(d,dict) and 'top_processes' in d:
   lines=d.get('top_processes','');lines=lines if isinstance(lines,list) else str(lines).splitlines()
   out['host_telemetry'].append({'file':path.name,'loadavg':d.get('loadavg'),'psi_avg10':psi(d),'top_processes':lines[:12]})
 return out

runs=[analyze(t) for t in TAGS]
by={x['tag']:x for x in runs}
pairs=[]
for pair,base,cand in [('pair16','pair16-baseline','pair16-candidate'),('pair17','pair17-baseline','pair17-candidate')]:
 b=by[base];c=by[cand];deltas={}
 for op_name in ('initial','add','modify','delete'):
  br=next((x for x in b['operations'] if x['operation']==op_name),None);cr=next((x for x in c['operations'] if x['operation']==op_name),None)
  if br and cr:
   deltas[op_name]={m:(cr.get(m)-br.get(m) if isinstance(cr.get(m),(int,float)) and isinstance(br.get(m),(int,float)) else None) for m in METRICS}
   deltas[op_name]['same_source_manifest']=cr.get('source_manifest_sha')==br.get('source_manifest_sha')
 pairs.append({'pair':pair,'order':[base,cand],'candidate_minus_baseline':deltas})
summary={
 'receipt':'0147-current-stack-abba-20261226',
 'execution_policy':'No host/PSI/competitor gate; resource and process state is telemetry only.',
 'arms':runs,'pairs':pairs,
 'identity_all_ok':all(x.get('binary_hash_ok') and x.get('sdk_hash_ok') for x in runs),
 'models_match':all(x.get('model_payload_match',False) for x in runs),
 'query_canaries_all_pass':all(all(v.values()) for x in runs for v in x.get('canaries',{}).values()),
}
(ROOT/'analysis.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps({'identity_all_ok':summary['identity_all_ok'],'models_match':summary['models_match'],'query_canaries_all_pass':summary['query_canaries_all_pass'],'pairs':pairs},indent=2))
