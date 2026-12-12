#!/usr/bin/env python3
"""Derive exclusive wall time from detailed zvec-grep JSONL profiling receipts."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Any


def analyze(records: list[dict[str, Any]]) -> dict[str, Any]:
    headers = [row for row in records if row.get("record") == "header"]
    if not headers or headers[0].get("schema_version") != 1:
        raise ValueError("receipt must start with supported schema_version 1 header")
    events = [row for row in records if row.get("record") == "event"]
    children: dict[tuple[str, int], list[tuple[int, int]]] = {}
    for event in events:
        parent = event.get("parent_span_id")
        if event.get("semantics") == "wall" and parent is not None:
            children.setdefault((event["operation_id"], parent), []).append(
                (event["start_ns"], event["end_ns"])
            )

    derived = []
    for event in events:
        if event.get("semantics") != "wall":
            continue
        start, end = event["start_ns"], event["end_ns"]
        intervals = sorted(
            (max(start, left), min(end, right))
            for left, right in children.get(
                (event["operation_id"], event["span_id"]), []
            )
            if right > start and left < end
        )
        child_union = 0
        merged_start = merged_end = None
        for left, right in intervals:
            if merged_start is None:
                merged_start, merged_end = left, right
            elif left <= merged_end:
                merged_end = max(merged_end, right)
            else:
                child_union += merged_end - merged_start
                merged_start, merged_end = left, right
        if merged_start is not None:
            child_union += merged_end - merged_start
        inclusive = event.get("inclusive_wall_ns", end - start)
        derived.append(
            {
                "operation_id": event["operation_id"],
                "span_id": event["span_id"],
                "parent_span_id": event.get("parent_span_id"),
                "name": event["name"],
                "inclusive_wall_ns": inclusive,
                "exclusive_wall_ns": max(0, inclusive - child_union),
                "semantics": "wall",
            }
        )
    accumulated = [
        {
            "operation_id": event["operation_id"],
            "name": event["name"],
            "duration_ns": event["duration_ns"],
            "count": event.get("count", 1),
            "semantics": "accumulated",
        }
        for event in events
        if event.get("semantics") == "accumulated"
    ]
    summaries = [row for row in records if row.get("record") == "summary"]
    return {
        "schema_version": 1,
        "derived_events": derived,
        "accumulated_events": accumulated,
        "summaries": summaries,
        "counters": [row for row in records if row.get("record") == "counter"],
        "resource_samples": [row for row in records if row.get("record") == "resource_sample"],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receipt", type=Path, help="detailed JSONL receipt")
    parser.add_argument("-o", "--output", type=Path, help="output JSON (default stdout)")
    args = parser.parse_args()
    records = [json.loads(line) for line in args.receipt.read_text().splitlines() if line.strip()]
    result = json.dumps(analyze(records), indent=2) + "\n"
    if args.output:
        args.output.write_text(result)
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
