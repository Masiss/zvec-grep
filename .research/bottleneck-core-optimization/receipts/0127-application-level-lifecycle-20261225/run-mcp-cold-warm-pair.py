#!/usr/bin/env python3
import ctypes,json,mmap,os,pathlib,select,subprocess,sys,time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220'); S=pathlib.Path('/home/masis/.cache/zvec-grep-appperf-20261225'); REC=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225'; B=R/'.tmp/build/cargo-target/release/zg'; SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'; APP=S/'app-home'; WS=S/'workspace'; PID=int((REC/'daemon-pid.txt').read_text())
E=os.environ.copy()
for k in list(E):
 if k.startswith('ZVEC_GREP_OBSERVABILITY') or k in {'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE','ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'}:E.pop(k,None)
E.update({'ZVEC_GREP_HOME':str(APP),'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15','LD_LIBRARY_PATH':str(SDK),'TMPDIR':str(S/'tmp')})
SNAP=REC/'snapshot.py'; sl=REC/'snapshots.jsonl'; page=os.sysconf('SC_PAGE_SIZE'); libc=ctypes.CDLL(None,use_errno=True)
def snap(label,pid=PID):
 x=subprocess.run([sys.executable,str(SNAP),label,str(pid),str(WS)],env=E,capture_output=True,text=True,check=True).stdout.strip()
 with sl.open('a') as f:f.write(x+'\n')
 return json.loads(x)
def residency(paths):
 total=hot=0; errors=[]
 for p in paths:
  n=p.stat().st_size
  if n<=0:continue
  fd=os.open(p,os.O_RDONLY)
  try:
   mm=mmap.mmap(fd,n,access=mmap.ACCESS_COPY)
   try:
    view=ctypes.c_char.from_buffer(mm); addr=ctypes.addressof(view); count=(n+page-1)//page; vec=(ctypes.c_ubyte*count)(); rv=libc.mincore(ctypes.c_void_p(addr),ctypes.c_size_t(n),vec)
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
pre=residency(paths); targeted=0
for p in paths:
 fd=os.open(p,os.O_RDONLY)
 try:os.posix_fadvise(fd,0,0,os.POSIX_FADV_DONTNEED)
 finally:os.close(fd)
 targeted+=p.stat().st_size
post=residency(paths)
class Client:
 def __init__(self):
  self.err=(REC/'mcp-cold-warm.stderr').open('ab');self.p=subprocess.Popen([str(B),'--server','--stdio','--home',str(APP)],cwd=R,env=E,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.err,bufsize=0);self.buf=b'';self.i=0
 def req(self,m,params=None,timeout=180):
  self.i+=1;rid=self.i;self.p.stdin.write((json.dumps({'jsonrpc':'2.0','id':rid,'method':m,'params':params or {}},separators=(',',':'))+'\n').encode());self.p.stdin.flush();end=time.monotonic()+timeout
  while True:
   if b'\n' in self.buf:
    ln,self.buf=self.buf.split(b'\n',1)
    if not ln.strip():continue
    x=json.loads(ln)
   else:
    ready,_,_=select.select([self.p.stdout],[],[],max(0,end-time.monotonic()))
    if not ready:raise TimeoutError(m)
    b=os.read(self.p.stdout.fileno(),65536)
    if not b:raise RuntimeError('MCP stdio EOF')
    self.buf+=b;continue
   if x.get('id')==rid:return x
 def search(self,label,q):
  snap(label+'-daemon-before',PID);snap(label+'-mcp-before',self.p.pid); t=time.perf_counter_ns();r=self.req('tools/call',{'name':'zvec_grep_search','arguments':{'root':str(WS),'query':q,'limit':5,'preview':'short'}});secs=(time.perf_counter_ns()-t)/1e9;snap(label+'-daemon-after',PID);snap(label+'-mcp-after',self.p.pid)
  (REC/(label+'.json')).write_text(json.dumps({'wall_s':secs,'response':r,'residency_after':residency(paths)},indent=2)+'\n');return secs,r
 def close(self):
  self.p.stdin.close()
  try:self.p.wait(timeout=15)
  except subprocess.TimeoutExpired:self.p.terminate();self.p.wait(timeout=5)
  self.err.close()
c=Client(); init=c.req('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'mcp-cold-warm-pair','version':'1'}});c.p.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}\n');c.p.stdin.flush()
q='Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.'
a,ra=c.search('mcp-cold-pair',q);b,rb=c.search('mcp-warm-pair',q);c.close()
result={'target_files':len(paths),'target_bytes':targeted,'residency_before_fadvise':pre,'residency_after_fadvise':post,'mcp_cold_s':a,'mcp_warm_s':b,'initialize':init,'cold_error':ra.get('error'),'warm_error':rb.get('error')}
(REC/'mcp-cold-warm-pair-summary.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result,indent=2))
