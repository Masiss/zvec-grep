#!/usr/bin/env python3
"""Post-index public CLI/MCP lifecycle measurement for the isolated scratch app."""
import atexit, ctypes, json, mmap, os, pathlib, select, subprocess, sys, time

R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
SCRATCH=pathlib.Path('/home/masis/.cache/zvec-grep-appperf-20261225')
REC=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225'
B=R/'.tmp/build/cargo-target/release/zg'
SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'
APPHOME=SCRATCH/'app-home'; WS=SCRATCH/'workspace'; MODEL=SCRATCH/'model-cache'
DAEMON_PID=int((REC/'daemon-pid.txt').read_text().strip())

base_env=os.environ.copy()
for key in list(base_env):
    if key.startswith('ZVEC_GREP_OBSERVABILITY') or key in {
        'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE',
        'ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'
    }:
        base_env.pop(key,None)
base_env.update({
    'ZVEC_GREP_HOME':str(APPHOME),
    'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15',
    'LD_LIBRARY_PATH':str(SDK),
    'TMPDIR':str(SCRATCH/'tmp'),
})
SNAP=REC/'snapshot.py'
SNAP_LOG=REC/'snapshots.jsonl'

def snap(label,pid=DAEMON_PID):
    args=[sys.executable,str(SNAP),label,str(pid),str(WS)]
    out=subprocess.run(args,capture_output=True,text=True,check=True).stdout.strip()
    with SNAP_LOG.open('a') as f: f.write(out+'\n')
    return json.loads(out)

def run_cmd(label,args,cwd=R,timeout=300):
    snap(label+'-before')
    time_path=REC/(label+'.time')
    out_path=REC/(label+'.out')
    cmd=['/usr/bin/time','-v','-o',str(time_path),*map(str,args)]
    t0=time.perf_counter_ns()
    p=subprocess.run(cmd,cwd=cwd,env=base_env,capture_output=True,text=True,timeout=timeout)
    elapsed=(time.perf_counter_ns()-t0)/1e9
    out_path.write_text(p.stdout+'\n--- STDERR ---\n'+p.stderr)
    snap(label+'-after')
    (REC/(label+'.meta.json')).write_text(json.dumps({
      'label':label,'argv':list(map(str,args)),'cwd':str(cwd),'wall_s':elapsed,
      'returncode':p.returncode,'time_file':str(time_path),'output_file':str(out_path)},indent=2)+'\n')
    if p.returncode:
        raise RuntimeError(f'{label} failed ({p.returncode}); see {out_path}')
    return p.stdout,p.stderr,elapsed

# Report file-page residency for only the scratch workspace and its private index.
libc=ctypes.CDLL(None,use_errno=True)
def residency(paths):
    page=os.sysconf('SC_PAGE_SIZE'); total=resident=0; errors=[]
    for p in paths:
        try:
            n=p.stat().st_size
            if n<=0: continue
            fd=os.open(p,os.O_RDONLY)
            try:
                length=((n+page-1)//page)*page
                mm=mmap.mmap(fd,length,access=mmap.ACCESS_COPY)
                try:
                    view=ctypes.c_char.from_buffer(mm)
                    addr=ctypes.addressof(view)
                    count=(n+page-1)//page
                    vec=(ctypes.c_ubyte*count)()
                    if libc.mincore(ctypes.c_void_p(addr),ctypes.c_size_t(length),vec)!=0:
                        raise OSError(ctypes.get_errno(),os.strerror(ctypes.get_errno()))
                    resident += sum(int(x)&1 for x in vec)
                    total += count
                    del view
                finally: mm.close()
            finally: os.close(fd)
        except Exception as e: errors.append({'path':str(p),'error':repr(e)})
    return {'pages_total':total,'pages_resident':resident,'resident_fraction':resident/total if total else None,'errors':errors}

def cold_evict():
    targets=[p for base in (WS/'.zvec-grep',WS/'src',WS/'Cargo.toml') if base.exists()
             for p in ([base] if base.is_file() else base.rglob('*')) if p.is_file()]
    before=residency(targets)
    evicted=[]; errors=[]
    for p in targets:
        try:
            fd=os.open(p,os.O_RDONLY)
            try: os.posix_fadvise(fd,0,0,os.POSIX_FADV_DONTNEED)
            finally: os.close(fd)
            evicted.append({'path':str(p),'bytes':p.stat().st_size})
        except Exception as e: errors.append({'path':str(p),'error':repr(e)})
    after=residency(targets)
    obj={'targets':evicted,'errors':errors,'before':before,'after':after,
         'scope':'only synthetic workspace source files and scratch .zvec-grep index files'}
    (REC/'targeted-cache-eviction.json').write_text(json.dumps(obj,indent=2)+'\n')
    return obj

class Mcp:
    def __init__(self):
        self.log=(REC/'mcp-stdio.stderr').open('ab')
        self.p=subprocess.Popen([str(B),'--server','--stdio','--home',str(APPHOME)],cwd=R,env=base_env,
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.log,bufsize=0)
        self.buf=b''; self.next_id=0; self.notifications=[]
    def send(self,obj):
        self.p.stdin.write((json.dumps(obj,separators=(',',':'))+'\n').encode()); self.p.stdin.flush()
    def receive_until(self,request_id,timeout=120):
        deadline=time.monotonic()+timeout
        while True:
            if b'\n' in self.buf:
                line,self.buf=self.buf.split(b'\n',1)
                if not line.strip(): continue
                msg=json.loads(line)
            else:
                remaining=deadline-time.monotonic()
                if remaining<=0: raise TimeoutError(f'MCP response timeout id={request_id}')
                ready,_,_=select.select([self.p.stdout],[],[],remaining)
                if not ready: raise TimeoutError(f'MCP response timeout id={request_id}')
                chunk=os.read(self.p.stdout.fileno(),65536)
                if not chunk: raise RuntimeError(f'MCP stdio closed; exit={self.p.poll()}')
                self.buf+=chunk; continue
            if msg.get('id')==request_id: return msg
            self.notifications.append(msg)
    def request(self,method,params=None,timeout=120):
        self.next_id+=1; rid=self.next_id
        self.send({'jsonrpc':'2.0','id':rid,'method':method,'params':params or {}})
        return self.receive_until(rid,timeout)
    def initialize(self):
        t0=time.perf_counter_ns()
        result=self.request('initialize',{'protocolVersion':'2025-03-26','capabilities':{},
            'clientInfo':{'name':'zg-appperf-lifecycle','version':'1.0'}})
        elapsed=(time.perf_counter_ns()-t0)/1e9
        self.send({'jsonrpc':'2.0','method':'notifications/initialized','params':{}})
        return result,elapsed
    def search(self,label,query,freshness=None):
        snap(label+'-daemon-before',DAEMON_PID); snap(label+'-mcp-before',self.p.pid)
        args={'root':str(WS),'query':query,'limit':5,'preview':'short'}
        if freshness: args['freshness']=freshness
        t0=time.perf_counter_ns()
        result=self.request('tools/call',{'name':'zvec_grep_search','arguments':args},timeout=180)
        wall=(time.perf_counter_ns()-t0)/1e9
        snap(label+'-daemon-after',DAEMON_PID); snap(label+'-mcp-after',self.p.pid)
        (REC/(label+'.json')).write_text(json.dumps({'label':label,'wall_s':wall,'query':query,
          'freshness':freshness,'result':result,'notifications_seen':len(self.notifications)},indent=2)+'\n')
        if 'error' in result: raise RuntimeError(f'MCP request failed: {result}')
        return result,wall
    def close(self):
        if self.p.stdin and not self.p.stdin.closed: self.p.stdin.close()
        try: self.p.wait(timeout=20)
        except subprocess.TimeoutExpired:
            self.p.terminate()
            try: self.p.wait(timeout=5)
            except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()
        self.log.close()

# Cold query: request from fresh CLI process after targeted eviction.
eviction=cold_evict()
semantic='Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.'
cli_args=[str(B),'--mode','server','--home',str(APPHOME),'--limit','5','--preview','short',semantic]
cli_out,cli_err,cold_wall=run_cmd('query-cold-cli',cli_args,cwd=WS,timeout=180)

mcp=Mcp()
atexit.register(mcp.close)
init_result,init_wall=mcp.initialize()
(REC/'mcp-initialize.json').write_text(json.dumps({'wall_s':init_wall,'response':init_result},indent=2)+'\n')
tools=mcp.request('tools/list')
(REC/'mcp-tools-list.json').write_text(json.dumps(tools,indent=2)+'\n')
if tools.get('error'): raise RuntimeError(f'tools/list failed: {tools}')

warm=[]
for i in range(1,6):
    _,wall=mcp.search(f'query-warm-mcp-{i}',semantic)
    warm.append(wall)
# Check an initial marker through the default agent MCP search tool.
initial_marker,_=mcp.search('query-initial-marker-mcp','APPPERF_MODIFY_OLD_000')

# The unchanged pass is a full public CLI index request and should be a no-op.
index_args=[str(B),'--index',str(WS),'--mode','server','--home',str(APPHOME),
            '--embedding','local/embeddinggemma-300m','--model-cache',str(MODEL),'--device','cpu']
_,_,noop_wall=run_cmd('index-unchanged',index_args,cwd=R,timeout=300)

updates=[]
def update(label,mutation,query,expected,forbidden=None):
    start=time.perf_counter_ns(); snap(label+'-mutation-before')
    details=mutation()
    mutation_done=time.perf_counter_ns()
    _,_,index_wall=run_cmd('index-'+label,index_args,cwd=R,timeout=300)
    index_done=time.perf_counter_ns()
    result,query_wall=mcp.search('freshness-'+label,query,'wait_for_fresh')
    end=time.perf_counter_ns()
    rendered=json.dumps(result,ensure_ascii=False)
    observed=(expected in rendered) if expected else True
    forbidden_observed=bool(forbidden and forbidden in rendered)
    record={'label':label,'mutation':details,'mutation_s':(mutation_done-start)/1e9,
       'index_cli_s':index_wall,'freshness_query_s':query_wall,'mutation_to_fresh_result_s':(end-start)/1e9,
       'expected_marker':expected or None,'expected_found':observed,'forbidden_marker':forbidden,
       'forbidden_found':forbidden_observed}
    updates.append(record)
    (REC/(label+'-summary.json')).write_text(json.dumps(record,indent=2)+'\n')
    if not observed or forbidden_observed:
        raise RuntimeError(f'freshness verification failed for {label}: {record}')

# Add six independent source files.
def add_files():
    d=WS/'src'/'application_add'; d.mkdir(parents=True,exist_ok=True); created=[]
    for i in range(6):
        p=d/f'new_{i:03}.rs'
        p.write_text(f'//! APPPERF_ADD_CANARY_{i:03}: validate fresh workspace dependency routing.\n'
          f'pub fn new_workspace_route_{i:03}() -> &\'static str {{ "APPPERF_ADD_CANARY_{i:03}" }}\n')
        created.append(str(p.relative_to(WS)))
    return {'files_added':len(created),'paths':created}
update('add',add_files,'APPPERF_ADD_CANARY_003','APPPERF_ADD_CANARY_003')

# Modify six existing files by replacing a unique old symbol/comment marker.
def modify_files():
    changed=[]
    for i in range(6):
        p=WS/'src'/'auth'/f'component_{i:03}.rs'
        before=p.read_text(); after=before.replace('APPPERF_MODIFY_OLD_', 'APPPERF_MODIFY_NEW_').replace('refresh_before_change_', 'refresh_after_change_')
        if before==after: raise RuntimeError(f'no mutation in {p}')
        p.write_text(after); changed.append(str(p.relative_to(WS)))
    return {'files_modified':len(changed),'paths':changed}
update('modify',modify_files,'APPPERF_MODIFY_NEW_000','APPPERF_MODIFY_NEW_000','APPPERF_MODIFY_OLD_000')

# Delete six source files that were indexed in the initial pass.
def delete_files():
    removed=[]
    for i in range(6):
        p=WS/'src'/'maintenance'/f'retired_{i:03}.rs'
        p.unlink(); removed.append(str(p.relative_to(WS)))
    return {'files_deleted':len(removed),'paths':removed}
update('delete',delete_files,'APPPERF_DELETE_CANARY_003','','retired_003.rs')

# The deleted marker is expected to be absent; output may mention the query text itself.
# Correct the preceding generic verification record by checking result text for a result-path marker.
# A no-results response must have no retired-file path or source snippet.
del_json=json.loads((REC/'freshness-delete.json').read_text())
del_text=json.dumps(del_json.get('result',{}),ensure_ascii=False)
if 'retired_003.rs' in del_text or '//! APPPERF_DELETE_CANARY_003' in del_text:
    raise RuntimeError('deleted source file still appears in MCP search results')

# Persisted status after all mutations via MCP's read-only status tool.
status=mcp.request('tools/call',{'name':'zvec_grep_index_status','arguments':{'root':str(WS)}},timeout=120)
(REC/'final-index-status-mcp.json').write_text(json.dumps(status,indent=2)+'\n')

# Finish this persistent stdio session before the daemon idle interval.
mcp.close()
summary={'cold_cli_query_s':cold_wall,'warm_mcp_query_s':warm,'mcp_initialize_s':init_wall,
  'unchanged_index_s':noop_wall,'updates':updates,'targeted_cache_eviction':eviction,
  'mcp_tool_count':len(tools.get('result',{}).get('tools',[])),
  'initial_marker_result_saved':'query-initial-marker-mcp.json'}
(REC/'post-index-summary.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps(summary,indent=2))
