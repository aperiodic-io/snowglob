"""Postgres in a real machine, checked over the wire.

  postgres.py latency PORT N
  postgres.py crash PORT ROUNDS LOG COMMAND...   kill -9 COMMAND at random moments while clients
                                                 commit; every acknowledged row must be there after"""
import random, signal, subprocess, sys, threading, time
import socket,struct,hashlib,hmac,base64,os
class PG:
    def __init__(s,port,pw="x",user="postgres",timeout=60):
        s.k=socket.create_connection(("127.0.0.1",port),timeout=timeout); s.k.setsockopt(6,1,1); s.b=b""
        p=struct.pack("!I",196608)+b"user\0"+user.encode()+b"\0\0"; s.k.sendall(struct.pack("!I",len(p)+4)+p)
        while True:
            t,m=s.msg()
            if t==b"E": raise RuntimeError(m)
            if t==b"R":
                c=struct.unpack("!I",m[:4])[0]
                if c==10:
                    n=base64.b64encode(os.urandom(12)).decode(); first="n=,r="+n; r=("n,,"+first).encode()
                    s.send(b"p",b"SCRAM-SHA-256\0"+struct.pack("!I",len(r))+r)
                elif c==11:
                    sf=m[4:].decode(); d=dict(x.split("=",1) for x in sf.split(","))
                    sp=hashlib.pbkdf2_hmac("sha256",pw.encode(),base64.b64decode(d["s"]),int(d["i"]))
                    ck=hmac.digest(sp,b"Client Key","sha256"); wo="c=biws,r="+d["r"]; am=",".join([first,sf,wo]).encode()
                    sig=hmac.digest(hashlib.sha256(ck).digest(),am,"sha256"); pr=bytes(a^b for a,b in zip(ck,sig))
                    s.send(b"p",(wo+",p="+base64.b64encode(pr).decode()).encode())
            if t==b"K": s.key=m[4:]
            if t==b"Z": return
    def send(s,t,b): s.k.sendall(t+struct.pack("!I",len(b)+4)+b)
    def rd(s,n):
        while len(s.b)<n:
            d=s.k.recv(65536)
            if not d: raise ConnectionError("closed")
            s.b+=d
        r,s.b=s.b[:n],s.b[n:]; return r
    def msg(s):
        t=s.rd(1); n=struct.unpack("!I",s.rd(4))[0]; return t,s.rd(n-4)
    def q(s,sql):
        s.send(b"Q",sql.encode()+b"\0"); rows=[]; err=None
        while True:
            t,m=s.msg()
            if t==b"D":
                n=struct.unpack("!H",m[:2])[0]; o=2; r=[]
                for _ in range(n):
                    l=struct.unpack("!i",m[o:o+4])[0]; o+=4; r.append(m[o:o+l].decode() if l>=0 else None); o+=max(l,0)
                rows.append(r)
            elif t==b"E": err=m
            elif t==b"Z":
                if err: raise RuntimeError(err)
                return rows


def latency():
    port=int(sys.argv[2]); n=int(sys.argv[3])
    def pct(name,v):
        v=sorted(v); f=lambda q:v[min(len(v)-1,int(len(v)*q))]*1e6
        print(f"{name:42} min {v[0]*1e6:9.0f}  p50 {f(.5):9.0f}  p95 {f(.95):9.0f}  p99 {f(.99):9.0f} us  n={len(v)}",flush=True)
    c=PG(port); c.q("create table if not exists lat(i int)")
    def run(sql,want,gap,n):
        v=[]
        for _ in range(n):
            time.sleep(gap); t=time.perf_counter(); r=c.q(sql); v.append(time.perf_counter()-t); assert r==want,r
        return v
    run("select 1",[["1"]],0,50)
    pct("select 1, back to back",run("select 1",[["1"]],0,n))
    pct("select 1, machine asleep 20 ms before",run("select 1",[["1"]],.02,n//2))
    pct("insert, durable commit",run("insert into lat values(1)",[],0,n))
    v=[]
    for _ in range(max(5,n//20)):
        t=time.perf_counter(); d=PG(port); assert d.q("select 1")==[["1"]]; v.append(time.perf_counter()-t); d.k.close()
    pct("new connection + login + select 1",v)


def crash():
    port=int(sys.argv[2]); rounds=int(sys.argv[3]); log=sys.argv[4]; cmd=sys.argv[5:]
    def up():
        p=subprocess.Popen(cmd,stdout=open(log,"a"),stderr=subprocess.STDOUT,start_new_session=True); t=time.time()
        while True:
            try: c=PG(port,timeout=30); return p,c,time.time()-t
            except (OSError,ConnectionError,RuntimeError) as e:
                # 57P03 is Postgres saying that it is still starting.
                if isinstance(e,RuntimeError) and b"57P03" not in e.args[0]: raise
                assert p.poll() is None,"daemon exited"; assert time.time()-t<90,"no answer"; time.sleep(.02)
    p,c,_=up(); c.q("drop table if exists w"); c.q("create table w(k int, i int, primary key(k,i))")
    N=4; acked=[0]*N; rec=[]
    def writer(k):
        try:
            d=PG(port)
            while True:
                d.q(f"insert into w values({k},{acked[k]+1})"); acked[k]+=1
        except (OSError,ConnectionError): pass
    for r in range(rounds):
        ts=[threading.Thread(target=writer,args=(k,)) for k in range(N)]; [t.start() for t in ts]
        time.sleep(.4+random.random()*1.2); os.kill(p.pid,signal.SIGKILL); p.wait(); [t.join() for t in ts]
        p,c,dt=up(); rec.append(dt)
        for k in range(N):
            n,m=map(int,c.q(f"select count(*), coalesce(max(i),0) from w where k={k}")[0])
            assert n==m,f"round {r}: gap in {k}: {n} rows, max {m}"
            assert acked[k]<=n<=acked[k]+1,f"round {r}: LOST k={k} acked {acked[k]} found {n}"
            acked[k]=n
    assert sum(acked)>rounds
    print(f"{rounds} kills, {sum(acked)} acknowledged commits, none lost; restart to first query {min(rec):.2f}-{max(rec):.2f} s")
    c.q("drop table w"); os.kill(p.pid,signal.SIGTERM); print("clean exit",p.wait(30))


if __name__ == "__main__":
    {"latency": latency, "crash": crash}[sys.argv[1]]()
