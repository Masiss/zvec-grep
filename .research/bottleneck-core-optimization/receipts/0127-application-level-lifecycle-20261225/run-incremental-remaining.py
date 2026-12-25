#!/usr/bin/env python3
import atexit,json,os,pathlib,select,subprocess,sys,time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
S=pathlib.Path('/home/masis/.cache/zvec-grep-appperf-20261225')
REC=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225'
B=R/'.tmp/build/cargo-target/release/zg'; SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'
APP=S/'app-home'; WS=S/'workspace'; MODEL=S/'model-cache'; PID=int((REC/'daemon-pid.txt').read_text())
ENV=os.environ.copy()
for k in list(ENV):
 if k.startswith('ZVEC_GREP_OBSERVABILITY') or k in {'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE','ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'}: ENV.pop(k,None)
ENV.update({'ZVEC_GREP_HOME':str(APP),'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15','LD_LIBRARY_PATH':str(SDK),'TMPDIR':str(S/'tmp')})
SNAP=REC/'snapshot.py'; SNAPLOG=REC/'snapshots.jsonl'
def snap(label,pid=PID):
 x=subprocess.run([sys.executable,str(SNAP),label,str(pid),str(WS)],env=ENV,capture_output=True,text=True,check=True).stdout.strip()
 with SNAPLOG.open('a') as f:f.write(x+'\n')
 return json.loads(x)
def command(label,args,timeout=300):
 snap(label+'-before'); t=REC/(label+'.time'); o=REC/(label+'.out'); t0=time.perf_counter_ns()
 p=subprocess.run(['/usr/bin/time','-v','-o',str(t),*map(str,args)],cwd=R,env=ENV,capture_output=True,text=True,timeout=timeout)
 elapsed=(time.perf_counter_ns()-t0)/1e9; o.write_text(p.stdout+'\n--- STDERR ---\n'+p.stderr); snap(label+'-after')
 (REC/(label+'.meta.json')).write_text(json.dumps({'label':label,'argv':list(map(str,args)),'wall_s':elapsed,'returncode':p.returncode},indent=2)+'\n')
 if p.returncode: raise RuntimeError(f'{label} failed; see {o}')
 return p.stdout,elapsed
class Mcp:
 def __init__(self):
  self.err=(REC/'mcp-incremental.stderr').open('ab'); self.p=subprocess.Popen([str(B),'--server','--stdio','--home',str(APP)],cwd=R,env=ENV,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.err,bufsize=0); self.buf=b''; self.i=0
 def send(self,x): self.p.stdin.write((json.dumps(x,separators=(',',':'))+'\n').encode()); self.p.stdin.flush()
 def recv(self,rid,timeout=180):
  end=time.monotonic()+timeout
  while True:
   if b'\n' in self.buf:
    ln,self.buf=self.buf.split(b'\n',1)
    if not ln.strip():continue
    m=json.loads(ln)
   else:
    rem=end-time.monotonic()
    if rem<=0:raise TimeoutError(f'MCP id {rid}')
    ready,_,_=select.select([self.p.stdout],[],[],rem)
    if not ready:raise TimeoutError(f'MCP id {rid}')
    b=os.read(self.p.stdout.fileno(),65536)
    if not b:raise RuntimeError(f'MCP closed {self.p.poll()}')
    self.buf+=b;continue
   if m.get('id')==rid:return m
 def req(self,method,params=None):
  self.i+=1; self.send({'jsonrpc':'2.0','id':self.i,'method':method,'params':params or {}}); return self.recv(self.i)
 def init(self):
  start=time.perf_counter_ns(); x=self.req('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'appperf-incremental','version':'1'}}); self.send({'jsonrpc':'2.0','method':'notifications/initialized','params':{}}); return x,(time.perf_counter_ns()-start)/1e9
 def call_search(self,label,args):
  snap(label+'-daemon-before',PID); snap(label+'-mcp-before',self.p.pid); start=time.perf_counter_ns()
  result=self.req('tools/call',{'name':'zvec_grep_search','arguments':args}); wall=(time.perf_counter_ns()-start)/1e9
  snap(label+'-daemon-after',PID); snap(label+'-mcp-after',self.p.pid)
  (REC/(label+'.json')).write_text(json.dumps({'wall_s':wall,'arguments':args,'result':result},indent=2)+'\n')
  if result.get('error'):raise RuntimeError(f'{label}: {result}')
  return result,wall
 def close(self):
  if not self.p.stdin.closed:self.p.stdin.close()
  try:self.p.wait(timeout=15)
  except subprocess.TimeoutExpired:self.p.terminate();self.p.wait(timeout=5)
  self.err.close()

ix=[str(B),'--index',str(WS),'--mode','server','--home',str(APP),'--embedding','local/embeddinggemma-300m','--model-cache',str(MODEL),'--device','cpu']
m=Mcp(); atexit.register(m.close)
init,init_s=m.init(); (REC/'mcp-incremental-initialize.json').write_text(json.dumps({'wall_s':init_s,'response':init},indent=2)+'\n')

# File i is in domain i mod 5; these modifications touch six existing components.
change=[]; start=time.perf_counter_ns(); snap('modify-mutation-before')
domains=['auth','storage','search','daemon','cli']
for i in range(6):
 p=WS/'src'/domains[i%5]/f'component_{i:03}.rs'; before=p.read_text()
 after=before.replace('APPPERF_MODIFY_OLD_','APPPERF_MODIFY_NEW_').replace('refresh_before_change_','refresh_after_change_')
 if before==after:raise RuntimeError(f'no content changed: {p}')
 p.write_text(after);change.append(str(p.relative_to(WS)))
mutation_s=(time.perf_counter_ns()-start)/1e9
_,index_s=command('index-modify',ix)
new_args={'root':str(WS),'query':'APPPERF_MODIFY_NEW_000','limit':5,'preview':'short','freshness':'wait_for_fresh'}
new,query_s=m.call_search('freshness-modify-new',new_args)
old_args={'root':str(WS),'fts':['APPPERF_MODIFY_OLD_000'],'limit':5,'preview':'short','freshness':'wait_for_fresh'}
old,old_s=m.call_search('freshness-modify-old',old_args)
new_text=json.dumps(new,ensure_ascii=False); old_text=json.dumps(old,ensure_ascii=False)
if 'APPPERF_MODIFY_NEW_000' not in new_text:raise RuntimeError('new modified marker missing')
if 'APPPERF_MODIFY_OLD_000' in old_text:raise RuntimeError('old modified marker remains in search output')
(REC/'modify-summary.json').write_text(json.dumps({'files_modified':6,'paths':change,'mutation_s':mutation_s,'index_cli_s':index_s,'new_marker_query_s':query_s,'old_marker_absence_query_s':old_s,'new_marker_found':True,'old_marker_absent':True},indent=2)+'\n')

# Delete six initial files, then search exact FTS route and verify deleted paths are absent.
removed=[]; start=time.perf_counter_ns(); snap('delete-mutation-before')
for i in range(6):
 p=WS/'src'/'maintenance'/f'retired_{i:03}.rs'; p.unlink(); removed.append(str(p.relative_to(WS)))
mutation_s=(time.perf_counter_ns()-start)/1e9
_,index_s=command('index-delete',ix)
del_args={'root':str(WS),'fts':['APPPERF_DELETE_CANARY_003'],'limit':5,'preview':'short','freshness':'wait_for_fresh'}
del_result,query_s=m.call_search('freshness-delete',del_args)
rendered=json.dumps(del_result,ensure_ascii=False)
if 'retired_003.rs' in rendered or '//! APPPERF_DELETE_CANARY_003' in rendered:raise RuntimeError('deleted source still visible')
(REC/'delete-summary.json').write_text(json.dumps({'files_deleted':6,'paths':removed,'mutation_s':mutation_s,'index_cli_s':index_s,'freshness_query_s':query_s,'deleted_source_absent':True},indent=2)+'\n')
status=m.req('tools/call',{'name':'zvec_grep_index_status','arguments':{'root':str(WS)}})
(REC/'final-index-status-mcp.json').write_text(json.dumps(status,indent=2)+'\n')
m.close()
print(json.dumps({'mcp_initialize_s':init_s,'modify':json.loads((REC/'modify-summary.json').read_text()),'delete':json.loads((REC/'delete-summary.json').read_text())},indent=2))
