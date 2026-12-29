"""tempfile, pathlib, shutil, os, glob, mmap, fcntl, archives, stat, scandir"""
import bz2, fcntl, filecmp, glob, gzip, io, lzma, mmap, os, pathlib, pickle, shutil, stat, tarfile, tempfile, zipfile, zlib
with tempfile.NamedTemporaryFile() as f: f.write(b"x"); f.flush(); print(os.path.getsize(f.name), oct(os.stat(f.name).st_mode)); n = f.name
print(os.path.exists(n))
with tempfile.TemporaryDirectory() as d: open(d + "/f", "w").close(); print(os.listdir(d), oct(os.stat(d).st_mode))
print(os.path.exists(d)); t = tempfile.TemporaryFile(); t.write(b"anon"); t.seek(0); print(t.read(), os.fstat(t.fileno()).st_nlink); s = tempfile.SpooledTemporaryFile(10); s.write(b"y" * 100); s.seek(0); print(len(s.read()))
p = pathlib.Path("d/e/f"); p.mkdir(parents=True); (p / "t.txt").write_text("h\u00e9llo\n", encoding="utf8"); (p / "t.txt").chmod(0o600); os.symlink("t.txt", p / "l"); print((p / "l").resolve().relative_to(os.getcwd()), (p / "l").read_bytes(), (p / "l").is_symlink(), sorted(str(x) for x in pathlib.Path("d").rglob("*")))
shutil.copytree("d", "c", symlinks=True); print(filecmp.dircmp("d", "c").diff_files, stat.filemode(os.stat("c/e/f/t.txt").st_mode), glob.glob("c/**/*.txt", recursive=True)); shutil.move("c", "m"); shutil.rmtree("m"); print(os.path.exists("m"))
for r, ds, fs in os.walk("d"): print(r, ds, sorted(fs))
print(sorted((e.name, e.is_symlink(), e.is_file()) for e in os.scandir(p)))
for f in (lambda: open("missing"), lambda: os.mkdir("d"), lambda: os.rmdir("d"), lambda: open("d"), lambda: os.rename("no", "x"), lambda: os.listdir("d/e/f/t.txt"), lambda: open("x", "wb").read()):
    try: f()
    except (OSError, io.UnsupportedOperation) as e: print(type(e).__name__, e)
with open("mm", "w+b") as f:
    f.truncate(10000); m = mmap.mmap(f.fileno(), 0); m[5000:5005] = b"hello"; m.flush(); f.seek(5000); print(f.read(5), m.find(b"llo"), len(m)); m.close(); fcntl.lockf(f, fcntl.LOCK_EX | fcntl.LOCK_NB); fcntl.flock(f, fcntl.LOCK_SH); print(fcntl.fcntl(f, fcntl.F_GETFD))
data = b"compress me " * 10000
for mod in (gzip, bz2, lzma, zlib): print(mod.__name__, mod.decompress(mod.compress(data)) == data)
with tarfile.open("a.tgz", "w:gz") as t: t.add("d")
with tarfile.open("a.tgz") as t: print(t.getnames()); t.extractall("x1", filter="data"); print(open("x1/d/e/f/l").read())
with zipfile.ZipFile("a.zip", "w", zipfile.ZIP_DEFLATED) as z: z.write("d/e/f/t.txt"); z.writestr("s", data)
z = zipfile.ZipFile("a.zip"); print(z.namelist(), z.testzip(), z.read("s") == data); print(pickle.loads(pickle.dumps({"a": {1, 2}, "b": (None, 1.5)})))
os.utime("mm", ns=(10**18, 10**18 + 5)); print(os.stat("mm").st_mtime_ns, os.stat("mm").st_atime); fd = os.open("sp", os.O_RDWR | os.O_CREAT); os.pwrite(fd, b"end", 100000); print(os.pread(fd, 5, 99999), os.lseek(fd, 0, os.SEEK_END)); os.ftruncate(fd, 3); print(os.fstat(fd).st_size, os.isatty(fd), os.access("sp", os.X_OK)); print(os.path.realpath("d/../d/e/f/l")[-11:], shutil.which("python3"), shutil.disk_usage("/").total > 0)
