#!/usr/bin/env python3
import importlib.util,json,pathlib,sys,time
p=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220/.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py')
spec=importlib.util.spec_from_file_location('zg_appperf_runner',p);m=importlib.util.module_from_spec(spec);sys.modules[spec.name]=m;spec.loader.exec_module(m)
root=m.SCR/'workspace-potion-large';home=m.SCR/'apphome-production';label='potion-large-resume'
if not (root/'.zvec-grep').exists() or not home.exists():raise SystemExit('expected baseline+add scratch index and model cache are missing')
client=m.Client(home,label)
try:
 out=[]
 for op,mutate in [('modify',m.modify_files),('delete',m.delete_files)]:
  start=time.perf_counter_ns();paths=mutate(root);mutation=(time.perf_counter_ns()-start)/1e9
  (m.REC/f'{label}-{op}-mutation.json').write_text(json.dumps({'files':len(paths),'mutation_seconds':mutation,'source_manifest_after':m.manifest(root)},indent=2)+'\n')
  out.append(client.index(root,m.MODEL2VEC,f'{label}-{op}'))
 idle0=m.proc_snapshot(client.daemon_pid);start=time.perf_counter_ns();time.sleep(40);idle1=m.proc_snapshot(client.daemon_pid)
 (m.REC/f'{label}-idle-40s.json').write_text(json.dumps({'idle_seconds':(time.perf_counter_ns()-start)/1e9,'daemon_pid':client.daemon_pid,'before':idle0,'after':idle1,'host':m.host_snapshot()},indent=2)+'\n')
finally:
 client.close();m.stop_server(home)
(m.REC/f'{label}-results.json').write_text(json.dumps(out,indent=2)+'\n')
print(json.dumps([{'label':x['label'],'daemon_pid':x['pid'],'wall_s':x['mcp_wall_seconds'],'engine_s':x['result'].get('duration_micros',0)/1e6,'files_modified':x['result'].get('files_modified'),'files_deleted':x['result'].get('files_deleted'),'entities_created':x['result'].get('entities_created'),'write_bytes':x['process_delta']['write_bytes'],'index_delta_bytes':x['index_inventory_delta']['net_size_delta_bytes']} for x in out],indent=2))
