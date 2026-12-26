#!/usr/bin/env python3
from __future__ import annotations
import os, pathlib, shlex, shutil, subprocess

repo = pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
old = repo / '.tmp/build/round63-native-finalize-profile-source'
new = repo / '.tmp/build/round69-idmap-empty-source'
build = old / 'build-native'
out = repo / '.tmp/build/round69-idmap-empty-sdk'
objdir = out / 'objects'
libdir = out / 'lib'
objdir.mkdir(parents=True, exist_ok=True)
libdir.mkdir(parents=True, exist_ok=True)

# Reuse only the pinned, successfully built dependency archives and exact CMake
# compile/link flags. Compile the patched IDMap translation unit from the new
# writable source copy; do not mutate the frozen successful build tree.
target = 'src/db/CMakeFiles/zvec.dir/index/common/id_map.cc.o'
lines = subprocess.check_output(['ninja', '-C', str(build), '-t', 'commands', target], text=True).splitlines()
cmd = lines[-1]
args = shlex.split(cmd)
args = [a for a in args if a != 'ccache']
args = ['/usr/bin/g++' if a == '/usr/bin/g++-10' else a for a in args]
old_s, new_s = str(old), str(new)
for i, arg in enumerate(args):
    if arg.startswith('-I' + old_s + '/src') or arg.startswith('-I' + old_s + '/thirdparty'):
        args[i] = arg.replace(old_s, new_s, 1)
    elif arg == old_s + '/src/db/index/common/id_map.cc':
        args[i] = new_s + '/src/db/index/common/id_map.cc'
    elif arg in ('-o', '-MF', '-MT'):
        # The native CMake target uses relative object/dependency paths.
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
subprocess.run(['sha256sum', str(libdir / 'libzvec_c_api.so')], check=True)
subprocess.run(['ldd', str(libdir / 'libzvec_c_api.so')], check=True)
