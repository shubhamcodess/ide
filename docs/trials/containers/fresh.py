# the Mac edits a file the container has just read; same length, so only the times tell
import subprocess,os
f='share/fresh.txt'; open(f,'w').write('00000')
subprocess.run("docker run -d --name trial-fr -v $PWD/share:/w trial-base sleep 200 >/dev/null",shell=True)
p=subprocess.Popen(["docker","exec","-i","trial-fr","sh","-c","while read x; do cat /w/fresh.txt 2>/dev/null; echo; done"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,bufsize=1)
stale=0; N=2000
for i in range(1,N+1):
    v=f"{i:05d}"
    if i%3==0:
        open(f+'.n','w').write(v); os.rename(f+'.n',f)
    elif i%3==1: open(f,'w').write(v)
    else:
        with open(f,'r+') as h: h.write(v)
    p.stdin.write("x\n"); got=p.stdout.readline().strip()
    stale+=got!=v
    if got!=v and stale<4: print("wanted",v,"got",got,"way",i%3)
print("edits",N,"stale reads",stale); p.stdin.close(); subprocess.run("docker rm -f trial-fr >/dev/null",shell=True); os.remove(f)
