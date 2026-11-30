#!/usr/bin/env python3
"""One dump pass: depth-50 stage dumps + packs for the 240 frozen cases, frozen arm env.

Mechanism copied from /tmp/e13-census.py (ZVEC_DISCOVERY_TRACE_FILE + --trace), depth lowered to 50
and ZVEC_RAG_EVIDENCE_PACK_FILE captured so the run can be proven to reproduce arm-fragment.
Read-only outside fate-trace-20261129/ and .tmp/ft-dumps + .tmp/ft-packs.
"""
import json, os, pathlib, subprocess, sys, time

H = pathlib.Path('/home/masis/.cache/zvec-grep')
OUT = H / 'fate-trace-20261129'
ORT = H / 'rag-answerability-20261128/port/lib/libonnxruntime.so.1'
CONF = json.load(open(H / 'h3r10-index-fix-20261127/PREFLIGHT-v3.1.json'))['configuration']
BASE = dict(CONF['base_environment'])
ARM = {'ZVEC_RAG_TARGETED_EVIDENCE': '1', 'ZVEC_RAG_ANSWERABILITY_RESERVE': '1',
       'ZVEC_RAG_DIRECT_FILE_HEADERS': '1'}
BIN = H / 'rust-target-recovered-20261105/release/zg'
BENCH = {'v31': H / 'rag-narrow-recall-20261127/benchmark-v3.1.json',
         'B64': H / 'rag-blind-b64-20261127/batch.json',
         'H1': H / 'rag-answerability-20261128/benchmark-holdout.json',
         'H2': H / 'rag-answerability-20261128/benchmark-holdout2.json',
         'H3': H / 'rag-answerability-20261128/benchmark-holdout3.json'}
DUMPS = pathlib.Path('/home/masis/src/zvec-grep/.tmp/l3-d50/dumps'); PACKS = pathlib.Path('/home/masis/src/zvec-grep/.tmp/l3-d50/packs')
DUMPS.mkdir(parents=True, exist_ok=True); PACKS.mkdir(parents=True, exist_ok=True)
tmp = OUT / 'sandbox'
for s in ('home', 'tmp', 'zg-home'):
    (tmp / s).mkdir(parents=True, exist_ok=True)

rows = []
for coh, p in BENCH.items():
    d = json.load(open(p)); cases = d['cases'] if isinstance(d, dict) else d
    for case in cases:
        corp = CONF['corpora'][case['split']]
        dump = DUMPS / f"{coh}-{case['id']}.jsonl"
        pack = PACKS / f"{coh}-{case['id']}.pack.json"
        for f in (dump, pack):
            if f.exists():
                f.unlink()
        env = dict(os.environ)
        env.update({'HOME': str(tmp / 'home'), 'TMPDIR': str(tmp / 'tmp'),
                    'ZVEC_GREP_HOME': str(tmp / 'zg-home'),
                    'LANG': 'C.UTF-8', 'LC_ALL': 'C.UTF-8', 'PATH': '/usr/local/bin:/usr/bin:/bin',
                    'ORT_DYLIB_PATH': str(ORT), 'ZVEC_GREP_OBSERVABILITY': '1',
                    'ZVEC_GREP_MODEL_CACHE': corp['model_cache'],
                    'ZVEC_RAG_EVIDENCE_PACK_FILE': str(pack),
                    'ZVEC_DISCOVERY_TRACE_FILE': str(dump)})
        env.update(BASE); env.update(ARM)
        pr = subprocess.run([str(BIN), '--hybrid', case['question'], '--fuse', '--limit', '50',
                             '--preview', 'short', '--trace', '--mode', 'direct', '--refresh', 'off',
                             '--color', 'never'], cwd=corp['root'], env=env, capture_output=True)
        rows.append({'cohort': coh, 'case_id': case['id'], 'rc': pr.returncode,
                     'dump_lines': sum(1 for _ in open(dump)) if dump.exists() else 0,
                     'pack_bytes': pack.stat().st_size if pack.exists() else 0,
                     'stderr_tail': pr.stderr.decode()[-300:] if pr.returncode != 0 else ''})
        print(f"{coh}-{case['id']} rc={pr.returncode} lines={rows[-1]['dump_lines']} "
              f"pack={rows[-1]['pack_bytes']}", flush=True)
json.dump(rows, open(OUT / 'run-d50-dumps.json', 'w'), indent=1)
print('errors', sum(1 for r in rows if r['rc'] != 0))
