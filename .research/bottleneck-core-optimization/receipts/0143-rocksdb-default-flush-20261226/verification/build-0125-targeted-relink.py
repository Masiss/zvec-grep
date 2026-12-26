#!/usr/bin/env python3
"""Rebuild rocksdb_context.cc with 0125 and relink the pinned 0124 SDK."""
from __future__ import annotations
import hashlib
import json
import os
import pathlib
import shlex
import shutil
import subprocess

repo = pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
base = repo / '.tmp/build/round63-native-finalize-profile-source'
patched = repo / '.tmp/build/round69-idmap-empty-source'
work = repo / '.tmp/research/native-write-0125'
source_file = work / 'rocksdb_context.cc'
id_map_obj = repo / '.tmp/research/native-write-0124/objects/id_map.cc.o'
objdir = work / 'objects'
libdir = work / 'lib'
build = base / 'build-native'
sdk = repo / '.tmp/build/round72-native-0125-sdk'
if not source_file.is_file() or not id_map_obj.is_file() or not patched.is_dir():
    raise SystemExit('missing 0125 source, preserved 0124 object, or patched include tree')
if sdk.exists():
    raise SystemExit(f'refusing to overwrite existing SDK: {sdk}')
objdir.mkdir(parents=True, exist_ok=True)
libdir.mkdir(parents=True, exist_ok=True)

def sha(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()

target = 'src/db/CMakeFiles/zvec.dir/common/rocksdb_context.cc.o'
commands = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', target], text=True).splitlines()
args = shlex.split(commands[-1])
args = [arg for arg in args if arg != 'ccache']
args = ['/usr/bin/g++' if arg == '/usr/bin/g++-10' else arg for arg in args]
base_s, patched_s = str(base), str(patched)
args.insert(args.index('-c'), '-I' + str(patched / 'src/db/common'))
for i, arg in enumerate(args):
    if arg.startswith('-I' + base_s + '/src') or arg.startswith('-I' + base_s + '/thirdparty'):
        args[i] = arg.replace(base_s, patched_s, 1)
    elif arg == base_s + '/src/db/common/rocksdb_context.cc':
        args[i] = str(source_file)
    elif arg in ('-o', '-MF', '-MT'):
        args[i + 1] = str(objdir / ('rocksdb_context.cc.o.d' if arg == '-MF' else 'rocksdb_context.cc.o'))
compile_command = shlex.join(args)
print('compiler:', subprocess.check_output(['/usr/bin/g++', '--version'], text=True).splitlines()[0], flush=True)
print('compile:', compile_command, flush=True)
subprocess.run(args, cwd=build, check=True)
rocks_obj = objdir / 'rocksdb_context.cc.o'
if not rocks_obj.is_file():
    raise SystemExit('targeted rocksdb_context object was not produced')

archive = libdir / 'libzvec.a'
shutil.copy2(build / 'lib/libzvec.a', archive)
subprocess.run(['ar', 'r', str(archive), str(id_map_obj), str(rocks_obj)], check=True)
subprocess.run(['ranlib', str(archive)], check=True)
entries = subprocess.check_output(['ar', 't', str(archive)], text=True).splitlines()
for member in ('id_map.cc.o', 'rocksdb_context.cc.o'):
    if entries.count(member) != 1:
        raise SystemExit(f'archive member {member} appears {entries.count(member)} times')

link_commands = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', 'lib/libzvec_c_api.so'], text=True).splitlines()
link = link_commands[-1]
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
    raise SystemExit('linked SDK library is missing')
sdk.mkdir(parents=True)
shutil.copy2(lib, sdk / 'libzvec_c_api.so')
subprocess.run([str(repo / 'native/build.sh'), '--write-stamp', str(sdk)], cwd=repo, check=True)
subprocess.run([str(repo / 'native/build.sh'), '--check', str(sdk)], cwd=repo, check=True)
subprocess.run(['ldd', str(sdk / 'libzvec_c_api.so')], check=True)
record = {
    'base_sdk_round': 'round71-native-0124',
    'candidate_sdk_round': 'round72-native-0125',
    'id_map_object_sha256': sha(id_map_obj),
    'rocksdb_context_object_sha256': sha(rocks_obj),
    'candidate_library_sha256': sha(sdk / 'libzvec_c_api.so'),
    'compile_command': compile_command,
    'patch_stack_check': 'PASS',
    'archive_members': {'id_map.cc.o': entries.count('id_map.cc.o'), 'rocksdb_context.cc.o': entries.count('rocksdb_context.cc.o')},
}
(work / 'round72-build-record.json').write_text(json.dumps(record, indent=2) + '\n')
print(json.dumps(record, indent=2), flush=True)
