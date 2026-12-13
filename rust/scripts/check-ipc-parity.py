#!/usr/bin/env python3
"""Byte-parity check for Arrow IPC (.ipc) files across two index builds (G4).

Build the same corpus twice into two workspace roots and compare the
generated ``*.ipc`` files pairwise:

    <zg> --index <corpus-a> ...
    <zg> --index <corpus-b> ...
    python3 rust/scripts/check-ipc-parity.py <root-a> <root-b>

Files are matched first by path relative to each root, then (for leftovers)
by basename + size in sorted order. A pair passes when the sizes match and
either the bytes are identical, or every differing span is at most 8 bytes
with at most 256 differing bytes in total -- the fingerprint of the
per-row ``indexed_epoch_ms`` int64 values, which legitimately differ
between two builds run at different wall-clock times (G4). Anything else
is reported as a failure with the differing spans printed for inspection.

Exit status is 0 only when every pair passes and both sides have the same
number of matched files. A JSON summary is printed to stdout.

Measured with SDK 0033 with the 80-file harness corpus
(respectively default embedding concurrency and ``--embedding-concurrency 1``
plus the same ``ZG_SEGMENT_MAX_DOCS=1000``): 3-4 of 6 ``.ipc`` files were
byte-identical, but the entities collection differed in row order (tens of
thousands of bytes at equal size) even when serialized. Independent-build
byte parity is therefore refuted as a gate: commit/row order is not
deterministic across runs. Use this script to quantify differences (writer
regressions show up as large structural diffs), not as a pass/fail oracle
between independent builds. See G4 in
``rust/docs/post-snapshot-audit-20261213.md`` §6.
"""

import argparse
import hashlib
import json
import sys
from pathlib import Path


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def diff_spans(left: bytes, right: bytes) -> tuple[int, list[tuple[int, int]]]:
    """Return (differing byte count, [(start, end_exclusive), ...])."""
    spans: list[tuple[int, int]] = []
    total = 0
    start: int | None = None
    for offset, (a, b) in enumerate(zip(left, right)):
        if a != b:
            total += 1
            if start is None:
                start = offset
        elif start is not None:
            spans.append((start, offset))
            start = None
    if start is not None:
        spans.append((start, len(left)))
    return total, spans


def collect(root: Path, pattern: str) -> list[Path]:
    return sorted(p for p in root.rglob(pattern) if p.is_file())


def match_files(a_root: Path, b_root: Path, a_files: list[Path], b_files: list[Path]):
    """Pair files by relative path, then by (basename, size) leftovers."""
    pairs: list[tuple[Path, Path]] = []
    b_by_rel = {p.relative_to(b_root): p for p in b_files}
    used_b: set[Path] = set()
    leftover_a: list[Path] = []
    for path in a_files:
        rel = path.relative_to(a_root)
        match = b_by_rel.get(rel)
        if match is None:
            leftover_a.append(path)
        else:
            pairs.append((path, match))
            used_b.add(match)
    leftover_b = [p for p in b_files if p not in used_b]
    b_by_name_size: dict[tuple[str, int], list[Path]] = {}
    for path in leftover_b:
        b_by_name_size.setdefault((path.name, path.stat().st_size), []).append(path)
    for path in leftover_a:
        candidates = b_by_name_size.get((path.name, path.stat().st_size))
        if candidates:
            match = candidates.pop(0)
            pairs.append((path, match))
            used_b.add(match)
    unmatched = ([p for p in a_files if all(p is not a for a, _ in pairs)], [p for p in b_files if p not in used_b])
    return pairs, unmatched


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root_a", type=Path)
    parser.add_argument("root_b", type=Path)
    parser.add_argument("--glob", default="*.ipc")
    args = parser.parse_args()

    a_files = collect(args.root_a, args.glob)
    b_files = collect(args.root_b, args.glob)
    pairs, (unmatched_a, unmatched_b) = match_files(args.root_a, args.root_b, a_files, b_files)

    results = []
    failures = 0
    for a_path, b_path in sorted(pairs, key=lambda pair: str(pair[0])):
        a_bytes = a_path.read_bytes()
        b_bytes = b_path.read_bytes()
        entry = {
            "a": str(a_path),
            "b": str(b_path),
            "size_a": len(a_bytes),
            "size_b": len(b_bytes),
            "sha256_a": hashlib.sha256(a_bytes).hexdigest(),
            "sha256_b": hashlib.sha256(b_bytes).hexdigest(),
        }
        if len(a_bytes) != len(b_bytes):
            entry["verdict"] = "FAIL size differs"
            failures += 1
        elif a_bytes == b_bytes:
            entry["verdict"] = "PASS identical"
        else:
            differing, spans = diff_spans(a_bytes, b_bytes)
            entry["diff_bytes"] = differing
            entry["diff_spans"] = spans[:20]
            if differing <= 256 and all(end - start <= 8 for start, end in spans):
                entry["verdict"] = "PASS epoch-only differences"
            else:
                entry["verdict"] = "FAIL differences beyond epoch fields"
                failures += 1
        results.append(entry)

    if unmatched_a or unmatched_b:
        failures += 1

    summary = {
        "files_a": len(a_files),
        "files_b": len(b_files),
        "matched_pairs": len(pairs),
        "unmatched_a": [str(p) for p in unmatched_a],
        "unmatched_b": [str(p) for p in unmatched_b],
        "failures": failures,
        "pairs": results,
    }
    print(json.dumps(summary, indent=2))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
