#!/usr/bin/env python3
"""P5 rubric v1 — extractive answer-unit grader. Deterministic, no model calls, no gold.

See rubric-v1.md. `grade(question, pack)` reads ONLY the question and the delivered pack.
Assertion hits are computed by the caller with the frozen scorer and joined afterwards.
"""
from __future__ import annotations

import json
import re
from pathlib import Path

FILE_RE = re.compile(r'[A-Za-z0-9_.\-]+\.(?:rs|cs|sql)')
SNAKE_RE = re.compile(r'^[a-z][a-z0-9]*(?:_[a-z0-9]+)+$')
CAMEL_RE = re.compile(r'^[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+$')
BACKTICK_RE = re.compile(r'`([^`]+)`')
BARE_RE = re.compile(r'^[a-z][a-z0-9]{2,}$')
STOPWORDS = set('''the and for how does what with its from into their each both when where which
that this these those values value result results inputs input behavior operations implementation
code surrounding used using work works produce produces produce key method methods subcommands
tags split rendered reset determine whether unbounded taken example examples behaviour differ
returns return fields field data names name types type lists list are was were use used has have can may not all any per via its onto
into over under about above below between during before after same other more most less
first last only also then than there here they them been being does did'''.split())

SHAPE_PATTERNS = [
    ('SURROUNDING', re.compile(r'how does the surrounding code', re.I)),
    ('USE', re.compile(r'how is [^?]*? used', re.I)),
    ('OPERATIONS', re.compile(r'key operations|each implement|implementation', re.I)),
    ('DO', re.compile(r'what does .*? do with its inputs|handle its inputs', re.I)),
]

SHAPE_ENTITY_RES = [
    ('OPERATIONS', re.compile(r'how do(?:es)? (.+?) each implement', re.I)),
    ('DO', re.compile(r'what does (\S+) do with its inputs', re.I)),
    ('DO', re.compile(r'how does (\S+) (?:handle|work)\b', re.I)),
    ('USE', re.compile(r'how is (\S+) used', re.I)),
]

DECL_RES = [
    re.compile(r'\bfn\s+%s\b'),
    re.compile(r'\b(?:struct|enum|trait|impl|type|mod|static|const|union)\s+%s\b'),
    re.compile(r'\b(?:class|interface|record)\s+%s\b'),
    re.compile(r'\bmacro_rules!\s*%s\b'),
    re.compile(r'\b(?:PROCEDURE|PROC|FUNCTION|VIEW|TABLE)\s+(?:\[?dbo\]?\.)?\[?%s\]?\b', re.I),
    re.compile(r'^\s*(?:def|class)\s+%s\b'),
]
MODIFIER_RE = re.compile(
    r'^\s*(?:@\w+\s+)*(?:(?:public|private|protected|internal|static|async|virtual|override|'
    r'abstract|sealed|partial|extern|unsafe|const|inline|pub(?:\([^)]*\))?|export|new|readonly)\s+)*'
    r'[\w<>\[\],.?:\s]+\s+%s\s*(?:<[^>]*>)?\s*\(')
GENERIC_DECL_RE = re.compile(
    r'\b(?:fn|def|struct|enum|trait|class|interface|record|impl)\s+[A-Za-z_][A-Za-z0-9_]*\b')
GENERIC_SIG_RE = re.compile(
    r'^\s*(?:(?:public|private|protected|internal|static|async|virtual|override|abstract|sealed|'
    r'partial|extern|unsafe|inline|readonly|pub(?:\([^)]*\))?)\s+)+[\w<>\[\],.?]+\s+'
    r'[A-Za-z_][A-Za-z0-9_]*\s*(?:<[^>]*>)?\s*\(')
TRIVIAL_RE = re.compile(r'^[\s{}();,\[\]<>]*$')
COMMENT_RE = re.compile(r'^(//|/\*|\*|#(?![\[!])|--\s)')
SKIP_PREFIX_RE = re.compile(r'^(using\s|namespace\s|#include|#pragma|#region|#endregion|import\s)')


def parse_question(q: str) -> dict:
    files = []
    for m in FILE_RE.findall(q):
        if m not in files:
            files.append(m)
    stripped = FILE_RE.sub(' ', q)
    idents, order, bare = [], [], []
    for raw in BACKTICK_RE.findall(stripped):
        for part in re.split(r'::|\.', raw):
            if part:
                order.append(part)
    for tok in re.findall(r'[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)?', stripped):
        for part in tok.split('::'):
            order.append(part)
    for tok in order:
        tok = tok.strip('.,;:(){}"\'')
        if not tok or tok in idents or tok in files:
            continue
        if CAMEL_RE.match(tok) or SNAKE_RE.match(tok):
            idents.append(tok)
        elif (BARE_RE.match(tok) and tok.lower() not in STOPWORDS and files):
            bare.append(tok)
    shape = 'OPEN'
    for name, rx in SHAPE_PATTERNS:
        if rx.search(q):
            shape = name
            break
    for shp, rx in SHAPE_ENTITY_RES:
        m = rx.search(q)
        if not m:
            continue
        for chunk in re.split(r'\s+and\s+|\s*,\s*', m.group(1)):
            tok = chunk.strip('.,;:`\'"()')
            if tok and re.fullmatch(r'[A-Za-z_][A-Za-z0-9_]*', tok) and tok not in idents and tok not in files:
                idents.insert(0, tok)
    return {'files': files, 'idents': idents, 'bare': bare, 'shape': shape}


NEG_PREFIX_RE = re.compile(
    r'^\s*(?:return|if|while|for|foreach|switch|else|match|let|var|await|yield|throw|case|using)\b')


def _is_declaration(line: str, name: str) -> bool:
    n = re.escape(name)
    for tmpl in DECL_RES:
        if re.compile(tmpl.pattern.replace('%s', n), tmpl.flags).search(line):
            return True
    if COMMENT_RE.match(line) or NEG_PREFIX_RE.match(line):
        return False
    return bool(re.compile(MODIFIER_RE.pattern.replace('%s', n)).search(line))


def _is_site(line: str, name: str) -> bool:
    if _is_declaration(line, name):
        return False
    n = re.escape(name)
    return bool(re.search(r'(?<![\w])' + n + r'\s*[(<]', line) or re.search(r'\.' + n + r'\b', line)
                or re.search(r'(?<![\w])' + n + r'\s*\.', line))


def _statement_lines(lines, start):
    n, quotes = 0, []
    for ln in lines[start + 1:]:
        s = ln.strip()
        if not s or TRIVIAL_RE.match(s) or COMMENT_RE.match(s) or SKIP_PREFIX_RE.match(s):
            continue
        if s.startswith('[') and s.endswith(']'):
            continue
        n += 1
        if len(quotes) < 3:
            quotes.append(s)
    return n, quotes


def _entity_in_item(name, content, shape):
    """Return (satisfied, reason, quote_lines) for one entity inside one item's content."""
    lines = content.splitlines()
    decl_idx = next((i for i, ln in enumerate(lines) if _is_declaration(ln, name)), None)
    site_idx = next((i for i, ln in enumerate(lines) if _is_site(ln, name)), None)
    if shape == 'USE':
        if site_idx is None:
            return False, 'no_site', []
        return True, 'ok', [lines[site_idx].strip()]
    if decl_idx is None:
        return False, ('decl_elsewhere' if site_idx is not None else 'no_decl'), []
    k = 2 if shape == 'OPERATIONS' else 1
    body, _ = _statement_lines(lines, decl_idx)
    if body < k:
        return False, f'body_{body}_lt_{k}', [lines[decl_idx].strip()]
    return True, 'ok', [lines[decl_idx].strip()]


def grade(question: str, pack: dict, shape_override: str | None = None) -> dict:
    parsed = parse_question(question)
    shape = shape_override or parsed['shape']
    files = set(parsed['files'])
    items = pack.get('items') or []
    idxs = [i for i, it in enumerate(items)
            if not files or Path(it['relative_path']).name in files]
    if files and not idxs:
        return {'level': 0, 'gradable': True, 'shape': shape, 'reason': 'named_file_absent',
                'entities': [], 'terms': [], 'first_support_item': None, 'scope_items': 0}

    def scan(needle, pred):
        return [i for i in idxs if pred(i)]

    declarable = {}
    for name in parsed['idents'] + (parsed.get('bare') or []):
        hits = scan(name, lambda i, n=name: any(_is_declaration(ln, n) for ln in items[i]['content'].splitlines()))
        declarable[name] = hits
    dedup = lambda xs: list(dict.fromkeys(xs))
    if shape == 'USE':
        entities = dedup(parsed['idents'])
        terms = []
    else:
        entities = dedup([n for n in parsed['idents'] + (parsed.get('bare') or []) if declarable[n]])
        terms = [n for n in parsed['idents'] if not declarable[n]]

    if shape == 'SURROUNDING':
        for i in idxs:
            lines = items[i]['content'].splitlines()
            for di, ln in enumerate(lines):
                if any(_is_declaration(ln, n) for n in declarable if declarable[n]) or MODIFIER_RE.search(ln):
                    body, _ = _statement_lines(lines, di)
                    if body >= 2:
                        return {'level': 2, 'gradable': True, 'shape': shape, 'reason': 'ok',
                                'entities': [{'name': '<surrounding>', 'satisfied': True, 'quote': ln.strip()}],
                                'terms': [], 'first_support_item': i, 'scope_items': len(idxs)}
        return {'level': 1 if idxs else 0, 'gradable': True, 'shape': shape,
                'reason': 'surrounding_incomplete', 'entities': [], 'terms': [],
                'first_support_item': None, 'scope_items': len(idxs)}

    if not entities:
        gradable = bool(parsed['idents']) and shape != 'OPEN'
        # a DO/OPERATIONS question whose entity is declared nowhere in the pack is a real 0;
        # an OPEN prose question with nothing bindable is outside v1's unit (design gap, §3).
        return {'level': 0, 'gradable': gradable, 'shape': shape,
                'reason': 'entity_absent_open' if not gradable else 'entity_not_declared',
                'entities': [], 'terms': terms, 'first_support_item': None, 'scope_items': len(idxs)}

    results, level2, any_decl = [], True, False
    for name in entities:
        best = 'no_decl'
        for i in idxs:
            ok, why, quotes = _entity_in_item(name, items[i]['content'], shape)
            if ok:
                results.append({'name': name, 'satisfied': True, 'item': i, 'quote': quotes[0]})
                best = None
                break
            if why == 'decl_elsewhere' or why.startswith('body_'):
                any_decl = True
            if best == 'no_decl' or best is None:
                best = why
        if best is not None:
            level2 = False
            results.append({'name': name, 'satisfied': False, 'reason': best})
    # terms must co-occur with a satisfied entity in one item
    if level2 and terms:
        first = next(r for r in results if r['satisfied'])
        content = items[first['item']]['content']
        missing = [t for t in terms if t not in content]
        if missing:
            level2 = False
            results.append({'name': '<terms>', 'satisfied': False, 'reason': 'terms_missing:' + ','.join(missing)})

    level = 2 if level2 else (1 if (any_decl or any(r.get('satisfied') for r in results)) else 0)
    fs = next((r['item'] for r in results if r.get('item') is not None), None)
    return {'level': level, 'gradable': True, 'shape': shape,
            'reason': 'ok' if level == 2 else 'incomplete',
            'entities': results, 'terms': terms, 'first_support_item': fs, 'scope_items': len(idxs)}


def verify_quotes(verdict, pack) -> list:
    bad = []
    for e in verdict.get('entities', []):
        if e.get('item') is None:
            continue
        if e.get('quote') not in pack['items'][e['item']]['content']:
            bad.append(e['name'])
    return bad
