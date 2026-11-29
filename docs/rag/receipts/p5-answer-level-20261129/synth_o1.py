#!/usr/bin/env python3
"""Synthesise O1 packs (gold spans, nothing else) with the ORACLE's own code path.

The oracle-ceiling run stored only per-case QC rows (`oracle.json`), not pack bytes, and the
depth-200 stage dumps it needed for O2 lived in `/tmp/oracle/dumps` which no longer exists.
O1 needs no dump: it is `packer(case, gold_spans)` from oracle.py, so that exact module is
imported here rather than reimplemented. O2/O3 are NOT produced (their pool is gone).
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ORACLE_DIR = Path('/home/masis/.cache/zvec-grep/oracle-ceiling-20261129')
OUT = HERE / 'packs' / 'o1'


def load_oracle():
    spec = importlib.util.spec_from_file_location('oracle', ORACLE_DIR / 'oracle.py')
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def main():
    o = load_oracle()
    corpora = json.loads(o.PREFLIGHT.read_text())['configuration']['corpora']
    scorer = o.load_scorer()
    OUT.mkdir(parents=True, exist_ok=True)
    rows = []
    for cohort, path in o.BENCH:
        doc = json.loads(path.read_text())
        for raw in (doc['cases'] if isinstance(doc, dict) else doc):
            case = o.Case(cohort, raw, corpora)
            gold_spans = [(r['path'], a, b) for r in case.refs for (a, b) in r['spans']]
            items = o.packer(case, gold_spans)
            pack = {'schema_version': 1, 'status': 'ok', 'items': items}
            d = OUT / case.key
            d.mkdir(exist_ok=True)
            (d / 'pack.json').write_text(json.dumps(pack))
            s = case.score(items, scorer)
            rows.append({'key': case.key, 'cohort': cohort, 'case_id': case.id,
                         'hits': s['semantic_hits'], 'assertions': s['semantic_assertions'],
                         'items': s['items'], 'bytes': s['delivered_union_bytes'],
                         'integrity_errors': s['integrity_errors']})
        print(f'{cohort}: {len(rows)} rows', flush=True)
    agg = {'cases': len(rows), 'hits': sum(r['hits'] for r in rows),
           'assertions': sum(r['assertions'] for r in rows),
           'cases_all': sum(r['hits'] == r['assertions'] for r in rows),
           'integrity_errors': sum(len(r['integrity_errors']) for r in rows)}
    ref = json.loads((ORACLE_DIR / 'oracle.json').read_text())
    (HERE / 'scores-o1.json').write_text(json.dumps({
        'source': 'oracle.py imported (Case+packer), O1 = gold spans only',
        'oracle_sha256': hashlib.sha256((ORACLE_DIR / 'oracle.py').read_bytes()).hexdigest(),
        'o2_status': 'not produced: /tmp/oracle/dumps (depth-200 stage dumps) deleted; '
                     'the pool stages are not reproducible without a depth-200 engine run',
        'aggregate': agg,
        'oracle_json_o1_reference': {'hits': ref['aggregate']['o1']['hits'],
                                     'assertions': ref['aggregate']['o1']['assertions']},
        'cases': rows}, indent=1) + '\n')
    print(json.dumps(agg, indent=1))


if __name__ == '__main__':
    sys.exit(main())
