#!/usr/bin/env python3
import json,os,pathlib,select,subprocess,sys,time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220'); S=pathlib.Path('/home/masis/.cache/zvec-grep-appperf-20261225'); REC=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225'; B=R/'.tmp/build/cargo-target/release/zg'; SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'; APP=S/'app-home'; WS=S/'workspace'; PID=int((REC/'restart-daemon-pid.txt').read_text())
E=os.environ.copy()
for k in list(E):
 if k.startswith('ZVEC_GREP_OBSERVABILITY') or k in {'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE','ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'}:E.pop(k,None)
E.update({'ZVEC_GREP_HOME':str(APP),'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15','LD_LIBRARY_PATH':str(SDK),'TMPDIR':str(S/'tmp')})
SNAP=REC/'snapshot.py'; slog=REC/'snapshots.jsonl'
def snap(label,pid):
 s=subprocess.run([sys.executable,str(SNAP),label,str(pid),str(WS)],env=E,capture_output=True,text=True,check=True).stdout.strip();slog.open('a').write(s+'\n');return json.loads(s)
err=(REC/'mcp-after-restart.stderr').open('ab'); proc=subprocess.Popen([str(B),'--server','--stdio','--home',str(APP)],cwd=R,env=E,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=err,bufsize=0);buf=b'';seq=0
def request(method,params=None,timeout=300):
 global buf,seq
 seq+=1;rid=seq;proc.stdin.write((json.dumps({'jsonrpc':'2.0','id':rid,'method':method,'params':params or {}},separators=(',',':'))+'\n').encode());proc.stdin.flush();end=time.monotonic()+timeout
 while True:
  if b'\n' in buf:
   line,buf=buf.split(b'\n',1)
   if not line.strip():continue
   msg=json.loads(line)
  else:
   ready,_,_=select.select([proc.stdout],[],[],max(0,end-time.monotonic()))
   if not ready:raise TimeoutError(method)
   data=os.read(proc.stdout.fileno(),65536)
   if not data:raise RuntimeError(f'MCP stdio EOF {proc.poll()}')
   buf+=data;continue
  if msg.get('id')==rid:return msg
start=time.perf_counter_ns();init=request('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'appperf-restart','version':'1'}});init_s=(time.perf_counter_ns()-start)/1e9
proc.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}\n');proc.stdin.flush()
q='APPPERF_ADD_CANARY_003'; snap('restart-first-query-daemon-before',PID);snap('restart-first-query-mcp-before',proc.pid);t=time.perf_counter_ns();result=request('tools/call',{'name':'zvec_grep_search','arguments':{'root':str(WS),'query':q,'limit':5,'preview':'short','freshness':'wait_for_fresh'}});query_s=(time.perf_counter_ns()-t)/1e9;snap('restart-first-query-daemon-after',PID);snap('restart-first-query-mcp-after',proc.pid)
text=json.dumps(result,ensure_ascii=False)
(REC/'restart-first-query.json').write_text(json.dumps({'initialize_s':init_s,'query_s':query_s,'expected_marker':q,'marker_found':q in text,'response':result},indent=2)+'\n')
if q not in text:raise RuntimeError('persisted marker not found after daemon restart')
# Status is measured separately after the first query; it validates the durable index state.
st=REC/'restart-status.time';so=REC/'restart-status.out';snap('restart-status-before',PID);t=time.perf_counter_ns();p=subprocess.run(['/usr/bin/time','-v','-o',str(st),str(B),'--status',str(WS),'--mode','server','--home',str(APP)],cwd=R,env=E,capture_output=True,text=True,timeout=120);status_s=(time.perf_counter_ns()-t)/1e9;so.write_text(p.stdout+'\n--- STDERR ---\n'+p.stderr);snap('restart-status-after',PID)
if p.returncode:raise RuntimeError('CLI status failed')
(REC/'restart-status.meta.json').write_text(json.dumps({'wall_s':status_s,'returncode':p.returncode},indent=2)+'\n')
proc.stdin.close();proc.wait(timeout=20);err.close()
print(json.dumps({'initialize_s':init_s,'first_query_s':query_s,'marker_found':True,'status_s':status_s},indent=2))
