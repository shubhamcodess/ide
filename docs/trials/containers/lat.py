import subprocess,time,sys,statistics as st
def m(name,cmd,n=8,pre=None):
    r=[]
    for _ in range(n):
        if pre: subprocess.run(pre,capture_output=True)
        t=time.time(); p=subprocess.run(cmd,capture_output=True); r.append((time.time()-t)*1000)
        if p.returncode: print(name,p.stderr.decode()[:200]); return
    print(f"{name:22} median {st.median(r):5.0f} ms  worst {max(r):5.0f}")
d="docker"
img=sys.argv[1] if len(sys.argv)>1 else "base"
m("docker program alone",[d,"version"]); m("run --rm",[d,"run","--rm",img,"true"],12); m("run --rm no network",[d,"run","--rm","--network","none",img,"true"])
subprocess.run([d,"rm","-f","trial-lat1"],capture_output=True); subprocess.run([d,"run","-d","--name","trial-lat1",img,"sleep","900"],capture_output=True)
m("start a stopped one",[d,"start","trial-lat1"],pre=[d,"kill","trial-lat1"]); m("pause",[d,"pause","trial-lat1"],pre=[d,"unpause","trial-lat1"]); m("resume",[d,"unpause","trial-lat1"],pre=[d,"pause","trial-lat1"]); m("exec",[d,"exec","trial-lat1","true"]); m("kill",[d,"kill","trial-lat1"],pre=[d,"start","trial-lat1"])
subprocess.run([d,"rm","-f","trial-lat1"],capture_output=True)
