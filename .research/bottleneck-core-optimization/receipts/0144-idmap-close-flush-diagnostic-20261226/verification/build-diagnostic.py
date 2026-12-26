from __future__ import annotations
import hashlib
import pathlib
import shlex
import shutil
import subprocess

repo=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
base=repo/'.tmp/build/round63-native-finalize-profile-source'
patched=repo/'.tmp/build/round69-idmap-empty-source'
build=base/'build-native'
work=repo/'.tmp/research/native-write-0144-close-flush/ubuntu20'
source_files={
    'id_map.cc.o':patched/'src/db/index/common/id_map.cc',
    'rocksdb_context.cc.o':patched/'src/db/common/rocksdb_context.cc',
}
targets={
    'id_map.cc.o':'src/db/CMakeFiles/zvec.dir/index/common/id_map.cc.o',
    'rocksdb_context.cc.o':'src/db/CMakeFiles/zvec.dir/common/rocksdb_context.cc.o',
}
work.mkdir(parents=True,exist_ok=True)

def sha(p):
    h=hashlib.sha256()
    with p.open('rb') as f:
        for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
    return h.hexdigest()

def compile_one(name,source):
    lines=subprocess.check_output(['ninja','-C',str(build),'-t','commands',targets[name]],text=True).splitlines()
    args=shlex.split(lines[-1]);args=[x for x in args if x!='ccache']
    base_s,patched_s=str(base),str(patched)
    inc=patched/'src/db/index/common' if name=='id_map.cc.o' else patched/'src/db/common'
    args.insert(args.index('-c'),'-I'+str(inc))
    for i,a in enumerate(args):
        if a.startswith('-I'+base_s+'/src') or a.startswith('-I'+base_s+'/thirdparty'):
            args[i]=a.replace(base_s,patched_s,1)
        elif a==base_s+'/'+('src/db/index/common/id_map.cc' if name=='id_map.cc.o' else 'src/db/common/rocksdb_context.cc'):
            args[i]=str(source)
        elif a in ('-o','-MF','-MT'):
            args[i+1]=str(work/(name+'.d' if a=='-MF' else name))
    print('compile',name,shlex.join(args),flush=True)
    subprocess.run(args,cwd=build,check=True)
    return work/name

objs=[compile_one(name,source) for name,source in source_files.items()]
archive=work/'libzvec.a';shutil.copy2(build/'lib/libzvec.a',archive)
subprocess.run(['ar','r',str(archive),*map(str,objs)],check=True)
subprocess.run(['ranlib',str(archive)],check=True)
link_lines=subprocess.check_output(['ninja','-C',str(build),'-t','commands','lib/libzvec_c_api.so'],text=True).splitlines()
link=link_lines[-1].replace('ccache /usr/bin/g++-10','/usr/bin/g++-10').replace('ccache ccache /usr/bin/g++-10','/usr/bin/g++-10')
link=link.replace('-o lib/libzvec_c_api.so',f'-o {work}/libzvec_c_api.so',1).replace('lib/libzvec.a',str(archive))
print('link',link,flush=True)
subprocess.run(link,cwd=build,shell=True,check=True)
sdk=repo/'.tmp/build/round75-native-close-flush-diagnostic-sdk';sdk.mkdir(parents=True,exist_ok=True)
shutil.copy2(work/'libzvec_c_api.so',sdk/'libzvec_c_api.so')
(sdk/'.stamp').write_text('diagnostic-only: 0125 semantics plus NATIVE_PROFILE close spans\n')
print('sdk_sha256',sha(sdk/'libzvec_c_api.so'),flush=True)
subprocess.run(['ldd',str(sdk/'libzvec_c_api.so')],check=True)
