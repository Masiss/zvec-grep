#!/usr/bin/env python3
"""Run a command while holding native-cache locks through its process tree."""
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


def _group_exists(group_id: int) -> bool:
    try:
        os.killpg(group_id, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def _signal_group(group_id: int, signum: int) -> None:
    try:
        os.killpg(group_id, signum)
    except ProcessLookupError:
        pass


def _wait_group(group_id: int, timeout: float) -> bool:
    deadline = time.monotonic() + timeout
    while _group_exists(group_id):
        if time.monotonic() >= deadline:
            return False
        time.sleep(0.05)
    return True


def _create_windows_job():
    import ctypes
    from ctypes import wintypes

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)

    class BasicLimitInformation(ctypes.Structure):
        _fields_ = [
            ("PerProcessUserTimeLimit", ctypes.c_longlong),
            ("PerJobUserTimeLimit", ctypes.c_longlong),
            ("LimitFlags", wintypes.DWORD),
            ("MinimumWorkingSetSize", ctypes.c_size_t),
            ("MaximumWorkingSetSize", ctypes.c_size_t),
            ("ActiveProcessLimit", wintypes.DWORD),
            ("Affinity", ctypes.c_size_t),
            ("PriorityClass", wintypes.DWORD),
            ("SchedulingClass", wintypes.DWORD),
        ]

    class IoCounters(ctypes.Structure):
        _fields_ = [
            ("ReadOperationCount", ctypes.c_ulonglong),
            ("WriteOperationCount", ctypes.c_ulonglong),
            ("OtherOperationCount", ctypes.c_ulonglong),
            ("ReadTransferCount", ctypes.c_ulonglong),
            ("WriteTransferCount", ctypes.c_ulonglong),
            ("OtherTransferCount", ctypes.c_ulonglong),
        ]

    class ExtendedLimitInformation(ctypes.Structure):
        _fields_ = [
            ("BasicLimitInformation", BasicLimitInformation),
            ("IoInfo", IoCounters),
            ("ProcessMemoryLimit", ctypes.c_size_t),
            ("JobMemoryLimit", ctypes.c_size_t),
            ("PeakProcessMemoryUsed", ctypes.c_size_t),
            ("PeakJobMemoryUsed", ctypes.c_size_t),
        ]

    class BasicAccountingInformation(ctypes.Structure):
        _fields_ = [
            ("TotalUserTime", ctypes.c_longlong),
            ("TotalKernelTime", ctypes.c_longlong),
            ("ThisPeriodTotalUserTime", ctypes.c_longlong),
            ("ThisPeriodTotalKernelTime", ctypes.c_longlong),
            ("PageFaultCount", wintypes.DWORD),
            ("TotalProcesses", wintypes.DWORD),
            ("ActiveProcesses", wintypes.DWORD),
            ("TotalTerminatedProcesses", wintypes.DWORD),
        ]

    job = kernel.CreateJobObjectW(None, None)
    if not job:
        raise ctypes.WinError(ctypes.get_last_error())
    limits = ExtendedLimitInformation()
    limits.BasicLimitInformation.LimitFlags = 0x00002000  # KILL_ON_JOB_CLOSE
    if not kernel.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits)):
        error = ctypes.WinError(ctypes.get_last_error())
        kernel.CloseHandle(job)
        raise error
    return kernel, job, BasicAccountingInformation


def _assign_windows_job(kernel, job, child: subprocess.Popen) -> None:
    import ctypes
    from ctypes import wintypes

    process_handle = wintypes.HANDLE(int(child._handle))
    if not kernel.AssignProcessToJobObject(job, process_handle):
        raise ctypes.WinError(ctypes.get_last_error())


def _terminate_windows_job(kernel, job) -> None:
    kernel.TerminateJobObject(job, 1)


def _windows_job_empty(kernel, job, accounting_type, timeout: float) -> bool:
    import ctypes

    deadline = time.monotonic() + timeout
    while True:
        info = accounting_type()
        if not kernel.QueryInformationJobObject(
            job, 1, ctypes.byref(info), ctypes.sizeof(info), None
        ):
            raise ctypes.WinError(ctypes.get_last_error())
        if info.ActiveProcesses == 0:
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(0.05)


def _child_launcher(argv: list[str]) -> int:
    if not argv or sys.stdin.buffer.readline() != b"run\n":
        return 125
    try:
        child = subprocess.Popen(argv)
        return child.wait()
    except OSError as error:
        print(f"native cache command launch failed: {error}", file=sys.stderr)
        return 125


def _wait_for_child(child: subprocess.Popen, pending_signals: list[int], job) -> int:
    cancel_started = None
    forced = False
    while True:
        if pending_signals and cancel_started is None:
            cancel_started = time.monotonic()
        if cancel_started is not None and not forced and time.monotonic() - cancel_started >= 5:
            if os.name == "nt":
                _terminate_windows_job(job[0], job[1])
            else:
                _signal_group(child.pid, signal.SIGKILL)
            forced = True
        try:
            return child.wait(timeout=0.1)
        except subprocess.TimeoutExpired:
            continue


def _finish_process_tree(child: subprocess.Popen, job) -> bool:
    if os.name == "nt":
        kernel, handle, accounting_type = job
        try:
            if _windows_job_empty(kernel, handle, accounting_type, 5):
                return True
            _terminate_windows_job(kernel, handle)
            return _windows_job_empty(kernel, handle, accounting_type, 5)
        except OSError as error:
            print(f"native cache process-job cleanup failed: {error}", file=sys.stderr)
            _terminate_windows_job(kernel, handle)
            return False

    if not _group_exists(child.pid):
        return True
    _signal_group(child.pid, signal.SIGTERM)
    if _wait_group(child.pid, 5):
        return True
    _signal_group(child.pid, signal.SIGKILL)
    return _wait_group(child.pid, 5)


def main(argv: list[str]) -> int:
    if argv and argv[0] == "--child-launcher":
        return _child_launcher(argv[1:])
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
    job = None
    tree_finished = False
    pending_signals: list[int] = []
    previous_handlers = {}
    try:
        for path in lock_paths:
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            handle = open(path, "a+b")
            acquire(handle)
            handles.append(handle)

        def forward(signum, _frame):
            pending_signals.append(signum)
            if child is None:
                return
            if os.name == "nt":
                if job is not None:
                    _terminate_windows_job(job[0], job[1])
            else:
                _signal_group(child.pid, signum)

        for name in ("SIGINT", "SIGTERM", "SIGHUP"):
            signum = getattr(signal, name, None)
            if signum is not None:
                previous_handlers[signum] = signal.getsignal(signum)
                signal.signal(signum, forward)

        if os.name == "nt":
            job = _create_windows_job()
            child = subprocess.Popen(
                [sys.executable, str(Path(__file__).resolve()), "--child-launcher", *command],
                stdin=subprocess.PIPE,
            )
            _assign_windows_job(job[0], job[1], child)
            if pending_signals:
                _terminate_windows_job(job[0], job[1])
            else:
                assert child.stdin is not None
                child.stdin.write(b"run\n")
                child.stdin.close()
        else:
            child = subprocess.Popen(
                command,
                start_new_session=True,
                pass_fds=tuple(handle.fileno() for handle in handles),
            )
            for signum in pending_signals:
                _signal_group(child.pid, signum)

        result = _wait_for_child(child, pending_signals, job)
        tree_finished = _finish_process_tree(child, job)
        if not tree_finished:
            print("native cache process tree did not stop; lock remains held during cleanup", file=sys.stderr)
            return 125
        return result
    except OSError as error:
        print(f"native cache lock operation failed: {error}", file=sys.stderr)
        return 125
    finally:
        if child is not None and not tree_finished:
            if os.name == "nt" and job is not None:
                _terminate_windows_job(job[0], job[1])
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass
            elif os.name != "nt":
                _signal_group(child.pid, signal.SIGTERM)
                if child.poll() is None:
                    try:
                        child.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        _signal_group(child.pid, signal.SIGKILL)
                _wait_group(child.pid, 5)
        if os.name == "nt" and job is not None:
            job[0].CloseHandle(job[1])
        for signum, handler in previous_handlers.items():
            signal.signal(signum, handler)
        for handle in reversed(handles):
            handle.close()


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
