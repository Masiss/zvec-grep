#!/usr/bin/env python3
"""Run a command while holding one or more portable native-cache locks."""
from __future__ import annotations

import os
import signal
import subprocess
import sys
import time
from pathlib import Path


def acquire(handle) -> None:
    if os.name == "nt":
        import msvcrt

        handle.seek(0, os.SEEK_END)
        if handle.tell() == 0:
            handle.write(b"\0")
            handle.flush()
        while True:
            try:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                return
            except OSError:
                time.sleep(0.1)
    else:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_EX)


def main(argv: list[str]) -> int:
    try:
        separator = argv.index("--")
    except ValueError:
        print("usage: cache-lock.py LOCK [LOCK ...] -- COMMAND [ARG ...]", file=sys.stderr)
        return 2
    lock_paths = sorted({str(Path(path).resolve()) for path in argv[:separator]})
    command = argv[separator + 1 :]
    if not lock_paths or not command:
        print("usage: cache-lock.py LOCK [LOCK ...] -- COMMAND [ARG ...]", file=sys.stderr)
        return 2

    handles = []
    child = None
    try:
        for path in lock_paths:
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            handle = open(path, "a+b")
            acquire(handle)
            handles.append(handle)

        child = subprocess.Popen(command)

        def forward(signum, _frame):
            if child is not None and child.poll() is None:
                child.send_signal(signum)

        for name in ("SIGINT", "SIGTERM", "SIGHUP"):
            signum = getattr(signal, name, None)
            if signum is not None:
                signal.signal(signum, forward)
        return child.wait()
    finally:
        if child is not None and child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        for handle in reversed(handles):
            handle.close()


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
