"""RLIMIT_AS turns a large allocation into MemoryError, in this process and in a child"""
import mmap, resource, subprocess, sys
code = """import resource
resource.setrlimit(resource.RLIMIT_AS, (1 << 28, 1 << 28))
try: bytearray(1 << 30); print("allocated")
except MemoryError: print("MemoryError")
x = bytearray(1 << 20); print("small one is fine", len(x))"""
r = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True); print(r.returncode, r.stdout, end="")
r = subprocess.run([sys.executable, "-c", "print(len(bytearray(1 << 30)))"], preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_AS, (1 << 28, 1 << 28)), capture_output=True, text=True); print(r.returncode, r.stdout, r.stderr.strip().split("\n")[-1])
