#!/usr/bin/env python3
"""Final tables: graded-only cross-tab, per-cohort rates, paired McNemar, sample-corrected cells."""
import json
from math import comb
from pathlib import Path
HERE = Path(__file__).resolve().parent
COHORTS = ['B64', 'v31', 'H1', 'H2', 'H3']
arms = ['default', 'fragment', 'o1']
rows = {a: {json.loads(l)['key']: json.loads(l) for l in open(HERE/f'grades-{a}.jsonl')} for a in arms}
agr = json.loads((HERE/'calibration'/'agreement.json').read_text())


def mc(b, c):
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    return min(1.0, 2 * sum(comb(n, i) for i in range(k + 1)) / 2 ** n)


def table(a):
    rs = list(rows[a].values())
    g = [r for r in rs if r['gradable']]
    xt = {'allhit_ans': 0, 'allhit_noans': 0, 'miss_ans': 0, 'miss_noans': 0}
    for r in g:
        xt[('allhit' if r['all_hit'] else 'miss') + ('_ans' if r['level'] == 2 else '_noans')] += 1
    return {'cases': len(rs), 'gradable': len(g), 'ungradable': len(rs) - len(g),
            'assertions': sum(r['assertions'] for r in rs), 'hits': sum(r['hits'] for r in rs),
            'cases_all_hit': sum(r['all_hit'] for r in rs),
            'answered': sum(r['level'] == 2 for r in rs),
            'answered_of_gradable': sum(r['level'] == 2 for r in g),
            'partial': sum(r['level'] == 1 for r in rs), 'xtab_graded': xt}


out = {'arms': {a: table(a) for a in arms}}
per = {}
for co in COHORTS:
    d = {}
    for a in arms:
        rs = [r for r in rows[a].values() if r['cohort'] == co]
        g = [r for r in rs if r['gradable']]
        d[a] = {'n': len(rs), 'gradable': len(g),
                'hits': sum(r['hits'] for r in rs), 'assertions': sum(r['assertions'] for r in rs),
                'all_hit': sum(r['all_hit'] for r in rs),
                'answered': sum(r['level'] == 2 for r in rs),
                'answered_of_gradable': sum(r['level'] == 2 for r in g)}
    per[co] = d
out['per_cohort'] = per

pairs = {}
for a, b in (('fragment', 'default'), ('o1', 'fragment')):
    only_a = [k for k in rows[a] if rows[a][k]['level'] == 2 and rows[b][k]['level'] != 2]
    only_b = [k for k in rows[a] if rows[a][k]['level'] != 2 and rows[b][k]['level'] == 2]
    ah = [k for k in rows[a] if rows[a][k]['all_hit'] and not rows[b][k]['all_hit']]
    bh = [k for k in rows[a] if not rows[a][k]['all_hit'] and rows[b][k]['all_hit']]
    pairs[f'{a}_over_{b}'] = {
        'p5_b': len(only_a), 'p5_c': len(only_b), 'p5_delta_cases': len(only_a) - len(only_b),
        'mcnemar_exact_p': mc(len(only_a), len(only_b)),
        'assert_allhit_b': len(ah), 'assert_allhit_c': len(bh),
        'assert_delta_cases': len(ah) - len(bh), 'mcnemar_exact_p_assert': mc(len(ah), len(bh)),
        'p5_only_cases': sorted(only_a), 'p5_only_reverse_cases': sorted(only_b),
        'assert_only_cases': sorted(ah)}
out['paired'] = pairs

# sample-based correction of the P5-positive / assertion-miss cell
xt = out['arms']['fragment']['xtab_graded']
out['correction'] = {
    'sampled': {'assert_allhit_agree': agr['by_assert_state']['assert_hit'],
                'assert_miss_agree': agr['by_assert_state']['assert_miss']},
    'population_miss_answered_measured': xt['miss_ans'],
    'estimate_partial_hit_half': round(xt['miss_ans'] * (1/4)),
    'note': '4 sampled assert-miss "answered" verdicts were all false positives; a rater accepted '
            '1 of 4 partial-hit and 0 of 5 zero-hit assert-miss cases, so the 20 measured '
            'P5-positive/assertion-miss cases are estimated at ~4-5 real',
}
out['headline'] = {
    'offdiag_fragment': {'assert_hit_answer_failed': xt['allhit_noans'], 'answer_without_hits': xt['miss_ans']},
    'offdiag_default': out['arms']['default']['xtab_graded'],
    'delta_A_fragment_minus_default': pairs['fragment_over_default']['p5_delta_cases'],
    'delta_assert_cases': pairs['fragment_over_default']['assert_delta_cases'],
    'conversion_answerable_per_allhit_gain': round(
        pairs['fragment_over_default']['p5_delta_cases'] / pairs['fragment_over_default']['assert_delta_cases'], 2),
}
(HERE/'p5-result.json').write_text(json.dumps(out, indent=1) + '\n')
print(json.dumps(out, indent=1))
