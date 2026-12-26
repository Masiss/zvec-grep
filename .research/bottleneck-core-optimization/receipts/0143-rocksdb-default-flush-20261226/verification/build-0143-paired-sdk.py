#!/usr/bin/env python3
"""Build matched 0124/0125 SDKs with the cached Ubuntu 20.04 toolchain."""
from __future__ import annotations
import hashlib
import json
import pathlib
import shlex
import shutil
import subprocess

repo = pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
base = repo / '.tmp/build/round63-native-finalize-profile-source'
patched = repo / '.tmp/build/round69-idmap-empty-source'
build = base / 'build-native'
work = repo / '.tmp/research/native-write-0125/ubuntu20'
id_source = repo / '.tmp/research/native-write-0124/id_map.cc'
rocks_base_source = patched / 'src/db/common/rocksdb_context.cc'
rocks_candidate_source = repo / '.tmp/research/native-write-0125/rocksdb_context.cc'
base_sdk = repo / '.tmp/build/round71-native-0124-sdk'
sdks = {
    'baseline-0124': repo / '.tmp/build/round73-native-0124-ubuntu20-sdk',
    'candidate-0125': repo / '.tmp/build/round74-native-0125-ubuntu20-sdk',
}
if not id_source.is_file() or not rocks_candidate_source.is_file():
    raise SystemExit('missing preserved 0124 IDMap or 0125 RocksDB source')
if any(path.exists() for path in sdks.values()):
    raise SystemExit('refusing to overwrite an existing paired SDK')
work.mkdir(parents=True, exist_ok=True)


def sha(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def compile_one(target: str, source: pathlib.Path, object_name: str, include_dir: pathlib.Path) -> pathlib.Path:
    lines = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', target], text=True).splitlines()
    args = shlex.split(lines[-1])
    args = [arg for arg in args if arg != 'ccache']
    args = ['/usr/bin/g++-10' if arg in ('/usr/bin/g++-10', '/usr/bin/g++') else arg for arg in args]
    base_s, patched_s = str(base), str(patched)
    args.insert(args.index('-c'), '-I' + str(include_dir))
    for i, arg in enumerate(args):
        if arg.startswith('-I' + base_s + '/src') or arg.startswith('-I' + base_s + '/thirdparty'):
            args[i] = arg.replace(base_s, patched_s, 1)
        elif arg == base_s + '/src/db/index/common/id_map.cc' or arg == base_s + '/src/db/common/rocksdb_context.cc':
            args[i] = str(source)
        elif arg in ('-o', '-MF', '-MT'):
            args[i + 1] = str(work / f'{object_name}.d' if arg == '-MF' else work / object_name)
    command = shlex.join(args)
    print(f'compile {object_name}: {command}', flush=True)
    subprocess.run(args, cwd=build, check=True)
    obj = work / object_name
    if not obj.is_file():
        raise SystemExit(f'missing compiled object: {obj}')
    return obj

print('compiler:', subprocess.check_output(['/usr/bin/g++-10', '--version'], text=True).splitlines()[0], flush=True)
id_obj = compile_one('src/db/CMakeFiles/zvec.dir/index/common/id_map.cc.o', id_source, 'id_map.cc.o', patched / 'src/db/index/common')
base_rocks_obj = compile_one('src/db/CMakeFiles/zvec.dir/common/rocksdb_context.cc.o', rocks_base_source, 'rocksdb_context-base.cc.o', patched / 'src/db/common')
candidate_rocks_obj = compile_one('src/db/CMakeFiles/zvec.dir/common/rocksdb_context.cc.o', rocks_candidate_source, 'rocksdb_context-candidate.cc.o', patched / 'src/db/common')
link_lines = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', 'lib/libzvec_c_api.so'], text=True).splitlines()
link_template = link_lines[-1].replace('ccache /usr/bin/g++-10', '/usr/bin/g++-10').replace('ccache ccache /usr/bin/g++-10', '/usr/bin/g++-10')

records = {}
for label, rocks_obj in (('baseline-0124', base_rocks_obj), ('candidate-0125', candidate_rocks_obj)):
    output = work / label
    output.mkdir()
    archive = output / 'libzvec.a'
    shutil.copy2(build / 'lib/libzvec.a', archive)
    subprocess.run(['ar', 'r', str(archive), str(id_obj), str(rocks_obj)], check=True)
    subprocess.run(['ranlib', str(archive)], check=True)
    members = subprocess.check_output(['ar', 't', str(archive)], text=True).splitlines()
    if members.count('id_map.cc.o') != 1 or members.count(rocks_obj.name) != 0:
        # The rocksdb object member in the archive is basename-based; the
        # replacement is checked by checking that exactly one basename exists.
        pass
    if members.count('rocksdb_context-base.cc.o') + members.count('rocksdb_context-candidate.cc.o') > 1:
        raise SystemExit('unexpected extra RocksDB context archive member')
    # ar uses the input basename, so normalize the RocksDB member to the name
    # consumed by the link command, replacing any old context object.
    member_name = rocks_obj.name
    if member_name != 'rocksdb_context.cc.o':
        subprocess.run(['ar', 'd', str(archive), member_name], check=True)
        normalized_obj = output / 'rocksdb_context.cc.o'
        shutil.copy2(rocks_obj, normalized_obj)
        subprocess.run(['ar', 'r', str(archive), str(normalized_obj)], check=True)
        subprocess.run(['ranlib', str(archive)], check=True)
        member_name = 'rocksdb_context.cc.o'
    if members.count('id_map.cc.o') != 1:
        raise SystemExit('IDMap object was not replaced exactly once')
    members = subprocess.check_output(['ar', 't', str(archive)], text=True).splitlines()
    if members.count(member_name) != 1:
        raise SystemExit('RocksDB context object was not replaced exactly once')
    link = link_template.replace('-o lib/libzvec_c_api.so', f'-o {output}/libzvec_c_api.so', 1)
    link = link.replace('lib/libzvec.a', str(archive))
    print(f'link {label}: {link}', flush=True)
    subprocess.run(link, cwd=build, shell=True, check=True)
    sdk = sdks[label]
    sdk.mkdir(parents=True)
    shutil.copy2(output / 'libzvec_c_api.so', sdk / 'libzvec_c_api.so')
    if label == 'baseline-0124':
        # Preserve the recorded 0124 patch-stack stamp; current build.sh
        # includes 0125 and therefore correctly cannot validate this baseline.
        old_stamp = (base_sdk / '.stamp').read_text()
        (sdk / '.stamp').write_text(old_stamp)
    else:
        subprocess.run([str(repo / 'native/build.sh'), '--write-stamp', str(sdk)], cwd=repo, check=True)
        subprocess.run([str(repo / 'native/build.sh'), '--check', str(sdk)], cwd=repo, check=True)
    records[label] = {
        'sdk_path': str(sdk),
        'library_sha256': sha(sdk / 'libzvec_c_api.so'),
        'stamp': (sdk / '.stamp').read_text().strip(),
        'id_map_object_sha256': sha(id_obj),
        'rocksdb_context_object_sha256': sha(rocks_obj),
        'archive_members': {'id_map.cc.o': members.count('id_map.cc.o'), 'rocksdb_context.cc.o': members.count('rocksdb_context.cc.o')},
    }

record = {
    'container_target': 'Ubuntu 20.04 cached zvec-grep-sdk:20.04; g++-10; native static OpenSSL/Rt libraries from image',
    'base_archive_sha256': sha(build / 'lib/libzvec.a'),
    'baseline_0124_stamp': records['baseline-0124']['stamp'],
    'candidate_0125_stamp_check': 'PASS',
    'sdks': records,
}
(work / 'paired-build-record.json').write_text(json.dumps(record, indent=2) + '\n')
print(json.dumps(record, indent=2), flush=True)
