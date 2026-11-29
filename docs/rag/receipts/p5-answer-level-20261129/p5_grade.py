#!/usr/bin/env python3
"""P5 driver: grade pack sets with rubric v1, join assertion hits from the frozen scorer,
build the calibration cross-tab, run the instrument controls.

Grader input is (question, pack) only. Assertion hits are computed AFTER grading, for the
cross-tab, with `h3r10-index-fix-20261127/run_quality.py` imported (never reimplemented).
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import random
from pathlib import Path

import rubric_v1 as R

HERE = Path(__file__).resolve().parent
CACHE = Path('/home/masis/.cache/zvec-grep')
SCORER = CACHE / 'h3r10-index-fix-20261127/run_quality.py'
PREFLIGHT = CACHE / 'h3r10-index-fix-20261127/PREFLIGHT-v3.1.json'
BENCH = [('B64', CACHE / 'rag-blind-b64-20261127/batch.json'),
         ('v31', CACHE / 'rag-narrow-recall-20261127/benchmark-v3.1.json'),
         ('H1', CACHE / 'rag-answerability-20261128/benchmark-holdout.json'),
         ('H2', CACHE / 'rag-answerability-20261128/benchmark-holdout2.json'),
         ('H3', CACHE / 'rag-answerability-20261128/benchmark-holdout3.json')]
ARMS = {'fragment': CACHE / 'profile-baseline-20261129/arm-fragment',
        'default': CACHE / 'profile-baseline-20261129/arm-default',
        'o1': HERE / 'packs' / 'o1'}
COHORTS = ['B64', 'v31', 'H1', 'H2', 'H3']


def load_scorer():
    spec = importlib.util.spec_from_file_location('frozen_scorer', SCORER)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def load_cases():
    cases = []
    for cohort, path in BENCH:
        doc = json.loads(path.read_text())
        for raw in (doc['cases'] if isinstance(doc, dict) else doc):
            cases.append({'key': f'{cohort}-{raw["id"]}', 'cohort': cohort,
                          'case_id': raw['id'], 'raw': raw, 'question': raw['question']})
    return cases


def grade_arm(name, root, cases, scorer, roots):
    rows = {}
    for c in cases:
        pack = json.loads((root / c['key'] / 'pack.json').read_text())
        v = R.grade(c['question'], pack)
        bad = R.verify_quotes(v, pack)
        s = scorer.score(c['raw'], pack, roots[c['raw']['split']], 'v3.1')
        rows[c['key']] = {
            'key': c['key'], 'cohort': c['cohort'], 'case_id': c['case_id'],
            'level': v['level'], 'gradable': v['gradable'], 'shape': v['shape'],
            'reason': v['reason'], 'first_support_item': v['first_support_item'],
            'scope_items': v['scope_items'], 'quote_check_failed': bad,
            'entities': v['entities'], 'terms': v['terms'],
            'hits': s['semantic_hits'], 'assertions': s['semantic_assertions'],
            'all_hit': s['semantic_all_gold'], 'hit_vector': s['semantic_hit_vector'],
            'items': s['items'], 'bytes': s['delivered_union_bytes'],
            'integrity_errors': s['integrity_errors'],
        }
    (HERE / f'grades-{name}.jsonl').write_text(
        '\n'.join(json.dumps(r) for r in rows.values()) + '\n')
    return rows


def xtab(rows):
    t = {f'{a}_{b}': 0 for a in ('allhit', 'nothit') for b in ('ans', 'noans')}
    for r in rows:
        t[f'{"allhit" if r["all_hit"] else "nothit"}_{"ans" if r["level"] == 2 else "noans"}'] += 1
    return t


def summarise(name, rows):
    per = []
    for co in COHORTS:
        rs = [r for r in rows.values() if r['cohort'] == co]
        g = [r for r in rs if r['gradable']]
        per.append({'cohort': co, 'cases': len(rs),
                    'assertions': sum(r['assertions'] for r in rs),
                    'hits': sum(r['hits'] for r in rs),
                    'cases_all_hit': sum(r['all_hit'] for r in rs),
                    'cases_zero_hit': sum(r['hits'] == 0 for r in rs),
                    'answered': sum(r['level'] == 2 for r in rs),
                    'partial': sum(r['level'] == 1 for r in rs),
                    'ungradable': sum(not r['gradable'] for r in rs),
                    'gradable': len(g),
                    'answered_of_gradable': sum(r['level'] == 2 for r in g),
                    'xtab': xtab(rs)})
    return {'arm': name, 'cases': len(rows),
            'assertions': sum(r['assertions'] for r in rows.values()),
            'hits': sum(r['hits'] for r in rows.values()),
            'cases_all_hit': sum(r['all_hit'] for r in rows.values()),
            'answered': sum(r['level'] == 2 for r in rows.values()),
            'partial': sum(r['level'] == 1 for r in rows.values()),
            'ungradable': sum(not r['gradable'] for r in rows.values()),
            'gradable': sum(r['gradable'] for r in rows.values()),
            'xtab': xtab(rows.values()),
            'xtab_anyhit': {
                'anyhit_ans': sum(r['hits'] > 0 and r['level'] == 2 for r in rows.values()),
                'anyhit_noans': sum(r['hits'] > 0 and r['level'] != 2 for r in rows.values()),
                'zerohit_ans': sum(r['hits'] == 0 and r['level'] == 2 for r in rows.values()),
                'zerohit_noans': sum(r['hits'] == 0 and r['level'] != 2 for r in rows.values())},
            'quote_check_failed': sum(1 for r in rows.values() if r['quote_check_failed']),
            'integrity_errors': sum(len(r['integrity_errors']) for r in rows.values()),
            'per_cohort': per}


def controls(cases, scorer, roots, o1_rows):
    """§4.5: empty packs expect 0, wrong-case packs expect 0, gold-saturated expect >= 19/20."""
    rng = random.Random(20261129)
    sample = rng.sample(cases, 20)
    empty = [R.grade(c['question'], {'items': []})['level'] for c in sample]
    wrong = []
    for i, c in enumerate(sample):
        other = cases[(cases.index(c) + 120) % len(cases)]
        pack = json.loads((HERE / 'packs' / 'o1' / other['key'] / 'pack.json').read_text())
        wrong.append(R.grade(c['question'], pack)['level'])
    gold = [o1_rows[c['key']]['level'] for c in sample]
    return {'n': len(sample), 'sample_keys': [c['key'] for c in sample],
            'empty_packs_answered': sum(x == 2 for x in empty),
            'empty_levels': empty,
            'wrong_case_packs_answered': sum(x == 2 for x in wrong),
            'wrong_case_levels': wrong,
            'gold_saturated_answered': sum(x == 2 for x in gold),
            'gold_saturated_levels': gold}


def main():
    corpora = json.loads(PREFLIGHT.read_text())['configuration']['corpora']
    roots = {k: Path(v['root']) for k, v in corpora.items()}
    scorer = load_scorer()
    cases = load_cases()
    by_key = {c['key']: c for c in cases}

    scores = {}
    for name, root in ARMS.items():
        scores[name] = grade_arm(name, root, cases, scorer, roots)
        print(f'{name}: graded {len(scores[name])}', flush=True)

    summaries = {name: summarise(name, rows) for name, rows in scores.items()}
    ctl = controls(cases, scorer, roots, scores['o1'])

    paired = {}
    for a, b in (('fragment', 'default'), ('o1', 'fragment')):
        both = [k for k in scores[a] if scores[a][k]['level'] == 2 and scores[b][k]['level'] == 2]
        only_a = [k for k in scores[a] if scores[a][k]['level'] == 2 and scores[b][k]['level'] != 2]
        only_b = [k for k in scores[a] if scores[a][k]['level'] != 2 and scores[b][k]['level'] == 2]
        both_h = [k for k in scores[a] if scores[a][k]['all_hit'] and scores[b][k]['all_hit']]
        only_ah = [k for k in scores[a] if scores[a][k]['all_hit'] and not scores[b][k]['all_hit']]
        only_bh = [k for k in scores[a] if not scores[a][k]['all_hit'] and scores[b][k]['all_hit']]
        paired[f'{a}_vs_{b}'] = {'answered_both': len(both), 'answered_only_' + a: len(only_a),
                                 'answered_only_' + b: len(only_b),
                                 'delta_' + a + '_minus_' + b: len(only_a) - len(only_b),
                                 'allhit_both': len(both_h), 'allhit_only_' + a: len(only_ah),
                                 'allhit_only_' + b: len(only_bh),
                                 'delta_hits_' + a + '_minus_' + b: len(only_ah) - len(only_bh)}

    cfg = {'rubric': 'v1', 'rubric_sha256': hashlib.sha256((HERE / 'rubric-v1.md').read_bytes()).hexdigest(),
           'code_sha256': hashlib.sha256((HERE / 'rubric_v1.py').read_bytes()).hexdigest(),
           'scorer_sha256': hashlib.sha256(SCORER.read_bytes()).hexdigest(),
           'arm_roots': {k: str(v) for k, v in ARMS.items()},
           'no_model_calls': True, 'gold_seen_by_grader': False}
    (HERE / 'p5-config.json').write_text(json.dumps(cfg, indent=1) + '\n')
    out = {'config': cfg, 'summaries': summaries, 'controls': ctl, 'paired': paired}
    (HERE / 'p5-scores.json').write_text(json.dumps(out, indent=1) + '\n')
    print(json.dumps({'summaries': {k: {kk: v[kk] for kk in
                                       ('cases', 'assertions', 'hits', 'cases_all_hit',
                                        'answered', 'partial', 'ungradable', 'xtab', 'xtab_anyhit')}
                                    for k, v in summaries.items()},
                      'controls': {k: v for k, v in ctl.items() if not k.endswith('levels')},
                      'paired': paired}, indent=1))


if __name__ == '__main__':
    main()
