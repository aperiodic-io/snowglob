#!/usr/bin/env python3
"""run.py NAME [--sizes 10,100,1000] [--providers a,b] [--works light,migration,heavy] [--n 1,10,50,200] [--reps 3] [--limit 60]
Matrix of seed size x provider x work x number of tests. Appends one JSON object per run to results/NAME.jsonl.
A run whose predecessor predicts more than --limit seconds is skipped and recorded as skipped."""
import argparse, json, os, random, shutil, subprocess, sys, time
import lab

RAM17 = dict(where="ram", version=17)
PROVIDERS = {
    # name: (kind, cluster, driver options)
    "template-wal-ram": ("cluster", RAM17, dict(provider="template", strategy="WAL_LOG")),
    "template-file-ram": ("cluster", RAM17, dict(provider="template", strategy="FILE_COPY")),
    "template-wal-disk": ("cluster", dict(where="disk", version=17), dict(provider="template", strategy="WAL_LOG")),
    "template-file-disk": ("cluster", dict(where="disk", version=17), dict(provider="template", strategy="FILE_COPY")),
    "template-default-disk": ("cluster", dict(where="disk", version=17, tuned=False), dict(provider="template", strategy="WAL_LOG")),
    "template-clone-xfs18": ("cluster", dict(where="xfs", version=18, conf="file_copy_method = clone"), dict(provider="template", strategy="FILE_COPY")),
    "rollback": ("cluster", RAM17, dict(provider="rollback")),
    "datadir-ram": ("datadir", RAM17, dict(provider="datadir", work=lab.WORK / "ram")),
    "datadir-reflink": ("datadir", dict(where="xfs", version=17), dict(provider="datadir", work=lab.WORK / "xfs", reflink="always")),
    "initdb-ram": ("initdb", None, dict(provider="initdb", work=lab.WORK / "ram")),
    "container": ("container", None, dict(provider="container", image="dbbench-seeded")),
    "snowglob": ("snowglob", None, dict(provider="snowglob")),
    # snowglob with patches/net-thread.patch, built elsewhere: what one proposed change is worth.
    "snowglob-netfix": ("snowglob", dict(bin=os.environ.get("SNOWGLOB_NETFIX_BIN")), dict(provider="snowglob")),
    "snowglob-durable": ("snowglob", dict(durability="replay", where="disk"), dict(provider="snowglob")),
}


class Setup:
    def __init__(self, name, size):
        self.kind, cl, self.opts = PROVIDERS[name]
        self.opts, self.cl, self.snowglob, self.info = dict(self.opts), None, None, {}
        fs = {"disk": "disk", "xfs": "ram"}.get((cl or {}).get("where"), "ram")
        self.opts["fs"] = lab.WORK / fs
        if self.kind in ("cluster", "datadir"):
            self.cl = lab.Cluster(port=5501, **cl).seed(size)
            self.info = self.cl.setup
            self.opts["version"] = cl["version"]
            if self.kind == "cluster":
                self.opts["port"] = 5501
            else:
                self.cl.stop()
                self.opts["seeddir"] = self.cl.dir
        elif self.kind == "initdb":
            self.opts.update(seedsql=lab.seed_sql(size), conf=lab.HERE / "native.conf")
        elif self.kind == "container":
            t = time.time()
            ctx = lab.WORK / "ctx"
            shutil.rmtree(ctx, ignore_errors=True)
            ctx.mkdir()
            conf = (lab.HERE / "native.conf").read_text().replace("'127.0.0.1'", "'*'")
            (ctx / "extra.conf").write_text(conf)
            (ctx / "seed.sql").write_text(lab.seed_sql(size).read_text().replace(";;\n", ";\n"))
            (ctx / "Dockerfile").write_text(
                "FROM postgres:17-alpine\nENV POSTGRES_HOST_AUTH_METHOD=trust PGDATA=/data\nCOPY extra.conf seed.sql /tmp/\n"
                "RUN mkdir /data && chown postgres /data && su postgres -c \"initdb -D /data -A trust --locale=C -E UTF8 && cat /tmp/extra.conf >> /data/postgresql.conf"
                " && echo 'host all all all trust' >> /data/pg_hba.conf && pg_ctl -D /data -w start -o '-c listen_addresses=127.0.0.1'"
                " && psql -h 127.0.0.1 -c 'create database seed' && psql -h 127.0.0.1 -q -d seed -f /tmp/seed.sql && pg_ctl -D /data -w stop\"\n"
                "USER postgres\nENTRYPOINT [\"postgres\", \"-D\", \"/data\"]\nCMD []\n")
            lab.sh("docker", "build", "-q", "-t", "dbbench-seeded", ctx)
            shutil.rmtree(ctx)
            self.info = {"seed_s": time.time() - t}
            self.opts["fs"] = "/var/lib/docker"
        else:
            self.snowglob = lab.Snowglob(**(cl or {})).seed(size)
            self.info = {**self.snowglob.setup, "rss_mib": self.snowglob.rss()}
            self.opts.update(snowglob=self.snowglob.addr, key=self.snowglob.key, parent="seed")

    def close(self):
        if self.cl:
            self.cl.remove()
        if self.snowglob:
            self.snowglob.remove()
        if self.kind == "container":
            subprocess.run("docker ps -aq --filter name=dbbench- | xargs -r docker rm -f", shell=True, capture_output=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("name")
    p.add_argument("--sizes", default="10,100,1000")
    p.add_argument("--providers", default=",".join(p for p in PROVIDERS if p != "snowglob-netfix"))
    p.add_argument("--works", default="light,migration,heavy")
    p.add_argument("--n", default="1,10,50,200")
    p.add_argument("--reps", type=int, default=3)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--limit", type=float, default=60)
    a = p.parse_args()
    lab.mounts()
    (lab.HERE / "results").mkdir(exist_ok=True)
    # Complete runs only end up in results/.
    live = lab.WORK / f"{a.name}.jsonl"
    out = open(live, "a")
    host = lab.machine()

    def put(**k):
        out.write(json.dumps(k) + "\n")
        out.flush()
    put(host=host, args=vars(a))
    for size in a.sizes.split(","):
        for name in a.providers.split(","):
            t = time.time()
            try:
                s = Setup(name, size)
            except Exception as e:
                put(size=size, provider=name, setup_failed=str(e)[:600])
                print(size, name, "SETUP FAILED", str(e)[:300], flush=True)
                continue
            put(size=size, provider=name, setup=s.info)
            first, per = 1, {}
            try:
                for rep in range(a.reps):
                    cells = [(w, int(n)) for w in a.works.split(",") for n in a.n.split(",")]
                    if rep:
                        random.Random(rep).shuffle(cells)
                    for w, n in cells:
                        guess = per.get(w, 0) * n / min(n, a.workers)
                        if guess > a.limit:
                            put(size=size, provider=name, work=w, n=n, rep=rep, skipped=round(guess, 1))
                            continue
                        r = lab.drive(script=w, n=n, workers=a.workers, first=first, **s.opts)
                        first += n
                        per[w] = sum(r["ms"][k]["mean"] for k in r["ms"] if r["ms"][k]) / 1e3
                        put(size=size, provider=name, work=w, n=n, rep=rep, r=r)
            except Exception as e:
                put(size=size, provider=name, run_failed=str(e)[:600])
                print("RUN FAILED", str(e)[:300], flush=True)
            finally:
                s.close()
            print(f"{size:>5} {name:22} {time.time() - t:6.1f} s  setup {s.info}", flush=True)
    out.close()
    with open(lab.HERE / f"results/{a.name}.jsonl", "a") as f:
        f.write(live.read_text())
    live.unlink()


main()
