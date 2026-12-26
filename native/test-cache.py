#!/usr/bin/env python3
"""Focused tests for native profile fingerprints, stamps, and cross-process locks."""
from __future__ import annotations

import os
import signal
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FINGERPRINT_ENV_INPUTS = (
    "CC", "CXX", "AR", "RANLIB", "AS", "LD",
    "CFLAGS", "CXXFLAGS", "CPPFLAGS", "LDFLAGS",
    "CPATH", "C_INCLUDE_PATH", "CPLUS_INCLUDE_PATH", "OBJC_INCLUDE_PATH",
    "LIBRARY_PATH", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "INCLUDE",
    "CMAKE_PREFIX_PATH", "CMAKE_INCLUDE_PATH", "CMAKE_LIBRARY_PATH",
    "CMAKE_PROGRAM_PATH", "CMAKE_FRAMEWORK_PATH", "CMAKE_FIND_ROOT_PATH",
    "CMAKE_GENERATOR", "CMAKE_C_COMPILER", "CMAKE_CXX_COMPILER",
    "CMAKE_TOOLCHAIN_FILE", "CMAKE_SYSROOT", "CMAKE_AR", "CMAKE_RANLIB",
    "CMAKE_MAKE_PROGRAM", "CMAKE_BUILD_TYPE", "CMAKE_INSTALL_PREFIX",
    "CMAKE_OSX_SYSROOT", "CMAKE_OSX_ARCHITECTURES", "CMAKE_OSX_DEPLOYMENT_TARGET",
    "SDKROOT", "ARCHFLAGS", "MACOSX_DEPLOYMENT_TARGET", "DEVELOPER_DIR", "SOURCE_DATE_EPOCH",
    "WindowsSdkDir", "WindowsSDKVersion", "VCToolsInstallDir", "UniversalCRTSdkDir", "UCRTVersion",
    "OpenSSL_ROOT", "OPENSSL_ROOT_DIR", "CMAKE_ARGS",
    "PKG_CONFIG", "PKG_CONFIG_PATH", "PKG_CONFIG_LIBDIR", "PKG_CONFIG_SYSROOT_DIR",
    "COMPILER_PATH", "GCC_EXEC_PREFIX", "VSCMD_VER", "VCToolsVersion", "MSYSTEM",
    "ZVEC_SOURCE_DIR",
)


def run_build(script: Path, args: list[str], cache: Path, **updates: str) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    for name in FINGERPRINT_ENV_INPUTS:
        env.pop(name, None)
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

    base = run_build(build, ["--fingerprint"], cache, CMAKE_ARGS="").stdout.strip()
    for name in FINGERPRINT_ENV_INPUTS:
        value = f"stage3-{name.lower()}"
        overrides = {name: value}
        if name != "CMAKE_ARGS":
            overrides["CMAKE_ARGS"] = ""
        changed = run_build(build, ["--fingerprint"], cache, **overrides).stdout.strip()
        assert changed != base, f"build input {name} did not change the cache fingerprint"

    dependency_file = tmp / "dependency.a"
    dependency_file.write_bytes(b"dependency-input-one")
    dependency_args_key = run_build(
        build, ["--fingerprint"], cache, CMAKE_ARGS=f"-DTEST_DEPENDENCY={dependency_file}"
    ).stdout.strip()
    dependency_file.write_bytes(b"dependency-input-two")
    changed_dependency_args = run_build(
        build, ["--fingerprint"], cache, CMAKE_ARGS=f"-DTEST_DEPENDENCY={dependency_file}"
    ).stdout.strip()
    assert changed_dependency_args != dependency_args_key, "CMAKE_ARGS file contents did not change the fingerprint"

    toolchain = tmp / "toolchain.cmake"
    toolchain.write_text("set(STAGE3_TOOLCHAIN_VALUE 1)\n")
    toolchain_key = run_build(
        build, ["--fingerprint"], cache, CMAKE_ARGS="", CMAKE_TOOLCHAIN_FILE=str(toolchain)
    ).stdout.strip()
    toolchain.write_text("set(STAGE3_TOOLCHAIN_VALUE 2)\n")
    changed_toolchain = run_build(
        build, ["--fingerprint"], cache, CMAKE_ARGS="", CMAKE_TOOLCHAIN_FILE=str(toolchain)
    ).stdout.strip()
    assert changed_toolchain != toolchain_key, "toolchain file contents did not change the fingerprint"

    toolchain.write_text("set(STAGE3_TOOLCHAIN_VALUE 3)\n")
    args_key = run_build(
        build, ["--fingerprint"], cache,
        CMAKE_ARGS=f"-DCMAKE_TOOLCHAIN_FILE={toolchain}",
    ).stdout.strip()
    toolchain.write_text("set(STAGE3_TOOLCHAIN_VALUE 4)\n")
    changed_args_toolchain = run_build(
        build, ["--fingerprint"], cache,
        CMAKE_ARGS=f"-DCMAKE_TOOLCHAIN_FILE={toolchain}",
    ).stdout.strip()
    assert changed_args_toolchain != args_key, "CMAKE_ARGS toolchain file contents did not change the fingerprint"

    if os.name != "nt":
        compiler = tmp / "compiler-wrapper"
        compiler.write_text(
            "#!/bin/sh\n# identity-one\n"
            "case \"$1\" in --version) echo 'stage3 compiler 1';; -dumpmachine) echo 'x86_64-test';; "
            "-print-sysroot) echo '/stage3';; esac\n"
        )
        compiler.chmod(0o755)
        compiler_key = run_build(
            build, ["--fingerprint"], cache, CMAKE_ARGS="", CC=str(compiler)
        ).stdout.strip()
        compiler.write_text(
            "#!/bin/sh\n# identity-two\n"
            "case \"$1\" in --version) echo 'stage3 compiler 1';; -dumpmachine) echo 'x86_64-test';; "
            "-print-sysroot) echo '/stage3';; esac\n"
        )
        compiler.chmod(0o755)
        changed_compiler = run_build(
            build, ["--fingerprint"], cache, CMAKE_ARGS="", CC=str(compiler)
        ).stdout.strip()
        assert changed_compiler != compiler_key, "same-path compiler replacement did not change the fingerprint"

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


def test_ccache_signature_is_stable_across_config_creation(tmp: Path) -> None:
    fake_bin = tmp / "fake-ccache-bin"
    fake_bin.mkdir()
    fake_ccache = fake_bin / "ccache"
    fake_ccache.write_text(
        "#!/usr/bin/env bash\n"
        "set -euo pipefail\n"
        "case \"${1:-}\" in\n"
        "  --version) echo 'ccache version stage3-test' ;;\n"
        "  --show-config)\n"
        "    if [ -f \"$STAGE3_CCACHE_CONFIG\" ]; then\n"
        "      echo '(cache.conf) max_size = 5.0G'\n"
        "    else\n"
        "      : > \"$STAGE3_CCACHE_CONFIG\"\n"
        "      echo '(default) max_size = 5.0G'\n"
        "    fi\n"
        "    echo \"(environment) cache_dir = ${CCACHE_DIR:-unset}\"\n"
        "    echo '(default) temporary_dir = /tmp/ccache'\n"
        "    ;;\n"
        "esac\n"
    )
    fake_ccache.chmod(0o755)
    cache = tmp / "shared-cache"
    config = tmp / "ccache-config"
    env = {
        "CMAKE_ARGS": "",
        "PATH": f"{fake_bin}:{os.environ.get('PATH', '')}",
        "CCACHE_DIR": str(tmp / "ccache-one"),
        "STAGE3_CCACHE_CONFIG": str(config),
    }
    first = run_build(ROOT / "native/build.sh", ["--fingerprint"], cache, **env).stdout.strip()
    second = run_build(ROOT / "native/build.sh", ["--fingerprint"], cache, **env).stdout.strip()
    assert first == second, "ccache config-source labels changed a stable native fingerprint"

    env["CCACHE_DIR"] = str(tmp / "ccache-two")
    other_cache_dir = run_build(
        ROOT / "native/build.sh", ["--fingerprint"], cache, **env
    ).stdout.strip()
    assert other_cache_dir == first, "ccache cache directory changed the native fingerprint"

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





def start_lock_descendant(tmp: Path, lock_file: Path, ready: Path, done: Path,
                          release: Path, child_pid: Path, descendant_pid: Path) -> subprocess.Popen[bytes]:
    if os.name == "nt":
        raise RuntimeError("process-group descendant regression requires POSIX")
    grandchild_script = tmp / "grandchild.py"
    child_script = tmp / "child.py"
    grandchild_script.write_text(
        "import os, signal, sys, time\n"
        "from pathlib import Path\n"
        "ready, done, release, pid = map(Path, sys.argv[1:])\n"
        "signal.signal(signal.SIGTERM, signal.SIG_IGN)\n"
        "pid.write_text(str(os.getpid()))\n"
        "ready.write_text('ready')\n"
        "while not release.exists():\n"
        "    time.sleep(.01)\n"
        "done.write_text('done')\n"
    )
    child_script.write_text(
        "import subprocess, sys, time\n"
        "from pathlib import Path\n"
        "ready, done, release, child_pid, descendant_pid, grandchild_script = map(Path, sys.argv[1:])\n"
        "child_pid.write_text(str(__import__('os').getpid()))\n"
        "subprocess.Popen([sys.executable, str(grandchild_script), str(ready), str(done), str(release), str(descendant_pid)], close_fds=False)\n"
        "deadline = time.monotonic() + 5\n"
        "while not ready.exists() and time.monotonic() < deadline:\n"
        "    time.sleep(.01)\n"
        "if not ready.exists():\n"
        "    raise SystemExit(9)\n"
        "while not done.exists():\n"
        "    time.sleep(.01)\n"
    )
    return subprocess.Popen([
        sys.executable, str(ROOT / "native/cache-lock.py"), str(lock_file), "--",
        sys.executable, str(child_script), str(ready), str(done), str(release),
        str(child_pid), str(descendant_pid), str(grandchild_script),
    ])


def test_lock_keeps_descendant_locked_on_sigterm(tmp: Path) -> None:
    if os.name == "nt":
        return
    lock_file = tmp / "locks/signal.lock"
    ready, done, release = tmp / "ready", tmp / "done", tmp / "release"
    child_pid, descendant_pid = tmp / "child.pid", tmp / "descendant.pid"
    acquired = tmp / "contender-acquired"
    wrapper = start_lock_descendant(tmp, lock_file, ready, done, release, child_pid, descendant_pid)
    unrelated = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(6)"])
    contender: subprocess.Popen[bytes] | None = None
    try:
        deadline = time.monotonic() + 5
        while not ready.exists() and time.monotonic() < deadline:
            assert wrapper.poll() is None, "lock wrapper exited before descendant was ready"
            time.sleep(.01)
        assert ready.exists(), "descendant did not start"
        contender = subprocess.Popen([
            sys.executable, str(ROOT / "native/cache-lock.py"), str(lock_file), "--",
            sys.executable, "-c", "from pathlib import Path; import sys; Path(sys.argv[1]).write_text('yes')", str(acquired),
        ])
        wrapper.send_signal(signal.SIGTERM)
        time.sleep(.2)
        assert unrelated.poll() is None, "cancelling the cache lock terminated an unrelated process"
        assert not acquired.exists(), "cache lock was released while its descendant was still running"
        release.write_text("finish")
        assert wrapper.wait(timeout=5) != 0
        assert contender.wait(timeout=5) == 0
        assert acquired.exists(), "contender did not acquire the lock after descendant exit"
    finally:
        release.write_text("finish")
        if wrapper.poll() is None:
            wrapper.kill()
            wrapper.wait()
        if contender is not None and contender.poll() is None:
            contender.kill()
            contender.wait()
        if unrelated.poll() is None:
            unrelated.terminate()
            unrelated.wait()
        for pid_path in (child_pid, descendant_pid):
            if pid_path.exists():
                try:
                    os.kill(int(pid_path.read_text()), signal.SIGKILL)
                except ProcessLookupError:
                    pass


def test_lock_survives_wrapper_sigkill_with_descendant(tmp: Path) -> None:
    if os.name == "nt":
        return
    lock_file = tmp / "locks/crash.lock"
    ready, done, release = tmp / "crash-ready", tmp / "crash-done", tmp / "crash-release"
    child_pid, descendant_pid = tmp / "crash-child.pid", tmp / "crash-descendant.pid"
    acquired = tmp / "crash-contender-acquired"
    wrapper = start_lock_descendant(tmp, lock_file, ready, done, release, child_pid, descendant_pid)
    contender: subprocess.Popen[bytes] | None = None
    try:
        deadline = time.monotonic() + 5
        while not ready.exists() and time.monotonic() < deadline:
            assert wrapper.poll() is None, "lock wrapper exited before descendant was ready"
            time.sleep(.01)
        assert ready.exists(), "descendant did not start"
        contender = subprocess.Popen([
            sys.executable, str(ROOT / "native/cache-lock.py"), str(lock_file), "--",
            sys.executable, "-c", "from pathlib import Path; import sys; Path(sys.argv[1]).write_text('yes')", str(acquired),
        ])
        wrapper.kill()
        wrapper.wait(timeout=5)
        time.sleep(.2)
        assert not acquired.exists(), "SIGKILL of the wrapper released its lock before descendant exit"
        release.write_text("finish")
        assert contender.wait(timeout=5) == 0
        assert acquired.exists(), "contender did not acquire the lock after descendant exit"
    finally:
        release.write_text("finish")
        if wrapper.poll() is None:
            wrapper.kill()
            wrapper.wait()
        if contender is not None and contender.poll() is None:
            contender.kill()
            contender.wait()
        for pid_path in (child_pid, descendant_pid):
            if pid_path.exists():
                try:
                    os.kill(int(pid_path.read_text()), signal.SIGKILL)
                except ProcessLookupError:
                    pass

def main() -> int:
    with tempfile.TemporaryDirectory(prefix="native-cache-test-", dir=ROOT / ".tmp") as directory:
        tmp = Path(directory)
        test_fingerprint_and_stamps(tmp)
        test_ccache_signature_is_stable_across_config_creation(tmp)
        test_lock_serializes_processes(tmp)
        test_lock_keeps_descendant_locked_on_sigterm(tmp)
        test_lock_survives_wrapper_sigkill_with_descendant(tmp)
    print("native cache tests passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
