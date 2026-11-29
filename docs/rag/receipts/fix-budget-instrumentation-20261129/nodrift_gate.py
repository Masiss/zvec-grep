#!/usr/bin/env python3
"""Phase 1 no-drift gate: flag-off (128) and flag-on (240) packs must be byte-identical
to the frozen receipts when the request carries no budget."""
import json, pathlib, subprocess, os, hashlib, sys

H = pathlib.Path('/home/masis/.cache/zvec-grep')
OUT = H / 'fix-budget-instrumentation-20261129/nodrift'
BIN = H / 'rust-target-recovered-20261105/release/zg'
ORT = H / 'rag-answerability-20261128/port/lib/libonnxruntime.so.1'
CONF = json.load(open(H / 'h3r10-index-fix-20261127/PREFLIGHT-v3.1.json'))['configuration']
BASE = CONF['base_environment']

bench = {
    'v31': (H / 'rag-narrow-recall-20261127/benchmark-v3.1.json', None),
    'B64': (H / 'rag-blind-b64-20261127/batch.json', None),
    'H1': (H / 'rag-answerability-20261128/benchmark-holdout.json', None),
    'H2': (H / 'rag-answerability-20261128/benchmark-holdout2.json', None),
    'H3': (H / 'rag-answerability-20261128/benchmark-holdout3.json', None),
}
# flag-off references live in these receipt dirs (file name TES.json)
off_refs = {
    'v31': H / 'rag-narrow-recall-20261127/baseline-packs',
    'H1': H / 'rag-answerability-20261128/run',
    'H3': H / 'rag-answerability-20261128/run3',
}


def cases_of(path):
    d = json.load(open(path))
    return d['cases'] if isinstance(d, dict) else d


def run_case(case, arm, out_dir, tmp):
    corp = CONF['corpora'][case['split']]
    cd = out_dir / case['id']
    cd.mkdir(parents=True, exist_ok=True)
    pack = cd / 'pack.json'
    if pack.exists():
        pack.unlink()
    env = dict(os.environ)
    env.update({'HOME': str(tmp / 'home'), 'TMPDIR': str(tmp / 'tmp'),
                'ZVEC_GREP_HOME': str(tmp / 'zg-home'), 'LANG': 'C.UTF-8',
                'LC_ALL': 'C.UTF-8', 'PATH': '/usr/local/bin:/usr/bin:/bin',
                'ORT_DYLIB_PATH': str(ORT), 'ZVEC_GREP_OBSERVABILITY': '1',
                'ZVEC_GREP_MODEL_CACHE': corp['model_cache'],
                'ZVEC_RAG_EVIDENCE_PACK_FILE': str(pack)})
    env.update(BASE)
    env['ZVEC_RAG_TARGETED_EVIDENCE'] = '1'
    if arm == 'on':
        env['ZVEC_RAG_ANSWERABILITY_RESERVE'] = '1'
    p = subprocess.run([str(BIN), '--hybrid', case['question'], '--fuse', '--limit', '50',
                        '--preview', 'short', '--trace', '--mode', 'direct',
                        '--refresh', 'off', '--color', 'never'],
                       cwd=corp['root'], env=env, capture_output=True)
    return p.returncode, pack


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    tmp = OUT / '_tmp'
    for d in ('home', 'tmp', 'zg-home'):
        (tmp / d).mkdir(parents=True, exist_ok=True)
    summary = {'binary_sha256': hashlib.sha256(BIN.read_bytes()).hexdigest(), 'arms': {}}

    off = {'cases': 0, 'identical': 0, 'differs': [], 'errors': []}
    for coh, refs in off_refs.items():
        for case in cases_of(bench[coh][0]):
            rc, pack = run_case(case, 'off', OUT / 'off' / coh, tmp)
            off['cases'] += 1
            if rc != 0:
                off['errors'].append(f'{coh}/{case["id"]}: rc={rc}')
                continue
            ref = refs / case['id'] / 'TES.json'
            if ref.exists() and pack.read_bytes() == ref.read_bytes():
                off['identical'] += 1
            elif ref.exists():
                off['differs'].append(f'{coh}/{case["id"]}')
            else:
                off['errors'].append(f'{coh}/{case["id"]}: no reference')
        print(f'off {coh}: {off["identical"]}/{off["cases"]}', flush=True)

    on = {'cases': 0, 'identical': 0, 'differs': [], 'errors': []}
    for coh in bench:
        for case in cases_of(bench[coh][0]):
            rc, pack = run_case(case, 'on', OUT / 'on' / coh, tmp)
            on['cases'] += 1
            if rc != 0:
                on['errors'].append(f'{coh}/{case["id"]}: rc={rc}')
                continue
            ref = H / f'rag-answerability-20261128/port/runs-on-{coh}/{case["id"]}/pack.json'
            if ref.exists() and pack.read_bytes() == ref.read_bytes():
                on['identical'] += 1
            elif ref.exists():
                on['differs'].append(f'{coh}/{case["id"]}')
            else:
                on['errors'].append(f'{coh}/{case["id"]}: no reference')
        print(f'on {coh}: {on["identical"]}/{on["cases"]}', flush=True)

    summary['arms'] = {'off': off, 'on': on}
    (OUT / 'SUMMARY.json').write_text(json.dumps(summary, indent=1) + '\n')
    ok = (off['identical'] == off['cases'] and not off['differs'] and not off['errors']
          and on['identical'] == on['cases'] and not on['differs'] and not on['errors'])
    print('NODRIFT_OK' if ok else 'NODRIFT_FAIL')
    return 0 if ok else 1


sys.exit(main())
