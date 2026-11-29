#!/usr/bin/env python3
"""Re-derive every numeric claim in docs/rag/checks.jsonl from its artifact.

A claim is only good for a receipt if the number is reproducible from the file the run
wrote, so this tool reads the artifact instead of trusting the note.
"""
import hashlib, json, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFAULT_CHECKS = os.path.join(ROOT, "docs", "rag", "checks.jsonl")
MISSING = object()

def load(path):
    path = os.path.expanduser(path)
    path = os.path.join(ROOT, path) if not os.path.isabs(path) else path
    if not os.path.isfile(path):
        raise LookupError(f"missing artifact {path}")
    with open(path, "rb") as handle:
        return handle.read()

def classify(raw):
    text = raw.decode("utf-8", "replace")
    try:
        return "json", json.loads(text)
    except json.JSONDecodeError:
        pass
    lines = [line for line in text.splitlines() if line.strip()]
    try:
        if len(lines) > 1:
            return "jsonl", [json.loads(line) for line in lines]
    except json.JSONDecodeError:
        pass
    return "text", text

def at_pointer(data, pointer):
    cur = data
    for part in pointer.split("."):
        if isinstance(cur, dict) and part in cur:
            cur = cur[part]
        elif isinstance(cur, list) and part.lstrip("-").isdigit() and -len(cur) <= int(part) < len(cur):
            cur = cur[int(part)]
        else:
            return MISSING
    return cur

def value_of(kind, payload, pointer):
    if not pointer:
        return payload if kind == "json" else MISSING
    if kind == "json":
        return at_pointer(payload, pointer)
    if kind == "text":  # a log states the value as `<label> <number>` on one line
        match = re.search(rf"(?<![\w-]){re.escape(pointer)}\s+(-?\d+(?:\.\d+)?)", payload)
        if not match:
            return MISSING
        return float(match.group(1)) if "." in match.group(1) else int(match.group(1))
    return MISSING

def same(got, expect):
    if got is MISSING or isinstance(got, (dict, list)):
        return False
    if isinstance(got, bool) or isinstance(expect, bool):
        return got is expect
    if isinstance(got, (int, float)) and isinstance(expect, (int, float)):
        return float(got) == float(expect)
    return got == expect
def fmt(value):
    if value is MISSING:
        return "<missing>"
    if isinstance(value, (dict, list)):
        text = json.dumps(value, sort_keys=True)
        return text if len(text) <= 80 else text[:77] + "..."
    return str(int(value)) if isinstance(value, float) and value.is_integer() else str(value)
def crosstab(rows):
    counts = {"all_hit_and_answered": 0, "all_hit_not_answered": 0, "not_all_hit_answered": 0, "neither": 0}
    for row in rows:
        if row.get("gradable") is not True:
            continue
        hit, answered = row.get("all_hit") is True, (row.get("level") or 0) >= 2
        key = ("all_hit_and_answered" if answered else "all_hit_not_answered") if hit else \
              ("not_all_hit_answered" if answered else "neither")
        counts[key] += 1
    return counts

def check_control(chk, kind, payload):
    pointer, expect = chk.get("pointer"), chk["expect"]
    got = value_of(kind, payload, pointer)
    if got is MISSING:
        where = "pointer" if kind == "json" else "label"
        return False, expect, got, f"{where} '{pointer}' not present in {kind} artifact"
    ok = same(got, expect)
    return ok, expect, got, "" if ok else "artifact disagrees with the claim"

def check_bounds(chk, kind, payload):
    got = value_of(kind, payload, chk.get("pointer"))
    if got is MISSING or isinstance(got, (dict, list)):
        return False, chk["expect"], got, "no numeric value to compare"
    ok = float(got) <= float(chk["expect"])
    return ok, chk["expect"], got, "" if ok else "above the allowed bound"

def check_provenance(chk, kind, payload, raw):
    pointer, expect = chk.get("pointer"), chk["expect"]
    got = value_of(kind, payload, pointer)
    if got is MISSING:
        return False, expect, got, f"pointer '{pointer}' not present in artifact"
    if not same(got, expect):
        return False, expect, got, "artifact disagrees with the claim"
    return True, expect, got, f"{pointer} = {fmt(got)} sha256={hashlib.sha256(raw).hexdigest()} note: {chk.get('note', '')}"

def check_sum(chk, kind, payload):
    parts, expect = chk.get("parts") or {}, chk["expect"]
    total = sum(parts.values())
    if total != expect:
        return False, expect, total, f"parts sum to {total}, not {expect}"
    rows = payload if isinstance(payload, list) else []
    gradable = rows and all(isinstance(r, dict) and {"gradable", "all_hit", "level"} <= r.keys() for r in rows)
    if kind == "jsonl" and gradable:
        recomputed = crosstab(rows)
        drift = {k: (parts.get(k, 0), recomputed.get(k, 0)) for k in set(parts) | set(recomputed)
                 if parts.get(k, 0) != recomputed.get(k, 0)}
        if drift:
            return False, parts, ", ".join(f"{k} {w}->{n}" for k, (w, n) in sorted(drift.items())), \
                "cross-tab recomputed from the JSONL rows disagrees with the claim"
        return True, expect, total, ""
    if kind == "json" and rows:
        if len(rows) != expect:
            return False, expect, len(rows), "artifact row count does not match the claimed total"
        return True, expect, total, f"{len(rows)} per-unit rows; split not machine-checked"
    return True, expect, total, "prose artifact: only the parts-sum could be checked"

def check_unit(chk, kind, payload):
    rows = payload if isinstance(payload, list) else []
    ok = kind == "jsonl" or bool(rows and all(isinstance(r, (dict, list)) for r in rows))
    return ok, "per-unit rows", f"{len(rows)} {kind} rows", "" if ok else "artifact is a single aggregate"

def fail(chk, got, detail):
    return {"id": chk["id"], "status": "fail", "kind": chk["kind"], "expected": chk.get("expect"),
            "got": got, "reason": detail, "detail": detail}

def run(chk):
    raw = load(chk["artifact"])
    kind, payload = classify(raw)
    result = (False, chk.get("expect"), MISSING, f"unknown kind '{chk['kind']}'")
    if chk["kind"] == "sha":
        got = hashlib.sha256(raw).hexdigest()
        ok = got == chk["expect"].lower()
        result = (ok, chk["expect"], got, "" if ok else "artifact bytes are not the pinned binary/data")
    elif chk["kind"] == "control":
        result = check_control(chk, kind, payload)
    elif chk["kind"] == "bounds":
        result = check_bounds(chk, kind, payload)
    elif chk["kind"] == "provenance":
        result = check_provenance(chk, kind, payload, raw)
    elif chk["kind"] == "sum":
        result = check_sum(chk, kind, payload)
    elif chk["kind"] == "unit":
        result = check_unit(chk, kind, payload)
    ok, expect, got, detail = result
    return {"id": chk["id"], "status": "pass" if ok else "fail", "kind": chk["kind"],
            "expected": expect if isinstance(expect, (int, float, str)) else fmt(expect),
            "got": got if isinstance(got, (int, float, str)) else fmt(got),
            "reason": "" if ok else detail, "detail": detail}

def main(argv):
    checks_path, as_json, args = DEFAULT_CHECKS, False, list(argv)
    while args:
        arg = args.pop(0)
        if arg == "--json":
            as_json = True
        elif arg == "--checks" and args:
            checks_path = args.pop(0)
        else:
            print("usage: verify.py [--checks PATH] [--json]", file=sys.stderr)
            return 2
    results = []
    with open(checks_path, encoding="utf-8") as handle:
        for line in handle:
            if not line.strip():
                continue
            chk = json.loads(line)
            try:
                results.append(run(chk))
            except LookupError as exc:
                results.append(fail(chk, "<missing>", str(exc)))
            except Exception as exc:  # a broken artifact must never crash the verifier
                results.append(fail(chk, "<error>", f"{type(exc).__name__}: {exc}"))
    passed = sum(1 for r in results if r["status"] == "pass")
    if as_json:
        json.dump({"checks": results, "pass": passed, "fail": len(results) - passed}, sys.stdout, indent=1)
        sys.stdout.write("\n")
    else:
        for r in results:
            if r["status"] == "pass":
                print(f"PASS {r['id']}" + (f": {r['detail']}" if r["detail"] else ""))
            else:
                print(f"FAIL {r['id']}: expected {fmt(r['expected'])}, got {fmt(r['got'])} ({r['reason']})")
        print(f"{len(results)} checks: {passed} pass, {len(results) - passed} fail")
    return 1 if len(results) - passed else 0

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
