#!/usr/bin/env python3
import json, os, pathlib, subprocess, sys, time
label = sys.argv[1]
pid = int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2] != "-" else None
root = pathlib.Path(sys.argv[3]) if len(sys.argv) > 3 else None

def text(path):
    try: return pathlib.Path(path).read_text(errors="replace")
    except OSError: return None

def keyvals(path):
    out = {}
    raw = text(path)
    if raw:
        for line in raw.splitlines():
            if ":" in line:
                k,v=line.split(":",1); out[k]=v.strip()
    return out

def pressure(name):
    raw=text(f"/proc/pressure/{name}")
    return raw

obj={"label":label,"time_ns":time.time_ns(),"iso":time.strftime("%Y-%m-%dT%H:%M:%S%z"),
     "loadavg":os.getloadavg(),"meminfo":keyvals("/proc/meminfo"),
     "pressure":{"cpu":pressure("cpu"),"io":pressure("io"),"memory":pressure("memory")},
     "self_affinity":sorted(os.sched_getaffinity(0))}
if pid:
    base=pathlib.Path(f"/proc/{pid}")
    obj["pid"]=pid
    try:
        obj["proc_status"]=keyvals(base/"status")
        obj["proc_io"]=keyvals(base/"io")
        obj["smaps_rollup"]=keyvals(base/"smaps_rollup")
        fds=list((base/"fd").iterdir())
        obj["fd_count"]=len(fds)
        if root:
            workspace_fds=[]
            for fd in fds:
                try:
                    target=os.readlink(fd)
                    if str(root) in target: workspace_fds.append(target)
                except OSError: pass
            obj["workspace_fds"]=workspace_fds
            maps=text(base/"maps") or ""
            obj["workspace_mappings"]=[line for line in maps.splitlines() if str(root) in line]
        obj["cmdline"]=(base/"cmdline").read_bytes().replace(b"\0",b" ").decode(errors="replace")
        stat=(base/"stat").read_text().split()
        obj["cpu_ticks"]={"utime":int(stat[13]),"stime":int(stat[14]),"starttime":int(stat[21])}
        affinity=subprocess.run(["taskset","-pc",str(pid)],text=True,capture_output=True).stdout.strip()
        obj["affinity"]=affinity
    except Exception as e: obj["proc_error"]=repr(e)
if root:
    try:
        st=os.statvfs(root); obj["fs"]={"path":str(root),"free_bytes":st.f_bavail*st.f_frsize,"total_bytes":st.f_blocks*st.f_frsize}
        obj["index_tree_bytes"]=sum(p.stat().st_size for p in root.joinpath(".zvec-grep").rglob("*") if p.is_file())
    except Exception as e: obj["fs_error"]=repr(e)
ps=subprocess.run(["ps","-eo","pid,ppid,stat,pcpu,rss,etimes,args","--sort=-pcpu"],text=True,capture_output=True)
obj["top_processes"]=ps.stdout.splitlines()[:18]
print(json.dumps(obj,sort_keys=True))
