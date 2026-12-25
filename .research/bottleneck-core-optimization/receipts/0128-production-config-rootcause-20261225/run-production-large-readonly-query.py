#!/usr/bin/env python3
"""One no-refresh query through the existing production CLI -> daemon path."""
import hashlib, json, os, pathlib, re, subprocess, time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC=R/'.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225'
ROOT=pathlib.Path('/home/masis/itc/Ricons')
INDEX=ROOT/'.zvec-grep'
HOME=pathlib.Path('/home/masis/.zvec-grep')
BIN=pathlib.Path('/home/masis/.local/bin/zg-2c93560')
PID=3992100
QUERY='pdf export controller'

def proc_snapshot():
    p=pathlib.Path(f'/proc/{PID}')
    stat=(p/'stat').read_text().split()
    io={k:int(v) for k,v in (line.split(':',1) for line in (p/'io').read_text().splitlines())}
    sm={}
    for line in (p/'smaps_rollup').read_text().splitlines():
        k,_,v=line.partition(':')
        if k in {'Rss','Pss','Pss_Anon','Pss_File','Anonymous','Swap'}: sm[k]=int(v.strip().split()[0])
    names={}
    for f in (p/'task').glob('*/comm'):
        name=f.read_text().strip(); names[name]=names.get(name,0)+1
    return {'cpu_user_ticks':int(stat[13]),'cpu_sys_ticks':int(stat[14]),'io':io,'smaps_kb':sm,'threads':names}

def host_snapshot():
    def text(p):
        try:return pathlib.Path(p).read_text().strip()
        except OSError:return None
    return {'loadavg':text('/proc/loadavg'),'meminfo':{k:int(v.split()[0]) for line in (text('/proc/meminfo') or '').splitlines() if ':' in line for k,v in [line.split(':',1)] if k in {'MemTotal','MemAvailable','SwapTotal','SwapFree'}},'pressure':{k:text('/proc/pressure/'+k) for k in ('cpu','io','memory')}}

def index_inventory():
    rows=[]
    for p in sorted(INDEX.rglob('*')):
        if p.is_file():
            s=p.stat()
            rows.append(f'{p.relative_to(INDEX)}\t{s.st_ino}\t{s.st_size}\t{s.st_mtime_ns}')
    data='\n'.join(rows).encode()
    return {'files':len(rows),'bytes':sum(int(row.split('\t')[2]) for row in rows),'sha256':hashlib.sha256(data).hexdigest()}

before_idx=index_inventory(); before=proc_snapshot(); host_before=host_snapshot()
env=os.environ.copy()
env.update({'ZVEC_GREP_HOME':str(HOME),'ZVEC_GREP_OBSERVABILITY':'1','ZVEC_GREP_OBSERVABILITY_MODE':'research','ZVEC_GREP_OBSERVABILITY_CAPTURE':'metadata','ZVEC_GREP_OBSERVABILITY_HOME':'/home/masis/.zvec-grep/observability'})
cmd=[str(BIN),'--mode','server','--home',str(HOME),'--refresh','off','--limit','10','--preview','none',QUERY]
start=time.perf_counter_ns()
cp=subprocess.run(cmd,cwd=ROOT,env=env,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=180)
wall=(time.perf_counter_ns()-start)/1e9
after=proc_snapshot(); host_after=host_snapshot(); after_idx=index_inventory()
# Store no retrieved snippets/paths. Keep only a digest and status/count-like summary.
out=cp.stdout
summary={
 'command':['zg-2c93560','--mode','server','--refresh','off','--limit','10','--preview','none','<query-redacted>'],
 'root':str(ROOT),'query_label':'pdf export controller','exit_code':cp.returncode,'wall_seconds':wall,
 'stdout_bytes':len(out.encode()),'stdout_sha256':hashlib.sha256(out.encode()).hexdigest(),
 'result_count_hints':re.findall(r'(?i)\b(\d+)\s+(?:results|hits|matches)\b',out)[:5],
 'stderr_bytes':len(cp.stderr.encode()),'stderr_sha256':hashlib.sha256(cp.stderr.encode()).hexdigest(),
 'index_inventory_before':before_idx,'index_inventory_after':after_idx,'canonical_index_unchanged':before_idx==after_idx,
 'daemon_before':before,'daemon_after':after,'host_before':host_before,'host_after':host_after,
 'daemon_deltas':{'cpu_user_ticks':after['cpu_user_ticks']-before['cpu_user_ticks'],'cpu_sys_ticks':after['cpu_sys_ticks']-before['cpu_sys_ticks'],'io_read_bytes':after['io']['read_bytes']-before['io']['read_bytes'],'io_write_bytes':after['io']['write_bytes']-before['io']['write_bytes']},
}
(REC/'production-large-readonly-query.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps({k:v for k,v in summary.items() if k not in {'daemon_before','daemon_after','host_before','host_after'}},indent=2))
if cp.returncode: print('stderr:',cp.stderr[-1500:])
