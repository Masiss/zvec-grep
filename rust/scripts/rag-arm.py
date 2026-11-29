#!/usr/bin/env python3
"""Durable harness for one RAG evidence-pack arm over the five frozen cohorts.

Why this exists: the arm runners used before this one lived only in a cache directory and one ad-hoc
copy silently recorded no `hits`, which read as "0 hits" until the packs were rescored offline. This
script is the durable, single implementation:

* `hits` always come from the frozen `run_quality.score` path (imported, never reimplemented);
* every case records the delivered surface (bytes, items, distinct files) and the `selection:`
  diagnostics the binary printed under `--trace`, so an arm can explain *why* it stopped where it did;
* `--rescore` scores packs that already exist, so a harness defect is repaired without re-running the
  binary;
* `--baseline` compares two `RESULTS.json` files and reports the gate numbers (net(T19), losses and
  gains on the rest, total).

Usage:
    rag-arm.py BINARY OUT_DIR [--limit 50] [--extra-env JSON|@file] [--baseline RESULTS.json]
    rag-arm.py --rescore PACKS_DIR OUT_DIR [--baseline RESULTS.json]

`--rescore` expects the layout this script writes: `OUT_DIR/{cohort}-{case_id}/pack.json`.

`--oracle-spans DIR` sets `ZVEC_RAG_ORACLE_SPANS` per case from `DIR/{cohort}-{case_id}.json`
(the L2/h1 instrument of a `--features oracle-override` build); without the flag the variable
is cleared for every case so an ambient value cannot leak into the control arm.

The arm environment defaults to the recorded one (TES + answerability reserve + direct-file header
overlay on top of `PREFLIGHT-v3.1`); `--extra-env` overrides single variables of it, and
`--strip-env PREFIX` (repeatable) removes every merged key with that prefix afterwards. Stripping
`ZVEC_RAG_` therefore measures the product default path with the same cases and binary; the arm's own
mandatory variables are added by `run_case` after the strip, and the inherited process environment is
stripped too so an ambient `ZVEC_RAG_*` cannot re-enter the arm.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import pathlib
import re
import statistics
import subprocess
import sys
import time

SCHEMA_VERSION = 1
SCORE_VERSION = "v3.1"
CACHE = pathlib.Path(
    os.environ.get("ZVEC_RAG_CACHE", "/home/masis/.cache/zvec-grep")
)
PREFLIGHT = CACHE / "h3r10-index-fix-20261127/PREFLIGHT-v3.1.json"
SCORER = CACHE / "h3r10-index-fix-20261127/run_quality.py"
ORT_LIB = CACHE / "rag-answerability-20261128/port/lib/libonnxruntime.so.1"
T19_SET = CACHE / "rag-arch-20261128/wrongfile.json"
# The recorded arm over `PREFLIGHT-v3.1`: without these three the binary runs a different pipeline.
ARM_ENV = {
    "ZVEC_RAG_TARGETED_EVIDENCE": "1",
    "ZVEC_RAG_ANSWERABILITY_RESERVE": "1",
    "ZVEC_RAG_DIRECT_FILE_HEADERS": "1",
}
BENCHMARKS = {
    "v31": CACHE / "rag-narrow-recall-20261127/benchmark-v3.1.json",
    "B64": CACHE / "rag-blind-b64-20261127/batch.json",
    "H1": CACHE / "rag-answerability-20261128/benchmark-holdout.json",
    "H2": CACHE / "rag-answerability-20261128/benchmark-holdout2.json",
    "H3": CACHE / "rag-answerability-20261128/benchmark-holdout3.json",
}
SELECTION = re.compile(r"selection:(?P<body>.*)")
CAPS = re.compile(r"(?P<bytes>\d+)B/(?P<items>\d+)i")

# Keys of the `--trace` `selection:` line this harness records, in report order.
SELECTION_INT = ("candidates", "selected", "depth")
SELECTION_BOOL = ("truncated", "cap_bound")


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def load_scorer(path: pathlib.Path):
    spec = importlib.util.spec_from_file_location("rag_arm_scorer", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def load_cases() -> list[dict]:
    cases = []
    for cohort, path in BENCHMARKS.items():
        document = json.loads(path.read_text())
        for case in document["cases"] if isinstance(document, dict) else document:
            cases.append(dict(case, cohort=cohort))
    return cases


def t19_keys() -> set[tuple[str, str]]:
    wrong = json.loads(T19_SET.read_text())
    return {(row["cohort"], row["case"]) for row in wrong}


def parse_selection(stdout: str) -> dict | None:
    """Reads the `selection:` footer the CLI prints under `--trace`.

    A missing key is reported as `None`, never as a plausible-looking default: an older binary that
    does not print `delivered=` must be distinguishable from a binary that delivered zero bytes.
    """
    body = None
    for line in stdout.splitlines():
        match = SELECTION.search(line)
        if match:
            body = match.group("body")
    if body is None:
        return None
    field = lambda name: (re.search(rf"\b{name}=(\S+)", body) or [None, None])[1]
    budget = CAPS.search(field("budget") or "")
    delivered = CAPS.search(field("delivered") or "")
    selection = {
        "mode": field("mode"),
        "candidates": _int(field("candidates")),
        "selected": _int(field("selected")),
        "recall_depth": _int(field("depth")),
        "depth_truncated": _bool(field("truncated")),
        "item_budget": int(budget.group("items")) if budget else None,
        "byte_budget": int(budget.group("bytes")) if budget else None,
        "delivered_items": int(delivered.group("items")) if delivered else None,
        "delivered_bytes": int(delivered.group("bytes")) if delivered else None,
        "distinct_files": _int(field("files")),
        "items_cap_bound": _bool(field("cap_bound")),
    }
    layers = field("layers")
    selection["layers"] = layers.split(",") if layers else []
    return selection


def _int(raw: str | None) -> int | None:
    return int(raw) if raw is not None and raw.lstrip("-").isdigit() else None


def _bool(raw: str | None) -> bool | None:
    return None if raw is None else raw == "true"


def run_case(binary: pathlib.Path, out_dir: pathlib.Path, tmp: pathlib.Path, case: dict,
             base_env: dict, case_env: dict, corpora: dict, limit: int, caps: dict) -> dict:
    corpus = corpora[case["split"]]
    case_dir = out_dir / f"{case['cohort']}-{case['id']}"
    case_dir.mkdir(parents=True, exist_ok=True)
    pack = case_dir / "pack.json"
    if pack.exists():
        pack.unlink()
    env = dict(os.environ)
    env.update({
        "HOME": str(tmp / "home"),
        "TMPDIR": str(tmp / "tmp"),
        "ZVEC_GREP_HOME": str(tmp / "zg-home"),
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "PATH": "/usr/local/bin:/usr/bin:/bin",
        "ORT_DYLIB_PATH": str(ORT_LIB),
        "LD_LIBRARY_PATH": str(ORT_LIB.parent),
        "ZVEC_GREP_OBSERVABILITY": "1",
        "ZVEC_GREP_MODEL_CACHE": corpus["model_cache"],
        "ZVEC_RAG_EVIDENCE_PACK_FILE": str(pack),
    })
    env.update(base_env)
    # Per-case instrumentation (L2/h1 oracle spans): an ambient value must not leak
    # into the control arm, so the variable is cleared before `case_env` is applied.
    env.pop("ZVEC_RAG_ORACLE_SPANS", None)
    env.update(case_env)
    started = time.monotonic()
    completed = subprocess.run(
        [str(binary), "--hybrid", case["question"], "--fuse", "--limit", str(limit),
         "--preview", "short", "--trace", "--mode", "direct", "--refresh", "off",
         "--color", "never"],
        cwd=corpus["root"], env=env, capture_output=True,
    )
    wall_s = time.monotonic() - started
    if completed.returncode != 0 or not pack.exists():
        return {
            "cohort": case["cohort"],
            "case_id": case["id"],
            "error": completed.stderr.decode(errors="replace")[:160],
            "wall_s": round(wall_s, 3),
        }
    document = json.loads(pack.read_text())
    selection = parse_selection(completed.stdout.decode(errors="replace"))
    row = surface(document, caps)
    row.update({
        "cohort": case["cohort"],
        "case_id": case["id"],
        "wall_s": round(wall_s, 3),
        "selection": selection,
        "error": None,
    })
    return row


def surface(pack: dict, caps: dict) -> dict:
    """The delivered surface as the pack records it.

    `items_cap_bound_pack` is derived from the pack alone, so a rescore can report the HR04 class
    without the binary; `selection.items_cap_bound` is what the binary itself measured.
    """
    bytes_delivered = sum(len(item["content"].encode()) for item in pack["items"])
    return {
        "bytes": bytes_delivered,
        "items": len(pack["items"]),
        "files": len({item["relative_path"] for item in pack["items"]}),
        "items_cap_bound_pack": len(pack["items"]) == caps["item"]
        and bytes_delivered < caps["byte"],
    }


def rescore_case(pack_root: pathlib.Path, case: dict, caps: dict) -> dict:
    pack = pack_root / f"{case['cohort']}-{case['id']}" / "pack.json"
    if not pack.exists():
        return {"cohort": case["cohort"], "case_id": case["id"], "error": "no pack.json"}
    row = surface(json.loads(pack.read_text()), caps)
    row.update({
        "cohort": case["cohort"],
        "case_id": case["id"],
        "wall_s": None,
        "selection": None,
        "error": None,
    })
    return row


def score_case(scorer, case: dict, pack: pathlib.Path, corpora: dict) -> dict:
    root = pathlib.Path(corpora[case["split"]]["root"])
    scored = scorer.score(case, json.loads(pack.read_text()), root, SCORE_VERSION)
    return {
        "hits": scored["semantic_hit_vector"],
        "hits_total": scored["semantic_hits"],
        "assertions": scored["semantic_assertions"],
        "integrity_errors": scored["integrity_errors"],
    }


def _packs_differ(current: dict, reference: dict) -> bool:
    """Compare two rows without assuming the historical runner recorded item counts."""
    if current.get("bytes") != reference.get("bytes"):
        return True
    current_items, reference_items = current.get("items"), reference.get("items")
    return (current_items is not None and reference_items is not None
            and current_items != reference_items)


def compare(baseline: pathlib.Path, rows: list[dict]) -> dict:
    # Baselines come in two shapes: this harness writes `cases`, the frozen pre-fix runners wrote
    # `rows` (with the same cohort/case_id keys). Accept both rather than reject a historical arm.
    payload = json.loads(baseline.read_text())
    entries = payload.get("cases") or payload.get("rows") or []
    reference = {(row["cohort"], row["case_id"]): row
                 for row in entries if not row.get("error")}
    current = {(row["cohort"], row["case_id"]): row for row in rows if not row.get("error")}
    t19 = t19_keys()
    shared = sorted(set(reference) & set(current))
    net19 = sum(sum(current[k]["hits"]) - sum(reference[k]["hits"]) for k in shared if k in t19)
    losses = [{"key": list(k), "off": sum(reference[k]["hits"]), "on": sum(current[k]["hits"])}
              for k in shared if k not in t19 and sum(current[k]["hits"]) < sum(reference[k]["hits"])]
    gains = [{"key": list(k), "off": sum(reference[k]["hits"]), "on": sum(current[k]["hits"])}
             for k in shared if k not in t19 and sum(current[k]["hits"]) > sum(reference[k]["hits"])]
    return {
        "baseline": str(baseline),
        "shared_cases": len(shared),
        "net_t19": net19,
        "t19_gains": sum(1 for k in shared
                         if k in t19 and sum(current[k]["hits"]) > sum(reference[k]["hits"])),
        "t19_losses": sum(1 for k in shared
                          if k in t19 and sum(current[k]["hits"]) < sum(reference[k]["hits"])),
        "gain_other": len(gains),
        "loss_other": len(losses),
        "total_net": sum(sum(current[k]["hits"]) - sum(reference[k]["hits"]) for k in shared),
        "packs_differing": sum(1 for k in shared if _packs_differ(current[k], reference[k])),
        "gains": gains,
        "losses": losses,
    }


def summarise(rows: list[dict], caps: dict) -> dict:
    scored = [row for row in rows if not row.get("error")]
    measured = [row for row in scored if row["wall_s"] is not None]
    bytes_all = [row["bytes"] for row in scored] or [0]
    return {
        "cases": len(rows),
        "scored": len(scored),
        "errors": len(rows) - len(scored),
        "hits": sum(row["hits_total"] for row in scored),
        "assertions": sum(row["assertions"] for row in scored),
        "integrity_errors": sum(len(row["integrity_errors"]) for row in scored),
        "bytes_median": statistics.median(bytes_all),
        "bytes_max": max(bytes_all),
        "items_median": statistics.median([row["items"] for row in scored] or [0]),
        "files_median": statistics.median([row["files"] for row in scored] or [0]),
        "over_byte_cap": sum(1 for row in scored if row["bytes"] > caps["byte"]),
        "over_item_cap": sum(1 for row in scored if row["items"] > caps["item"]),
        "items_cap_bound": sum(1 for row in scored
                               if (row["selection"] or {}).get("items_cap_bound")),
        "items_cap_bound_pack": sum(1 for row in scored if row["items_cap_bound_pack"]),
        "selection_measured": sum(1 for row in scored if row["selection"] is not None),
        "wall_s_mean": round(statistics.fmean([row["wall_s"] for row in measured]), 3)
        if measured else None,
        "wall_s_median": round(statistics.median([row["wall_s"] for row in measured]), 3)
        if measured else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("binary", nargs="?", help="zg binary to run")
    parser.add_argument("--rescore", metavar="PACKS_DIR",
                        help="score existing {cohort}-{case_id}/pack.json instead of running a binary")
    parser.add_argument("out_dir")
    parser.add_argument("--limit", type=int, default=50, help="recall limit per query group")
    parser.add_argument("--extra-env", default=None,
                        help="JSON object (or @file) of extra environment variables for the arm")
    parser.add_argument("--strip-env", action="append", default=[], metavar="PREFIX",
                        help="remove every merged environment key with this prefix (repeatable)")
    parser.add_argument("--baseline", default=None, help="RESULTS.json to compare against")
    parser.add_argument("--oracle-spans", metavar="DIR", default=None,
                        help="set ZVEC_RAG_ORACLE_SPANS per case from DIR/{cohort}-{case_id}.json")
    parser.add_argument("--byte-cap", type=int, default=24 * 1024)
    parser.add_argument("--item-cap", type=int, default=64)
    arguments = parser.parse_args()
    if (arguments.binary is None) == (arguments.rescore is None):
        parser.error("give exactly one of BINARY or --rescore PACKS_DIR")

    configuration = json.loads(PREFLIGHT.read_text())["configuration"]
    base_env = dict(configuration["base_environment"])
    base_env.update(ARM_ENV)
    corpora = configuration["corpora"]
    if arguments.extra_env:
        raw = arguments.extra_env
        if raw.startswith("@"):
            raw = pathlib.Path(raw[1:]).read_text()
        base_env.update(json.loads(raw))
    # Applied after the merge and before the case loop: `run_case` re-adds the variables it owns
    # (including `ZVEC_RAG_EVIDENCE_PACK_FILE`) and inherits `os.environ`, so the strip has to cover
    # both or an ambient switch could silently re-enter the arm.
    stripped = []
    for prefix in arguments.strip_env:
        for mapping in (base_env, os.environ):
            stripped.extend(key for key in list(mapping) if key.startswith(prefix))
            for key in [key for key in mapping if key.startswith(prefix)]:
                del mapping[key]
    scorer = load_scorer(SCORER)
    cases = load_cases()
    out_dir = pathlib.Path(arguments.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    tmp = out_dir / "_tmp"
    for name in ("home", "tmp", "zg-home"):
        (tmp / name).mkdir(parents=True, exist_ok=True)

    rows = []
    caps = {"byte": arguments.byte_cap, "item": arguments.item_cap}
    pack_root = pathlib.Path(arguments.rescore).resolve() if arguments.rescore else out_dir
    for case in cases:
        if arguments.rescore:
            row = rescore_case(pack_root, case, caps)
        else:
            case_env = {}
            if arguments.oracle_spans:
                spans = pathlib.Path(arguments.oracle_spans).resolve() / f"{case['cohort']}-{case['id']}.json"
                if spans.exists():
                    case_env["ZVEC_RAG_ORACLE_SPANS"] = str(spans)
            row = run_case(pathlib.Path(arguments.binary).resolve(), out_dir, tmp, case,
                           base_env, case_env, corpora, arguments.limit, caps)
            row["oracle_spans"] = bool(case_env)
        if row["error"] is None:
            pack = pack_root / f"{case['cohort']}-{case['id']}" / "pack.json"
            row.update(score_case(scorer, case, pack, corpora))
            gold = {reference["path"] for reference in case["source_refs"]}
            row["gold_any"] = bool(gold & {item["relative_path"] for item in
                                           json.loads(pack.read_text())["items"]})
        rows.append(row)
    rows.sort(key=lambda row: (row["cohort"], row["case_id"]))

    results = {
        "tool": "rag-arm.py",
        "schema_version": SCHEMA_VERSION,
        "mode": "rescore" if arguments.rescore else "run",
        "binary": None if arguments.rescore else {
            "path": str(pathlib.Path(arguments.binary).resolve()),
            "sha256": sha256(pathlib.Path(arguments.binary).resolve()),
        },
        "scorer": {"path": str(SCORER), "sha256": sha256(SCORER), "version": SCORE_VERSION},
        "baseline_env": base_env,
        "oracle_spans_dir": None if arguments.rescore or not arguments.oracle_spans
        else str(pathlib.Path(arguments.oracle_spans).resolve()),
        "oracle_spans_cases": sum(1 for row in rows if row.get("oracle_spans")),
        "stripped_env_prefixes": list(arguments.strip_env),
        "stripped_env_keys": sorted(set(stripped)),
        "limit": None if arguments.rescore else arguments.limit,
        "caps": {"byte": arguments.byte_cap, "item": arguments.item_cap},
        "summary": summarise(rows, {"byte": arguments.byte_cap, "item": arguments.item_cap}),        "cases": rows,
    }
    if arguments.baseline:
        results["compare"] = compare(pathlib.Path(arguments.baseline).resolve(), rows)
    (out_dir / "RESULTS.json").write_text(json.dumps(results, indent=1) + "\n")
    print(json.dumps({"mode": results["mode"], **results["summary"],
                      "compare": results.get("compare")}, indent=1), flush=True)
    return 0 if results["summary"]["errors"] == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
