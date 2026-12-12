import importlib.util
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("analyze-profile.py")
spec = importlib.util.spec_from_file_location("analyze_profile", SCRIPT)
module = importlib.util.module_from_spec(spec)
assert spec.loader
spec.loader.exec_module(module)


class AnalyzeProfileTests(unittest.TestCase):
    def test_exclusive_subtracts_union_of_overlapping_direct_children(self):
        rows = [
            {"record": "header", "schema_version": 1},
            {"record": "event", "operation_id": "op", "span_id": 1,
             "parent_span_id": None, "name": "parent", "start_ns": 0,
             "end_ns": 100, "inclusive_wall_ns": 100, "semantics": "wall"},
            {"record": "event", "operation_id": "op", "span_id": 2,
             "parent_span_id": 1, "name": "child-a", "start_ns": 10,
             "end_ns": 50, "inclusive_wall_ns": 40, "semantics": "wall"},
            {"record": "event", "operation_id": "op", "span_id": 3,
             "parent_span_id": 1, "name": "child-b", "start_ns": 30,
             "end_ns": 70, "inclusive_wall_ns": 40, "semantics": "wall"},
        ]
        events = module.analyze(rows)["derived_events"]
        self.assertEqual(events[0]["exclusive_wall_ns"], 40)

    def test_accumulated_entries_are_not_misreported_as_wall_exclusive(self):
        rows = [
            {"record": "header", "schema_version": 1},
            {"record": "event", "operation_id": "op", "span_id": 1,
             "parent_span_id": None, "name": "stage", "start_ns": 0,
             "end_ns": 100, "duration_ns": 100, "count": 2,
             "inclusive_wall_ns": None, "semantics": "accumulated"},
        ]
        result = module.analyze(rows)
        self.assertEqual(result["derived_events"], [])
        self.assertEqual(result["accumulated_events"][0]["name"], "stage")
        self.assertEqual(result["accumulated_events"][0]["duration_ns"], 100)


if __name__ == "__main__":
    unittest.main()
