import json,pathlib,subprocess,sys,time
rec=pathlib.Path(sys.argv[1]); pid=int(sys.argv[2]); ws=sys.argv[3]
start=time.monotonic()
for i in range(9):
 p=subprocess.run([sys.executable,str(rec/'snapshot.py'),f'idle-{i}',str(pid),ws],capture_output=True,text=True,check=True)
 d=json.loads(p.stdout); (rec/'idle-snapshots.jsonl').open('a').write(p.stdout)
 s=d.get('proc_status',{}); io=d.get('proc_io',{}); sm=d.get('smaps_rollup',{})
 print(json.dumps({'sample':i,'elapsed_s':round(time.monotonic()-start,2),'alive':'proc_error' not in d,'cpu_ticks':d.get('cpu_ticks'),'rss':s.get('VmRSS'),'pss':sm.get('Pss'),'threads':s.get('Threads'),'fd_count':d.get('fd_count'),'workspace_fds':len(d.get('workspace_fds',[])),'workspace_mappings':len(d.get('workspace_mappings',[])),'read_bytes':io.get('read_bytes'),'write_bytes':io.get('write_bytes')}),flush=True)
 if i<8: time.sleep(5)
