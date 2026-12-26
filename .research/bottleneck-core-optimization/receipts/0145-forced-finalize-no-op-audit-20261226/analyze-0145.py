#!/usr/bin/env python3
"""Re-aggregate existing forced-finalize stages and native spans; runs no benchmark."""
from __future__ import annotations
import hashlib, json
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
REC = Path(__file__).resolve().parent
RUN_ROOTS = [
    ROOT / ".research/bottleneck-core-optimization/receipts/0135-clean-window-large-abba-20261226",
    ROOT / ".research/bottleneck-core-optimization/receipts/0136-clean-window-large-abba-20261226",
    ROOT / ".research/bottleneck-core-optimization/receipts/0137-counterbalanced-clean-pair-20261226",
]
NATIVE_PROFILE = ROOT / ".research/bottleneck-core-optimization/receipts/0130-native-write-campaign-20261225/cpp-finalize-profile-v1/large-4300.native-profile.log"
STAGES = {
    "index_forced_seal_fragments", "index_forced_build_fragment_indexes",
    "index_forced_seal_scalars", "index_forced_build_scalar_indexes",
}

def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()

def walk(value):
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)

samples = []
source_hashes = {}
for base in RUN_ROOTS:
    for path in sorted(base.rglob("*.operations.json")):
        try:
            data = json.loads(path.read_text())
        except (OSError, json.JSONDecodeError):
            continue
        found = [
            {"name": item["name"], "duration_micros": item.get("duration_micros"), "count": item.get("count")}
            for item in walk(data)
            if item.get("name") in STAGES
        ]
        if found:
            rel = path.relative_to(ROOT).as_posix()
            source_hashes[rel] = digest(path)
            samples.append({"path": rel, "stages": found})

native = defaultdict(lambda: {"count": 0, "wall_ns": 0, "thread_cpu_ns": 0})
native_hash = digest(NATIVE_PROFILE)
for line in NATIVE_PROFILE.read_text(errors="replace").splitlines():
    fields = {}
    for part in line.split():
        if "=" in part:
            key, value = part.split("=", 1)
            fields[key] = value
    if fields.get("event") not in {"segment_flush_stage", "collection_flush_stage", "segment_finalize"}:
        continue
    stage = fields.get("stage", "?")
    row = native[f"{fields['event']}:{stage}"]
    row["count"] += 1
    row["wall_ns"] += int(fields.get("wall_ns", "0"))
    row["thread_cpu_ns"] += int(fields.get("thread_cpu_ns", "0"))

out = {
    "purpose": "source-backed no-op/ROI audit; no new measurement was run",
    "operation_stage_samples": samples,
    "native_profile_span_sums": dict(native),
    "source_sha256": {**source_hashes, NATIVE_PROFILE.relative_to(ROOT).as_posix(): native_hash},
    "interpretation": {
        "max_fragment_build_stage_us": max((s["duration_micros"] or 0 for x in samples for s in x["stages"] if s["name"] == "index_forced_build_fragment_indexes"), default=0),
        "max_scalar_build_stage_us": max((s["duration_micros"] or 0 for x in samples for s in x["stages"] if s["name"] == "index_forced_build_scalar_indexes"), default=0),
        "native_profile_note": "Span totals are aggregate spans across objects/threads and are not additive to the Rust wall-clock stage durations.",
    },
}
(REC / "stage-summary.json").write_text(json.dumps(out, indent=2) + "\n")
print(f"wrote {REC / 'stage-summary.json'}; runs={len(samples)}; native_event_groups={len(native)}")
