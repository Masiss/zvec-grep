from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from switch_guard import require_supported_switches


class SwitchGuardTests(unittest.TestCase):
    def test_accepts_binary_with_all_required_switches(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "zg"
            binary.write_bytes(b"ELF ZVEC_RAG_FRAGMENT_FLOW ZVEC_RAG_EVIDENCE_PACK_FILE")

            require_supported_switches(
                binary,
                {"ZVEC_RAG_FRAGMENT_FLOW", "ZVEC_RAG_EVIDENCE_PACK_FILE"},
            )

    def test_rejects_binary_missing_required_switch(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "zg"
            binary.write_bytes(b"ELF ZVEC_RAG_FRAGMENT_FLOW")

            with self.assertRaisesRegex(SystemExit, "ZVEC_RAG_EVIDENCE_PACK_FILE"):
                require_supported_switches(
                    binary,
                    {"ZVEC_RAG_FRAGMENT_FLOW", "ZVEC_RAG_EVIDENCE_PACK_FILE"},
                )


if __name__ == "__main__":
    unittest.main()
