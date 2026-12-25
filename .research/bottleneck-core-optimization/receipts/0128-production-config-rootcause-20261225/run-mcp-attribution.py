#!/usr/bin/env python3
"""Run deterministic MCP indexing and incremental-write attribution on scratch roots only."""
import hashlib,json,os,pathlib,select,subprocess,sys,time
R=pathlib.Path('/home/masis/src/zvec-grep-perf-open-20261220')
REC=R/'.research/bottleneck-core-optimization/receipts/0128-production-config-rootcause-20261225'
SCR=REC/'scratch'; BIN=R/'.tmp/build/cargo-target/release/zg'
SDK=R/'.tmp/build/round62-zero-copy-ipc-testfix-sdk'
OLD_GENERATOR=R/'.research/bottleneck-core-optimization/receipts/0127-application-level-lifecycle-20261225/generate-workspace.py'
SMALL_MODEL_SRC=pathlib.Path('/home/masis/.zvec-grep-dogfood/models/model2vec')
GEMMA_SRC=pathlib.Path('/home/masis/.cache/qmd/models/hf_ggml-org_embeddinggemma-300M-Q8_0.gguf')
MODEL2VEC='local/potion-code-16m-v2'; GEMMA='local/embeddinggemma-300m'

def env_for(home,profile,resource):
    env=os.environ.copy()
    for k in list(env):
        if k.startswith('ZVEC_GREP_OBSERVABILITY') or k in {'ZVEC_PI_OBSERVABILITY','ZVEC_GREP_SERVER_URL','ZVEC_GREP_MODE','ZVEC_GREP_MCP_TOOLSET','ZVEC_GREP_API_KEY','HF_TOKEN','HUGGINGFACE_HUB_TOKEN'}: env.pop(k,None)
    tmp=REC/'tmp'; tmp.mkdir(parents=True,exist_ok=True)
    env.update({'ZVEC_GREP_HOME':str(home),'ZVEC_GREP_WATCHER_IDLE_TIMEOUT_SECONDS':'15','ZVEC_GREP_OBSERVABILITY':'1',
      'LD_LIBRARY_PATH':str(SDK),'TMPDIR':str(tmp),'ZG_PROFILE_MODE':'detailed',
      'ZG_PROFILE_PATH':str(REC/'profiles'/profile),'ZG_PROFILE_RUN_ID':profile,
      'ZG_INDEX_RESOURCE_PROFILE':str(REC/'profiles'/f'{profile}-index-resources.jsonl')})
    return env

def host_snapshot():
    def read(p):
        try:return pathlib.Path(p).read_text().strip()
        except OSError:return None
    mem={}
    for line in (read('/proc/meminfo') or '').splitlines():
        if ':' in line:
            k,v=line.split(':',1)
            if k in {'MemTotal','MemAvailable','SwapTotal','SwapFree'}:mem[k]=int(v.split()[0])
    return {'loadavg':read('/proc/loadavg'),'meminfo_kb':mem,'pressure':{k:read('/proc/pressure/'+k) for k in ('cpu','io','memory')},'nproc':os.cpu_count()}

def proc_snapshot(pid):
    p=pathlib.Path(f'/proc/{pid}')
    if not p.exists():return {'exited':True}
    st=(p/'stat').read_text().split(); io={k:int(v) for k,v in (x.split(':',1) for x in (p/'io').read_text().splitlines())}
    sm={}
    for line in (p/'smaps_rollup').read_text().splitlines():
        k,sep,v=line.partition(':')
        if sep and k in {'Rss','Pss','Pss_Anon','Pss_File','Anonymous','Swap'}:sm[k]=int(v.split()[0])
    names={}
    for f in (p/'task').glob('*/comm'):
        n=f.read_text().strip();names[n]=names.get(n,0)+1
    try:cpus=sorted(os.sched_getaffinity(pid))
    except (OSError,AttributeError):cpus=[]
    return {'cpu_user_ticks':int(st[13]),'cpu_sys_ticks':int(st[14]),'io':io,'smaps_kb':sm,'thread_names':names,'allowed_cpus':cpus}

def find_daemon_pid(home,timeout=20):
    target=str(home);end=time.monotonic()+timeout
    while time.monotonic()<end:
        for item in pathlib.Path('/proc').iterdir():
            if not item.name.isdigit():continue
            try:args=(item/'cmdline').read_bytes().decode(errors='ignore').split('\0')
            except OSError:continue
            if '--server' in args and 'run' in args and '--home' in args:
                ix=args.index('--home')
                if ix+1<len(args) and args[ix+1]==target:return int(item.name)
        time.sleep(.05)
    raise RuntimeError(f'could not find daemon PID for scratch home {target}')

def inventory(root):
    base=root/'.zvec-grep'; rows=[]
    if base.exists():
        for p in sorted(base.rglob('*')):
            if p.is_file():
                s=p.stat(); rel=p.relative_to(base).as_posix(); rows.append((rel,s.st_ino,s.st_size,s.st_mtime_ns))
    digest='\n'.join(f'{a}\t{b}\t{c}\t{d}' for a,b,c,d in rows).encode()
    groups={}
    for rel,ino,size,mtime in rows:
        parts=rel.split('/'); group='/'.join(parts[:2]) if len(parts)>1 else parts[0]
        g=groups.setdefault(group,{'files':0,'bytes':0});g['files']+=1;g['bytes']+=size
    return {'files':len(rows),'bytes':sum(x[2] for x in rows),'sha256':hashlib.sha256(digest).hexdigest(),'groups':groups,'rows':rows}

def inventory_delta(a,b):
    old={x[0]:x for x in a['rows']};new={x[0]:x for x in b['rows']}
    changed=[]
    for k in sorted(old.keys()|new.keys()):
        x,y=old.get(k),new.get(k)
        if x!=y:changed.append({'path':k,'before_bytes':None if x is None else x[2],'after_bytes':None if y is None else y[2]})
    by={}
    for x in changed:
        group='/'.join(x['path'].split('/')[:2]) if '/' in x['path'] else x['path']
        g=by.setdefault(group,{'changed_files':0,'net_size_delta_bytes':0});g['changed_files']+=1
        g['net_size_delta_bytes']+=(x['after_bytes'] or 0)-(x['before_bytes'] or 0)
    return {'changed_files':len(changed),'net_size_delta_bytes':sum((x['after_bytes'] or 0)-(x['before_bytes'] or 0) for x in changed),'by_component':by,'changed_paths':changed[:300]}

class Client:
    def __init__(self,home,profile):
        self.home=home; self.err=(REC/f'{profile}.mcp-stderr.log').open('ab')
        self.p=subprocess.Popen([str(BIN),'--server','--stdio','--listen','127.0.0.1:47321','--mcp-toolset','full','--home',str(home)],cwd=R,env=env_for(home,profile,str(REC/'profiles')),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.err,bufsize=0)
        self.buf=b'';self.ident=0;self.notifications=[]
        result=self.request('initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'zg-appperf-attribution','version':'1'}})
        self.send({'jsonrpc':'2.0','method':'notifications/initialized','params':{}})
        if result.get('error'):raise RuntimeError(f'initialize failed: {result}')
        tools=self.request('tools/list')
        names=[x['name'] for x in tools.get('result',{}).get('tools',[])]
        if 'zvec_grep_index' not in names:
            self.close(); stop_server(home)
            raise RuntimeError(f'index tool missing: {names}')
        self.daemon_pid=find_daemon_pid(home)
    def send(self,obj):self.p.stdin.write((json.dumps(obj,separators=(',',':'))+'\n').encode());self.p.stdin.flush()
    def response(self,rid,timeout=900):
        end=time.monotonic()+timeout
        while True:
            if b'\n' in self.buf:
                line,self.buf=self.buf.split(b'\n',1)
                if not line.strip():continue
                msg=json.loads(line)
            else:
                remain=end-time.monotonic()
                if remain<=0:raise TimeoutError(f'MCP request {rid} timed out; pid={self.p.pid}')
                ready,_,_=select.select([self.p.stdout],[],[],remain)
                if not ready:raise TimeoutError(f'MCP request {rid} timed out; pid={self.p.pid}')
                chunk=os.read(self.p.stdout.fileno(),65536)
                if not chunk:raise RuntimeError(f'MCP stdio closed, rc={self.p.poll()}')
                self.buf+=chunk;continue
            if msg.get('id')==rid:return msg
            self.notifications.append(msg)
    def request(self,method,params=None,timeout=900):
        self.ident+=1;rid=self.ident;self.send({'jsonrpc':'2.0','id':rid,'method':method,'params':params or {}});return self.response(rid,timeout)
    def tool(self,name,args,timeout=900):
        msg=self.request('tools/call',{'name':name,'arguments':args},timeout)
        result=msg.get('result',{})
        value=result.get('structuredContent')
        if value is None:
            for item in result.get('content',[]):
                if item.get('type')=='text':
                    try:value=json.loads(item['text']);break
                    except json.JSONDecodeError:pass
        if result.get('isError') or msg.get('error'):raise RuntimeError(f'{name} failed: {str(value or msg)[:1000]}')
        return value or {}
    def index(self,root,model,label):
        before=proc_snapshot(self.daemon_pid);host0=host_snapshot(); files0=inventory(root);t0=time.perf_counter_ns()
        value=self.tool('zvec_grep_index',{'root':str(root),'embedding':model,'device':'cpu','debug':True,'wait':True})
        wall=(time.perf_counter_ns()-t0)/1e9; files1=inventory(root);after=proc_snapshot(self.daemon_pid);host1=host_snapshot()
        debug=value.get('debug') or {}
        result={k:debug.get(k) for k in ('files_scanned','files_added','files_modified','files_pending','files_deleted','files_unchanged','files_failed','entities_created','duration_micros','timings','counters','skipped_counts')}
        if not debug: result={'debug_missing':True,'state':value.get('state'),'error':value.get('error')}
        obj={'label':label,'model':model,'pid':self.daemon_pid,'mcp_bridge_pid':self.p.pid,'mcp_wall_seconds':wall,'result':result,
          'index_inventory_before':{k:v for k,v in files0.items() if k!='rows'},'index_inventory_after':{k:v for k,v in files1.items() if k!='rows'},
          'index_inventory_delta':inventory_delta(files0,files1),'process_before':before,'process_after':after,
          'process_delta':{'cpu_user_ticks':after.get('cpu_user_ticks',0)-before.get('cpu_user_ticks',0),'cpu_sys_ticks':after.get('cpu_sys_ticks',0)-before.get('cpu_sys_ticks',0),
           'read_bytes':after.get('io',{}).get('read_bytes',0)-before.get('io',{}).get('read_bytes',0),'write_bytes':after.get('io',{}).get('write_bytes',0)-before.get('io',{}).get('write_bytes',0),
           'wchar':after.get('io',{}).get('wchar',0)-before.get('io',{}).get('wchar',0)},'host_before':host0,'host_after':host1}
        (REC/f'{label}.json').write_text(json.dumps(obj,indent=2)+'\n')
        if result.get('files_failed',0):raise RuntimeError(f'{label}: index failed files: {result}')
        return obj
    def close(self):
        if self.p.stdin and not self.p.stdin.closed:self.p.stdin.close()
        try:self.p.wait(timeout=30)
        except subprocess.TimeoutExpired:self.p.terminate();self.p.wait(timeout=10)
        self.err.close()

def stop_server(home):
    env=env_for(home,'shutdown',str(REC/'profiles'))
    for key in ('ZG_PROFILE_MODE','ZG_PROFILE_PATH','ZG_PROFILE_RUN_ID','ZG_INDEX_RESOURCE_PROFILE'):env.pop(key,None)
    env['ZVEC_GREP_OBSERVABILITY']='1'
    p=subprocess.run([str(BIN),'--server','off','--home',str(home)],cwd=R,env=env,capture_output=True,text=True,timeout=60)
    if p.returncode:raise RuntimeError(f'scratch server shutdown failed for {home}: {p.stdout} {p.stderr}')

def manifest(root):
    rows=[]
    for p in sorted(root.rglob('*')):
        if p.is_file() and '.zvec-grep' not in p.parts:
            rows.append((p.relative_to(root).as_posix(),p.stat().st_size,hashlib.sha256(p.read_bytes()).hexdigest()))
    h=hashlib.sha256('\n'.join(f'{a}\t{b}\t{c}' for a,b,c in rows).encode()).hexdigest()
    return {'file_count':len(rows),'source_bytes':sum(x[1] for x in rows),'sha256':h}

def add_files(root):
    added=[];d=root/'src'/'added';d.mkdir(parents=True,exist_ok=True)
    for i in range(6):
        p=d/f'added_{i:03}.rs'; lines=[f'//! APPPERF_ADD_{i:03}: new policy validation path.','use std::collections::HashMap;','',f'pub struct Added{i:03} {{ pub id: u64 }}']
        for j in range(8):lines += [f'pub fn added_{i:03}_{j:02}(items: &HashMap<u64, Added{i:03}>, id: u64) -> Option<Added{i:03}> {{ items.get(&id).cloned() }}','']
        p.write_text('\n'.join(lines));added.append(p)
    return added

def modify_files(root):
    domains=['auth','storage','search','daemon','cli'];out=[]
    for i in range(6):
        p3=root/'src'/domains[i%5]/f'component_{i:03}.rs';p5=root/'src'/domains[i%5]/f'component_{i:05}.rs';p=p3 if p3.exists() else p5;s=p.read_text();t=s.replace('APPPERF_MODIFY_OLD_','APPPERF_MODIFY_NEW_').replace('refresh_before_change_','refresh_after_change_')
        if s==t:raise RuntimeError(f'marker missing in {p}')
        p.write_text(t);out.append(p)
    return out

def delete_files(root):
    out=[]
    for i in range(6):
        p=root/'src'/'maintenance'/f'retired_{i:03}.rs';p.unlink();out.append(p)
    return out

def run_workspace(label,root,home,model,incremental):
    env=env_for(home,label,str(REC/'profiles'));client=Client(home,label)
    try:
        results=[client.index(root,model,label+'-initial')]
        if incremental:
            for op,mutate in [('add',add_files),('modify',modify_files),('delete',delete_files)]:
                mutation_start=time.perf_counter_ns();paths=mutate(root);mutation=(time.perf_counter_ns()-mutation_start)/1e9
                (REC/f'{label}-{op}-mutation.json').write_text(json.dumps({'files':len(paths),'mutation_seconds':mutation,'source_manifest_after':manifest(root)},indent=2)+'\n')
                results.append(client.index(root,model,f'{label}-{op}'))
        # A planned idle sample: server remains alive with no MCP work for 40s.
        idle0=proc_snapshot(client.daemon_pid);start=time.perf_counter_ns();time.sleep(40);idle1=proc_snapshot(client.daemon_pid)
        (REC/f'{label}-idle-40s.json').write_text(json.dumps({'idle_seconds':(time.perf_counter_ns()-start)/1e9,'before':idle0,'after':idle1,'host':host_snapshot()},indent=2)+'\n')
    finally:
        client.close(); stop_server(home)
    return results

if __name__=='__main__':
    # Small and large workspaces are generated in the worktree; no canonical index is copied.
    eg=SCR/'workspace-egemma'; ps=SCR/'workspace-potion-small'; pl=SCR/'workspace-potion-large'
    for root in (eg,ps,pl):
        if root.exists():raise SystemExit(f'refusing to reuse non-fresh scratch: {root}')
    subprocess.run([sys.executable,str(OLD_GENERATOR),str(eg)],check=True,capture_output=True,text=True)
    subprocess.run([sys.executable,str(OLD_GENERATOR),str(ps)],check=True,capture_output=True,text=True)
    subprocess.run([sys.executable,str(REC/'generate-large-workspace.py'),str(pl),'4300'],check=True,capture_output=True,text=True)
    for name,root in [('egemma',eg),('potion-small',ps),('potion-large',pl)]:
        (REC/f'{name}-workload-manifest.json').write_text(json.dumps(manifest(root),indent=2)+'\n')
    (REC/'run-configuration.json').write_text(json.dumps({'candidate_binary':str(BIN),'binary_sha256':hashlib.sha256(BIN.read_bytes()).hexdigest(),
      'source_commit':subprocess.run(['git','-C',str(R),'rev-parse','HEAD'],text=True,capture_output=True).stdout.strip(),
      'production_model':MODEL2VEC,'production_device':'cpu','production_model_cache_source':str(SMALL_MODEL_SRC),
      'nonproduction_reproduction_model':GEMMA,'nonproduction_source_file_sha256':hashlib.sha256(GEMMA_SRC.read_bytes()).hexdigest(),
      'scratch_root':str(SCR),'index_root_policy':'new generated synthetic workspaces only'},indent=2)+'\n')
    eg_home=SCR/'apphome-egemma';eg_home.mkdir(parents=True);(eg_home/'models').mkdir()
    import shutil
    shutil.copy2(GEMMA_SRC,eg_home/'models'/GEMMA_SRC.name)
    prod_home=SCR/'apphome-production';prod_home.mkdir(parents=True)
    shutil.copytree(SMALL_MODEL_SRC,prod_home/'models'/'model2vec')
    # Warm only the local model-cache pages; verify source and scratch model bytes match.
    for p in [eg_home/'models'/GEMMA_SRC.name,*list((prod_home/'models').rglob('*'))]:
        if p.is_file():hashlib.sha256(p.read_bytes()).hexdigest()
    (REC/'model-cache-copies.json').write_text(json.dumps({'embeddinggemma_source_sha256':hashlib.sha256(GEMMA_SRC.read_bytes()).hexdigest(),
      'embeddinggemma_scratch_sha256':hashlib.sha256((eg_home/'models'/GEMMA_SRC.name).read_bytes()).hexdigest(),
      'potion_source_files':sum(1 for p in SMALL_MODEL_SRC.rglob('*') if p.is_file()),
      'potion_source_bytes':sum(p.stat().st_size for p in SMALL_MODEL_SRC.rglob('*') if p.is_file()),
      'potion_scratch_bytes':sum(p.stat().st_size for p in (prod_home/'models'/'model2vec').rglob('*') if p.is_file())},indent=2)+'\n')
    results=[]
    results+=run_workspace('egemma-127',eg,eg_home,GEMMA,False)
    results+=run_workspace('potion-small-127',ps,prod_home,MODEL2VEC,True)
    results+=run_workspace('potion-large-4300',pl,prod_home,MODEL2VEC,True)
    (REC/'attribution-run-indexes.json').write_text(json.dumps(results,indent=2)+'\n')
    print(json.dumps([{'label':x['label'],'wall_s':x['mcp_wall_seconds'],'result':x['result'],'write_bytes':x['process_delta']['write_bytes']} for x in results],indent=2))
