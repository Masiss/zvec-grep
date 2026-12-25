import importlib.util, json, pathlib, sys, time
sys.dont_write_bytecode=True
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC=R/'.research/bottleneck-core-optimization/receipts/0129-potion-only-app-rerun-20261225'
HELPER=R/'.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225/run-mcp-attribution.py'
spec=importlib.util.spec_from_file_location('zg_appperf_helper',HELPER)
h=importlib.util.module_from_spec(spec);spec.loader.exec_module(h)
h.REC=REC;h.SCR=REC/'scratch';h.GEMMA_SRC=None;h.GEMMA=None
home=REC/'scratch/apphome-potion';root=REC/'scratch/workspace-potion'
client=None
try:
 client=h.Client(home,'potion-raw-response-check')
 before=h.proc_snapshot(client.daemon_pid); t=time.perf_counter_ns()
 raw=client.request('tools/call',{'name':'zvec_grep_search','arguments':{'root':str(root),'query':'Find workspace watcher lifecycle, authorization policy validation, and semantic search query routing.','limit':5,'preview':'short'}},timeout=180)
 wall=(time.perf_counter_ns()-t)/1e9; after=h.proc_snapshot(client.daemon_pid)
 status=client.request('tools/call',{'name':'zvec_grep_index_status','arguments':{'root':str(root)},},timeout=60)
 result=raw.get('result',{})
 out={'wall_seconds':wall,'rpc_error':raw.get('error'),'tool_isError':result.get('isError'),'raw_result':result,'daemon_before':before,'daemon_after':after,'status_rpc':status}
 (REC/'query-raw-response-check.json').write_text(json.dumps(out,indent=2,ensure_ascii=False)+'\n')
 print('wall_ms',round(wall*1000,3),'rpc_error',raw.get('error'),'tool_isError',result.get('isError'),'content_items',len(result.get('content',[])))
 for item in result.get('content',[]):
  text=item.get('text','');print('content_type',item.get('type'),'text_chars',len(text),'preview',text[:600].replace('\n',' '))
except Exception as exc:
 (REC/'query-raw-response-check-error.txt').write_text(repr(exc)+'\n')
 raise
finally:
 if client is not None:client.close()
 h.stop_server(home)
