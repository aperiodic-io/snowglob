"""Five pyperformance workloads, one loop each, in one interpreter."""
import runpy, sys
sys.path.insert(0, "/bench/pyshim")
sys.stdout.write("start\n"); sys.stdout.flush()
for b in ("nbody", "richards", "spectral_norm", "json_dumps", "hexiom"):
    sys.argv = [b]
    runpy.run_path(f"/bench/pyperformance/bm_{b}.py", run_name="__main__")
sys.stdout.write("done\n"); sys.stdout.flush()
