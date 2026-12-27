"""Fail closed when a historical RAG arm targets a binary without its switches."""

from __future__ import annotations

from collections.abc import Iterable
from pathlib import Path


def require_supported_switches(binary: Path, switches: Iterable[str]) -> None:
    required = set(switches)
    if not required:
        return
    try:
        image = binary.read_bytes()
    except OSError as error:
        raise SystemExit(f"cannot inspect experiment binary {binary}: {error}") from error

    missing = sorted(name for name in required if name.encode() not in image)
    if missing:
        names = ", ".join(missing)
        raise SystemExit(
            f"RAG experiment stopped before running: {binary} does not contain required "
            f"legacy environment switches: {names}. Select a historical build that supports "
            "these controls or update the experiment definition."
        )
