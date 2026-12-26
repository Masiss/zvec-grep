from __future__ import annotations
import hashlib
import pathlib
import shlex
import shutil
import subprocess
repo=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
base=repo/'.tmp/build/round63-native-finalize-profile-source';patched=repo/'.tmp/build/round69-idmap-empty-source';build=base/'build-native'
work=repo/'.tmp/research/native-write-0144-close-flush/close-internal-build';work.mkdir(parents=True,exist_ok=True)
inputs=[
 ('collection.cc.o','src/db/CMakeFiles/zvec.dir/collection.cc.o',patched/'src/db/collection.cc',patched/'src/db'),
 ('rocksdb_context.cc.o','src/db/CMakeFiles/zvec.dir/common/rocksdb_context.cc.o',patched/'src/db/common/rocksdb_context.cc',patched/'src/db/common'),
]
def compile_one(name,target,source,include):
 lines=subprocess.check_output(['ninja','-C',str(build),'-t','commands',target],text=True).splitlines();args=[x for x in shlex.split(lines[-1]) if x!='ccache']
 bs,ps=str(base),str(patched);args.insert(args.index('-c'),'-I'+str(include))
 for i,a in enumerate(args):
  if a.startswith('-I'+bs+'/src') or a.startswith('-I'+bs+'/thirdparty'):args[i]=a.replace(bs,ps,1)
  elif a==bs+'/'+('src/db/collection.cc' if name=='collection.cc.o' else 'src/db/common/rocksdb_context.cc'):args[i]=str(source)
  elif a in ('-o','-MF','-MT'):args[i+1]=str(work/(name+'.d' if a=='-MF' else name))
 print('compile',name,shlex.join(args),flush=True);subprocess.run(args,cwd=build,check=True);return work/name
objs=[compile_one(*x) for x in inputs]
id_obj=repo/'.tmp/research/native-write-0144-close-flush/ubuntu20/id_map.cc.o'
if not id_obj.is_file():raise SystemExit('missing previously compiled 0124 IDMap object')
archive=work/'libzvec.a';shutil.copy2(build/'lib/libzvec.a',archive);subprocess.run(['ar','r',str(archive),str(id_obj),*map(str,objs)],check=True);subprocess.run(['ranlib',str(archive)],check=True)
lines=subprocess.check_output(['ninja','-C',str(build),'-t','commands','lib/libzvec_c_api.so'],text=True).splitlines();link=lines[-1].replace('ccache /usr/bin/g++-10','/usr/bin/g++-10').replace('ccache ccache /usr/bin/g++-10','/usr/bin/g++-10')
link=link.replace('-o lib/libzvec_c_api.so',f'-o {work}/libzvec_c_api.so',1).replace('lib/libzvec.a',str(archive));print('link',link,flush=True);subprocess.run(link,cwd=build,shell=True,check=True)
sdk=repo/'.tmp/build/round77-native-close-internal-diagnostic-sdk';sdk.mkdir(parents=True,exist_ok=True);shutil.copy2(work/'libzvec_c_api.so',sdk/'libzvec_c_api.so');(sdk/'.stamp').write_text('diagnostic-only: 0125 semantics plus Collection destructor wait and RocksDB close spans\n')
h=hashlib.sha256((sdk/'libzvec_c_api.so').read_bytes()).hexdigest();print('sdk_sha256',h,flush=True)
