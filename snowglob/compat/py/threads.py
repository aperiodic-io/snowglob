"""threading, queue, thread pools, locks with timeouts, signals in the main thread"""
import concurrent.futures as cf, os, queue, signal, threading as th, time
n = 0; L = th.Lock()
def add():
    global n
    for _ in range(5000):
        with L: n += 1
ts = [th.Thread(target=add) for _ in range(8)]; [t.start() for t in ts]; [t.join() for t in ts]; print(n)
q, out = queue.Queue(5), queue.Queue()
def work():
    while (x := q.get()) is not None: out.put(x * x)
ts = [th.Thread(target=work) for _ in range(4)]; [t.start() for t in ts]; [q.put(i) for i in range(200)]; [q.put(None) for _ in ts]; [t.join() for t in ts]; print(sum(out.get() for _ in range(200)))
e = th.Event(); t0 = time.monotonic(); print(e.wait(0.05), time.monotonic() - t0 >= 0.05); L.acquire(); print(L.acquire(timeout=0.05), L.acquire(False)); L.release()
b = th.Barrier(3); r = []; ts = [th.Thread(target=lambda: r.append(b.wait())) for _ in range(3)]; [t.start() for t in ts]; [t.join() for t in ts]; print(sorted(r))
c = th.Condition(); turn = 0
def player(me):
    global turn
    for _ in range(100):
        with c: c.wait_for(lambda: turn % 2 == me); turn += 1; c.notify_all()
ts = [th.Thread(target=player, args=(i,)) for i in (0, 1)]; [t.start() for t in ts]; [t.join() for t in ts]; print(turn)
with cf.ThreadPoolExecutor(8) as ex: print(sum(ex.map(lambda x: x + 1, range(100))), [f.result() for f in [ex.submit(pow, 2, k) for k in range(5)]]); f = ex.submit(lambda: 1 / 0); print(repr(f.exception()))
loc = th.local(); loc.x = 1; seen = []; t = th.Thread(target=lambda: seen.append(hasattr(loc, "x"))); t.start(); t.join(); print(seen, th.get_native_id() == os.getpid())
got = []; signal.signal(signal.SIGUSR1, lambda s, f: got.append(th.current_thread() is th.main_thread())); t = th.Thread(target=lambda: os.kill(os.getpid(), signal.SIGUSR1)); t.start(); t.join()
while not got: time.sleep(0.001)
print(got); signal.setitimer(signal.ITIMER_REAL, 0.02); signal.signal(signal.SIGALRM, lambda *a: got.append("alarm")); time.sleep(0.2); print(got)
tm = th.Timer(0.02, lambda: got.append("timer")); tm.start(); tm.join(); print(got[-1])
