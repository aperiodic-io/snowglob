"""multiprocessing with all three start methods: queues, shared values, locks, pools, shared memory"""
import multiprocessing as mp, os
def sq(x): return x * x
def child(q, v, lock):
    for _ in range(200):
        with lock: v.value += 1
    q.put(os.getppid())
for method in ("fork", "spawn", "forkserver") if __name__ == "__main__" else ():
    ctx = mp.get_context(method); q2, v, lk = ctx.Queue(), ctx.Value("i", 0, lock=False), ctx.Lock(); ps = [ctx.Process(target=child, args=(q2, v, lk)) for _ in range(3)]; [p.start() for p in ps]; k = [q2.get() for _ in ps]; [p.join() for p in ps]; print(method, v.value, [p.exitcode for p in ps])
    with ctx.Pool(3) as p: print(p.map(sq, range(10)))
if __name__ == "__main__":
    from multiprocessing import shared_memory
    s = shared_memory.SharedMemory(create=True, size=1000); s.buf[:5] = b"hello"; s2 = shared_memory.SharedMemory(s.name); print(bytes(s2.buf[:5])); s2.close(); s.close(); s.unlink()
