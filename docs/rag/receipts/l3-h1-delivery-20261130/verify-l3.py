#!/usr/bin/env python3
"""Reconcile the archived L3/h1 result and its per-case pack provenance."""
import hashlib, json, pathlib, sys
HERE=pathlib.Path(__file__).resolve().parent
analysis=json.loads((HERE/'analysis.json').read_text())
result=json.loads((HERE/'l3h1.json').read_text())
manifest=json.loads((HERE/'run-manifest.json').read_text())
checks=[]
def check(name, ok, detail):
    checks.append((name,bool(ok),detail))
a=analysis['aggregate']; sums={k:sum(r.get(k,0) for r in analysis['per_case']) for k in a}
check('per-case aggregates reproduce', all(sums[k]==v for k,v in a.items()), f'{len(analysis["per_case"])} case rows')
check('240 successful cases', len(manifest['cases'])==240 and all(x['rc']==0 for x in manifest['cases']), str(len(manifest['cases'])))
check('all packs match frozen baseline', all(x['pack_sha256']==x['baseline_pack_sha256'] for x in manifest['cases']),
      f'{sum(x["pack_sha256"]==x["baseline_pack_sha256"] for x in manifest["cases"])}/240')
check('selected ranges match packs', result['trace_pack_control']['selected_content_range_equals_pack_ranges']==240,
      f'{result["trace_pack_control"]["selected_content_range_equals_pack_ranges"]}/240')
check('candidate/selected partition sums to all gold',
      a['candidate_and_selected']+a['candidate_not_selected']+a['neither_candidate_nor_selected']+a['selected_outside_candidate']==a['gold_bytes'],
      f'{a["gold_bytes"]} B')
check('candidate union reconciles', a['candidate_and_selected']+a['candidate_not_selected']==a['candidate_covered'],
      f'{a["candidate_covered"]} B')
check('selected union reconciles', a['candidate_and_selected']+a['selected_outside_candidate']==a['selected_covered']==a['pack_covered'],
      f'{a["selected_covered"]} B')
cl=result['range_delta_retention']
check('same-identity candidate bytes outside final range remain covered', cl['same_identity_range_delta_gold_instances']==cl['covered_by_earlier_final_selected'] and cl['uncovered_by_earlier_final_selected']==0,
      f'{cl["covered_by_earlier_final_selected"]}/{cl["same_identity_range_delta_gold_instances"]} B')
check('first-prior coverage split reconciles', cl['first_prior_direct_file_cover']+cl['first_prior_fragment_cover']==cl['same_identity_range_delta_gold_instances'],f'direct={cl["first_prior_direct_file_cover"]}, fragment={cl["first_prior_fragment_cover"]}')
check('no pack loss after selection', a['selected_not_packed']==0, str(a['selected_not_packed']))
check('direct-file overlay skip counter reproduced', result['direct_file_overlay_skips']['reported_deduplicated']==400, str(result['direct_file_overlay_skips']['reported_deduplicated']))
check('source-offset control', result['gold_offset_validation']['source_file_sha256_matches']==result['gold_offset_validation']['source_file_refs_checked'] and result['gold_offset_validation']['text_payloads_byte_exact_at_recorded_source_offsets']==result['gold_offset_validation']['spans_with_text_payload'], str(result['gold_offset_validation']))
check('ranked coordinate caveat denominator', result['candidate']['coordinate_audit']['non_full_fragment_ranges']+result['candidate']['coordinate_audit']['full_ranges_without_byte_range']==result['candidate']['ranked_identities'], str(result['candidate']['coordinate_audit']))
PROJECT=HERE.parents[3]
runner=PROJECT/manifest['runner_path']
check('executed runner hash', hashlib.sha256(runner.read_bytes()).hexdigest()==manifest['runner_sha256'],manifest['runner_path'])
raw_manifest_path=PROJECT/manifest['raw_artifacts_manifest']; raw_manifest_bytes=raw_manifest_path.read_bytes()
check('raw manifest hash',hashlib.sha256(raw_manifest_bytes).hexdigest()==manifest['raw_artifacts_manifest_sha256'],manifest['raw_artifacts_manifest'])
raw=json.loads(raw_manifest_bytes); raw_root=pathlib.Path(raw['root'])
raw_ok=True
for rel,expected in raw['files'].items():
    f=raw_root/rel
    if not f.is_file() or hashlib.sha256(f.read_bytes()).hexdigest()!=expected:
        raw_ok=False; break
check('raw artifacts intact',raw_ok and len(raw['files'])==manifest['raw_artifact_count'] and raw['total_bytes']==manifest['raw_artifacts_bytes'],f'{len(raw["files"])} files, {raw["total_bytes"]} bytes')
case_hashes_ok=True; gap_count=0; duplicate_count=0; pack_skip_sum=0
for row in manifest['cases']:
    dump=raw_root/'dumps'/f'{row["case"]}.jsonl'; pack=raw_root/'packs'/f'{row["case"]}.pack.json'
    if hashlib.sha256(dump.read_bytes()).hexdigest()!=row['dump_sha256'] or hashlib.sha256(pack.read_bytes()).hexdigest()!=row['pack_sha256']:
        case_hashes_ok=False;break
    pdata=json.loads(pack.read_text()); gap_count+=bool(pdata.get('gaps')); pack_skip_sum+=pdata.get('deduplicated',0)
    seen=set()
    for item in pdata.get('items',[]):
        key=(item.get('relative_path',item.get('path')),item.get('source_sha256',item.get('file_sha256')),json.dumps(item.get('range'),sort_keys=True))
        if key in seen: duplicate_count+=1
        seen.add(key)
check('per-case dump/pack hashes',case_hashes_ok,'240 cases')
check('pack gaps absent',gap_count==0,f'{gap_count}/240 packs have gaps')
check('exact path/SHA/range duplicate items absent',duplicate_count==0,f'{duplicate_count} duplicates')
check('pack skip-count sum',pack_skip_sum==result['direct_file_overlay_skips']['reported_deduplicated'],f'{pack_skip_sum}')
# Validate benchmark gold coordinates against source hashes and provided span text.
H=pathlib.Path('/home/masis/.cache/zvec-grep'); config=json.loads((H/'h3r10-index-fix-20261127/PREFLIGHT-v3.1.json').read_text())['configuration']
benchmarks=[('v31',H/'rag-narrow-recall-20261127/benchmark-v3.1.json'),('B64',H/'rag-blind-b64-20261127/batch.json'),('H1',H/'rag-answerability-20261128/benchmark-holdout.json'),('H2',H/'rag-answerability-20261128/benchmark-holdout2.json'),('H3',H/'rag-answerability-20261128/benchmark-holdout3.json')]
refs=spans=with_text=text_ok=0; source_ok=True
for _,bp in benchmarks:
    bd=json.loads(bp.read_text()); cases=bd['cases'] if isinstance(bd,dict) else bd
    for case in cases:
        root=pathlib.Path(config['corpora'][case['split']]['root'])
        for ref in case.get('source_refs') or []:
            f=root/ref['path']; refs+=1
            if not f.is_file() or hashlib.sha256(f.read_bytes()).hexdigest()!=ref['source_sha256']:
                source_ok=False; continue
            contents=f.read_bytes()
            for span in ref.get('spans') or []:
                spans+=1
                if 'text' in span:
                    with_text+=1; a=span['content_start_byte_offset']; b=span['content_end_byte_offset']
                    if contents[a:b]==span['text'].encode(): text_ok+=1
check('gold source hashes',source_ok and refs==result['gold_offset_validation']['source_file_refs_checked'] and refs==243,f'{refs} references')
check('gold text offsets',with_text==text_ok==205 and spans==301,f'{text_ok}/{with_text} exact; {spans-with_text} spans without text payload')
for name,ok,detail in checks:
    print(('PASS' if ok else 'FAIL')+f' {name}: {detail}')
passed=sum(ok for _,ok,_ in checks)
print(f'{passed}/{len(checks)} checks passed')
sys.exit(0 if passed==len(checks) else 1)
