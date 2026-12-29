"""hops.py BINARY: which guest code the JIT leaves to the interpreter during sql/migration.sql. BINARY needs patches/hop-stats.patch.
Run phases.py first: it unpacks the riscv64 binaries."""
import sys, os, bisect, collections
import lab
F=str(lab.WORK/"ram/hops"); os.environ["SNOWGLOB_HOPS"]=F
lab.mounts(); m=lab.Snowglob(port=18792,bin=sys.argv[1]).seed("10")
rd=lambda:{tuple(l.split()[:2]):tuple(map(int,l.split()[2:])) for l in open(F)}
try:
    k=dict(snowglob=m.addr,key=m.key,parent="seed",workers=1)
    lab.drive("snowglob","migration",n=25,**k); A=rd()
    ic=lambda: m.call("GET","/v1/sessions")
    lab.drive("snowglob","migration",n=20,first=100,**k); B=rd()
    maps=[l.split() for l in m.sh("seed","cat /proc/$(head -1 $PGDATA/postmaster.pid)/maps").splitlines()]
finally: m.remove()
def sy(p): return sorted((int(f[1],16),f[7],int(f[2],0)) for f in (l.split() for l in lab.sh("readelf","-W","--dyn-syms",lab.WORK/"riscv"/p.lstrip("/")).splitlines()) if len(f)>7 and f[3]=="FUNC" and f[6]!="UND")
S={p:sy(p) for p in ("/usr/local/bin/postgres","/lib/ld-musl-riscv64.so.1")}
def name(pc):
    for f in maps:
        a,b=(int(v,16) for v in f[0].split("-"))
        if a<=pc<b and len(f)>5:
            if f[5] not in S: return f[5]
            va=pc-a+int(f[2],16); y=S[f[5]]; i=bisect.bisect_right(y,(va,"\xff",0))-1
            return (y[i][1] if i>=0 and va<y[i][0]+max(1,y[i][2]) else f"static after {y[i][1] if i>=0 else '?'}")+f" {va:#x}"
    return "?"
R={"0":"unknown","1":"bad address","2":"misaligned access","3":"TLB refill limit","4":"page not mapped / not writable","5":"no compiled code"}
D={k:(v[0]-A.get(k,(0,0))[0],v[1]-A.get(k,(0,0))[1]) for k,v in B.items()}
by=collections.Counter(); hn=collections.Counter()
for (pc,r),(n,i) in D.items(): by[R[r]]+=i; hn[R[r]]+=n
print("per migration: interpreted Minsn", {k:round(v/20e6,2) for k,v in by.items()}, "hops", {k:v//20 for k,v in hn.items()})
for (pc,r),(n,i) in sorted(D.items(),key=lambda x:-x[1][1])[:22]: print(f"{i/20e3:9.1f}k insns {n/20:8.0f} hops  {R[r]:30} {name(int(pc,16))}")
