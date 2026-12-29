"""every importable standard library module can be imported"""
import importlib, sys, warnings
warnings.simplefilter("ignore")
skip = {"antigravity", "this", "idlelib", "turtledemo", "test", "msilib", "msvcrt", "nt", "winreg", "winsound"}
ok, bad = 0, []
for m in sorted(sys.stdlib_module_names):
    if m in skip or m.startswith("_") and m not in ("_thread", "_socket", "_ssl", "_sqlite3", "_ctypes", "_decimal"):
        continue
    try:
        importlib.import_module(m)
        ok += 1
    except Exception as e:
        bad.append(f"{m}: {type(e).__name__}: {e}")
print(ok, "imported")
print(*bad, sep="\n")
