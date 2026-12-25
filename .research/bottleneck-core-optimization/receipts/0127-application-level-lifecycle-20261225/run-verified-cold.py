#!/usr/bin/env python3
import ctypes,json,mmap,os,pathlib,select,subprocess,sys,time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220'); S=pathlib.Path('/home/masis/.cache/zvec-grep-appperf-20261225')
REC=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225'; B=R/'.tmp/build/cargo-target/release/zg'; SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'; APP=S/'app-home'; WS=S/'workspace'; PID=int((REC/'daemon-pid.txt').read_text())
ENV=os.environ.copy()
for k in list(ENV):
 if k.startswith('ZVEC_GREP_OBSERVABILITY') or k in {'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE','ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'}:ENV.pop(k,None)
ENV.update({'ZVEC_GREP_HOME':str(APP),'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15','LD_LIBRARY_PATH':str(SDK),'TMPDIR':str(S/'tmp')})
SNAP=REC/'snapshot.py'; LOG=REC/'snapshots.jsonl'
def snap(label,pid=PID):
 o=subprocess.run([sys.executable,str(SNAP),label,str(pid),str(WS)],env=ENV,capture_output=True,text=True,check=True).stdout.strip()
 with LOG.open('a') as f:f.write(o+'\n')
 return json.loads(o)
libc=ctypes.CDLL(None,use_errno=True); page=os.sysconf('SC_PAGE_SIZE')
def resident(paths):
 total=hot=0; errors=[]
 for p in paths:
  n=p.stat().st_size
  if n<=0:continue
  fd=os.open(p,os.O_RDONLY)
  try:
   mm=mmap.mmap(fd,n,access=mmap.ACCESS_COPY)
   try:
    view=ctypes.c_char.from_buffer(mm); addr=ctypes.addressof(view); count=(n+page-1)//page; vec=(ctypes.c_ubyte*count)()
    rv=libc.mincore(ctypes.c_void_p(addr),ctypes.c_size_t(n),vec)
    if rv:raise OSError(ctypes.get_errno(),os.strerror(ctypes.get_errno()))
    hot+=sum(int(x)&1 for x in vec); total+=count; del view
   finally:mm.close()
  except Exception as e:errors.append({'path':str(p),'error':repr(e)})
  finally:os.close(fd)
 return {'pages_total':total,'pages_resident':hot,'fraction':hot/total if total else None,'errors':errors}
paths=[]
for d in (WS/'.zvec-grep',WS/'src',WS/'Cargo.toml'):
 if d.is_file():paths.append(d)
 elif d.is_dir():paths.extend(p for p in d.rglob('*') if p.is_file())
before=resident(paths); fadvise_errors=[]; bytes_targeted=0
for p in paths:
 try:
  fd=os.open(p,os.O_RDONLY)
  try:os.posix_fadvise(fd,0,0,os.POSIX_FADV_DONTNEED)
  finally:os.close(fd)
  bytes_targeted+=p.stat().st_size
 except Exception as e:fadvise_errors.append({'path':str(p),'error':repr(e)})
after=resident(paths)
(REC/'targeted-cache-eviction-verified.json').write_text(json.dumps({'scope':'synthetic scratch workspace source + workspace .zvec-grep index only','file_count':len(paths),'bytes_targeted':bytes_targeted,'before':before,'after_fadvise':after,'fadvise_errors':fadvise_errors},indent=2)+'\n')
query='Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.'
if after['errors']:raise RuntimeError(f'mincore failed: {after["errors"][:1]}')
if before['pages_resident'] and after['pages_resident']>=before['pages_resident']:
 print('TARGETED_EVICTION_NOT_VERIFIED; no cold-query claim')
else:
 snap('query-cold-verified-before'); t=REC/'query-cold-verified.time'; o=REC/'query-cold-verified.out'; start=time.perf_counter_ns()
 p=subprocess.run(['/usr/bin/time','-v','-o',str(t),str(B),'--mode','server','--home',str(APP),'--limit','5','--preview','short',query],cwd=WS,env=ENV,capture_output=True,text=True,timeout=180)
 wall=(time.perf_counter_ns()-start)/1e9; o.write_text(p.stdout+'\n--- STDERR ---\n'+p.stderr); snap('query-cold-verified-after')
 after_query=resident(paths)
 if p.returncode:raise RuntimeError(f'cold CLI query failed; see {o}')
 (REC/'query-cold-verified.meta.json').write_text(json.dumps({'wall_s':wall,'returncode':p.returncode,'query':query,'residency_after_query':after_query},indent=2)+'\n')

# One same-state warm request through the persistent agent-facing MCP stdio path.
class Mcp:
 def __init__(self):
  self.err=(REC/'mcp-verified-cold.stderr').open('ab'); self.p=subprocess.Popen([str(B),'--server','--stdio','--home',str(APP)],cwd=R,env=ENV,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.err,bufsize=0); self.buf=b''; self.i=0
 def req(self,method,params=None):
  self.i+=1; self.p.stdin.write((json.dumps({'jsonrpc':'2.0','id':self.i,'method':method,'params':params or {}},separators=(',',':'))+'\n').encode()); self.p.stdin.flush(); end=time.monotonic()+120
  while True:
   if b'\n' in self.buf:
    line,self.buf=self.buf.split(b'\n',1)
    if not line.strip():continue
    msg=json.loads(line)
   else:
    ready,_,_=select.select([self.p.stdout],[],[],max(0,end-time.monotonic()))
    if not ready:raise TimeoutError(method)
    data=os.read(self.p.stdout.fileno(),65536)
    if not data:raise RuntimeError('MCP stdio closed')
    self.buf+=data;continue
   if msg.get('id')==self.i:return msg
 def close(self):
  self.p.stdin.close()
  try:self.p.wait(timeout=15)
  except subprocess.TimeoutExpired:self.p.terminate();self.p.wait(timeout=5)
  self.err.close()
m=Mcp()
init=m.req('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'appperf-cold-check','version':'1'}})
m.p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}\n');m.p.stdin.flush()
snap('query-warm-verified-daemon-before',PID);snap('query-warm-verified-mcp-before',m.p.pid); start=time.perf_counter_ns()
warm=m.req('tools/call',{'name':'zvec_grep_search','arguments':{'root':str(WS),'query':query,'limit':5,'preview':'short'}})
warm_s=(time.perf_counter_ns()-start)/1e9;snap('query-warm-verified-daemon-after',PID);snap('query-warm-verified-mcp-after',m.p.pid)
(REC/'query-warm-verified.json').write_text(json.dumps({'wall_s':warm_s,'response':warm,'initialize':init},indent=2)+'\n');m.close()
print(json.dumps({'cold_cli_s':json.loads((REC/'query-cold-verified.meta.json').read_text())['wall_s'] if (REC/'query-cold-verified.meta.json').exists() else None,'warm_mcp_s':warm_s,'residency_before':before,'residency_after_fadvise':after,'residency_after_query':after_query if 'after_query' in locals() else None},indent=2))
