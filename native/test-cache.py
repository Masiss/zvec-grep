#!/usr/bin/env python3
"""Focused tests for native profile fingerprints, stamps, and cross-process locks."""
from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run_build(script: Path, args: list[str], cache: Path, **updates: str) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    env.update({"ZVEC_NATIVE_CACHE_ROOT": str(cache), **updates})
    return subprocess.run(["bash", str(script), *args], env=env, text=True, capture_output=True)


def test_fingerprint_and_stamps(tmp: Path) -> None:
    fixture = tmp / "fixture"
    native = fixture / "native"
    (native / "patches").mkdir(parents=True)
    shutil.copy2(ROOT / "native/build.sh", native / "build.sh")
    shutil.copy2(ROOT / "native/cache-lock.py", native / "cache-lock.py")
    shutil.copy2(ROOT / "native/ci-sdk.sh", native / "ci-sdk.sh")
    (native / "zvec-pin.txt").write_text("test-pin\n")
    (native / "patches/0001-test.patch").write_text("test patch input\n")
    verify = native / "verify.sh"
    verify.write_text("#!/usr/bin/env bash\nset -euo pipefail\n[ -s \"$1/libzvec_c_api.so\" ]\n")
    verify.chmod(0o755)
    build = native / "build.sh"
    cache = tmp / "shared-cache"
    out = tmp / "sdk"
    out.mkdir()
    (out / "libzvec_c_api.so").write_bytes(b"fake test artifact")

    base = run_build(build, ["--fingerprint"], cache).stdout.strip()
    changed_flags = run_build(build, ["--fingerprint"], cache, CMAKE_ARGS="-DTEST=1").stdout.strip()
    changed_profile = run_build(build, ["--fingerprint"], cache, ZVEC_NATIVE_PROFILE="other").stdout.strip()
    fixture2 = tmp / "second-worktree"
    shutil.copytree(native, fixture2 / "native")
    same_from_other_worktree = run_build(fixture2 / "native/build.sh", ["--fingerprint"], cache).stdout.strip()
    assert len(base) == 64 and base != changed_flags and base != changed_profile
    assert base == same_from_other_worktree, "identical worktrees should share a profile key"

    profile = "test-release-profile"
    stamped = run_build(build, ["--write-stamp", str(out)], cache, ZVEC_NATIVE_PROFILE=profile)
    assert stamped.returncode == 0, stamped.stderr
    assert run_build(build, ["--check", str(out)], cache, ZVEC_NATIVE_PROFILE=profile).returncode == 0
    assert run_build(build, ["--check-profile", str(out)], cache, ZVEC_NATIVE_PROFILE=profile).returncode == 0
    assert run_build(build, ["--check-profile", str(out)], cache, ZVEC_NATIVE_PROFILE=profile,
                     CMAKE_ARGS="-DTEST=1").returncode != 0
    assert run_build(build, ["--check-profile", str(out)], cache, ZVEC_NATIVE_PROFILE=profile,
                     ZVEC_SOURCE_DIR=str(tmp / "different-source")).returncode != 0

    artifact_key = (out / ".stamp").read_text().splitlines()[0]
    artifact = cache / "artifacts" / artifact_key
    artifact.mkdir(parents=True)
    shutil.copy2(out / "libzvec_c_api.so", artifact / "libzvec_c_api.so")
    shutil.copy2(out / ".stamp", artifact / ".stamp")
    restored = tmp / "restored-sdk"
    result = run_build(build, ["--restore", str(restored)], cache, ZVEC_NATIVE_PROFILE=profile)
    assert result.returncode == 0, result.stderr
    assert run_build(build, ["--check", str(restored)], cache, ZVEC_NATIVE_PROFILE=profile).returncode == 0

    (out / "libzvec_c_api.so").write_bytes(b"modified artifact")
    assert run_build(build, ["--check", str(out)], cache, ZVEC_NATIVE_PROFILE=profile).returncode != 0
    assert run_build(build, ["--check", str(out)], cache, ZVEC_NATIVE_PROFILE=profile,
                     CMAKE_ARGS="-DTEST=1").returncode != 0


def test_lock_serializes_processes(tmp: Path) -> None:
    lock = ROOT / "native/cache-lock.py"
    lock_file = tmp / "locks/profile.lock"
    active = tmp / "active"
    overlap = tmp / "overlap"
    child = (
        "from pathlib import Path; import sys,time; "
        "active,overlap=map(Path,sys.argv[1:]); "
        "overlap.write_text('yes') if active.exists() else None; "
        "active.write_text('held'); time.sleep(.2); active.unlink(missing_ok=True)"
    )
    command = [sys.executable, "-c", child, str(active), str(overlap)]
    processes = [
        subprocess.Popen([sys.executable, str(lock), str(lock_file), "--", *command])
        for _ in range(2)
    ]
    statuses = [process.wait(timeout=10) for process in processes]
    assert statuses == [0, 0], statuses
    assert not overlap.exists(), "same-profile lock allowed concurrent mutation"


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="native-cache-test-", dir=ROOT / ".tmp") as directory:
        tmp = Path(directory)
        test_fingerprint_and_stamps(tmp)
        test_lock_serializes_processes(tmp)
    print("native cache tests passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
