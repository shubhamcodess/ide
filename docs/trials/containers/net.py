import socket,sys,time
def go(kind,addr,n):
    s=socket.socket(socket.AF_UNIX if kind=="unix" else socket.AF_INET); s.connect(addr); t=time.time(); got=0; b=bytearray(1<<20)
    while got<n:
        k=s.recv_into(b)
        if not k: break
        got+=k
    d=time.time()-t; return f"{got*8/d/1e9:.1f} Gbit/s ({got>>20} MiB)"
print(sys.argv[1], go(sys.argv[1], sys.argv[2] if sys.argv[1]=="unix" else ("127.0.0.1",int(sys.argv[2])), 2<<30))
