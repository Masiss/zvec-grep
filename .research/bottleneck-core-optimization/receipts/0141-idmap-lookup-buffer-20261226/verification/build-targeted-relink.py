#!/usr/bin/env python3
"""Rebuild only id_map.cc and relink the already-pinned native SDK for 0124."""
from __future__ import annotations
import os, pathlib, shlex, shutil, subprocess

repo = pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
base = repo / '.tmp/build/round63-native-finalize-profile-source'
patched = repo / '.tmp/build/round69-idmap-empty-source'
source_file = repo / '.tmp/research/native-write-0124/id_map.cc'
build = base / 'build-native'
work = repo / '.tmp/research/native-write-0124'
objdir = work / 'objects'
libdir = work / 'lib'
sdk = repo / '.tmp/build/round71-native-0124-sdk'
objdir.mkdir(parents=True, exist_ok=True)
libdir.mkdir(parents=True, exist_ok=True)
if not source_file.is_file() or not patched.is_dir():
    raise SystemExit('missing patched 0124 source or 0123 include tree')

# The CMake command and all third-party/build flags come from the pinned,
# successful release build. Redirect include roots to 0123's patched tree and
# compile the 0124 translation unit from the isolated source copy.
target = 'src/db/CMakeFiles/zvec.dir/index/common/id_map.cc.o'
lines = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', target], text=True).splitlines()
args = shlex.split(lines[-1])
args = [a for a in args if a != 'ccache']
args = ['/usr/bin/g++' if a == '/usr/bin/g++-10' else a for a in args]
base_s, patched_s = str(base), str(patched)
args.insert(args.index('-c'), '-I' + str(patched / 'src/db/index/common'))
for i, arg in enumerate(args):
    if arg.startswith('-I' + base_s + '/src') or arg.startswith('-I' + base_s + '/thirdparty'):
        args[i] = arg.replace(base_s, patched_s, 1)
    elif arg == base_s + '/src/db/index/common/id_map.cc':
        args[i] = str(source_file)
    elif arg in ('-o', '-MF', '-MT'):
        args[i + 1] = str(objdir / ('id_map.cc.o.d' if arg == '-MF' else 'id_map.cc.o'))
print('compile:', shlex.join(args), flush=True)
subprocess.run(args, cwd=build, check=True)
obj = objdir / 'id_map.cc.o'
if not obj.is_file():
    raise RuntimeError(f'object was not produced: {obj}')

archive = libdir / 'libzvec.a'
shutil.copy2(build / 'lib/libzvec.a', archive)
subprocess.run(['ar', 'r', str(archive), str(obj)], check=True)
subprocess.run(['ranlib', str(archive)], check=True)
link_lines = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', 'lib/libzvec_c_api.so'], text=True).splitlines()
link = link_lines[-1]
link = link.replace('ccache /usr/bin/g++-10', '/usr/bin/g++')
link = link.replace('-o lib/libzvec_c_api.so', f'-o {libdir}/libzvec_c_api.so', 1)
link = link.replace('lib/libzvec.a', str(archive))
link = link.replace('/usr/lib/x86_64-linux-gnu/libcrypto.a', '/usr/lib/libcrypto.so.3')
link = link.replace('/usr/lib/x86_64-linux-gnu/librt.so', '/usr/lib/librt.so.1')
link = link.replace(str(build / 'lib/libzvec_c_api.so'), str(libdir / 'libzvec_c_api.so'))
print('link:', link, flush=True)
subprocess.run(link, cwd=build, shell=True, check=True, env=os.environ.copy())
lib = libdir / 'libzvec_c_api.so'
if not lib.is_file():
    raise RuntimeError(f'linked library missing: {lib}')
sdk.mkdir(parents=True, exist_ok=True)
shutil.copy2(lib, sdk / 'libzvec_c_api.so')
subprocess.run(['sha256sum', str(sdk / 'libzvec_c_api.so')], check=True)
subprocess.run(['ldd', str(sdk / 'libzvec_c_api.so')], check=True)
subprocess.run([str(repo / 'native/build.sh'), '--write-stamp', str(sdk)], cwd=repo, check=True)
subprocess.run([str(repo / 'native/build.sh'), '--check', str(sdk)], cwd=repo, check=True)
