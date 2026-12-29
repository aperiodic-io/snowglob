"""asyncio: sleep order, gather, queues, timeouts, streams, unix sockets, subprocesses, executors, signals"""
import asyncio, os, signal, socket, sys, time
async def main():
    order = []
    async def z(d): await asyncio.sleep(d / 20); order.append(d); return d
    print(await asyncio.gather(z(3), z(1), z(2)), order)
    try: await asyncio.wait_for(asyncio.sleep(10), 0.02)
    except TimeoutError: print("timeout")
    try:
        async with asyncio.TaskGroup() as g: g.create_task(asyncio.sleep(10)); g.create_task(fail())
    except* ValueError as e: print(e.exceptions)
    q = asyncio.Queue(2)
    async def prod():
        for i in range(50): await q.put(i)
        await q.put(None)
    t = asyncio.create_task(prod()); s = 0
    while (x := await q.get()) is not None: s += x
    print(s, t.done())
    async def echo(r, w):
        while d := await r.read(65536): w.write(d.upper()); await w.drain()
        w.close()
    srv = await asyncio.start_server(echo, "127.0.0.1", 0); port = srv.sockets[0].getsockname()[1]
    async def client(i):
        r, w = await asyncio.open_connection("127.0.0.1", port); m = b"msg%d " % i * 20000; w.write(m); w.write_eof(); d = await r.read(); w.close(); return d == m.upper()
    print(await asyncio.gather(*(client(i) for i in range(20)))); srv.close()
    u = await asyncio.start_unix_server(echo, "sock"); r, w = await asyncio.open_unix_connection("sock"); w.write(b"unix"); w.write_eof(); print(await r.read()); w.close(); u.close()
    try: await asyncio.open_connection("127.0.0.1", port)
    except ConnectionRefusedError as e: print(type(e).__name__, e.errno)
    p = await asyncio.create_subprocess_exec("cat", stdin=-1, stdout=-1); o, _ = await p.communicate(b"via cat" * 30000); print(len(o), p.returncode)
    ps = [await asyncio.create_subprocess_shell(f"sleep 0.0{i}; exit {i}") for i in range(6)]; print(await asyncio.gather(*(p.wait() for p in ps)))
    p = await asyncio.create_subprocess_exec("sleep", "10"); p.kill(); print(await p.wait())
    loop = asyncio.get_running_loop(); print(type(loop).__name__, await loop.run_in_executor(None, lambda: 6 * 7)); e = asyncio.Event(); loop.add_signal_handler(signal.SIGUSR1, e.set); os.kill(os.getpid(), signal.SIGUSR1); await asyncio.wait_for(e.wait(), 5); print("signal")
    class P(asyncio.DatagramProtocol):
        def __init__(s): s.f = loop.create_future()
        def datagram_received(s, d, a): s.f.set_result(d)
    t1, p1 = await loop.create_datagram_endpoint(P, ("127.0.0.1", 0)); t2, _ = await loop.create_datagram_endpoint(P, remote_addr=t1.get_extra_info("sockname")); t2.sendto(b"datagram"); print(await p1.f); t1.close(); t2.close()
    a, b = socket.socketpair(); a.setblocking(False); b.setblocking(False); r = asyncio.create_task(loop.sock_recv(a, 10)); await asyncio.sleep(0); await loop.sock_sendall(b, b"raw"); print(await r); t = asyncio.create_task(asyncio.sleep(9)); await asyncio.sleep(0); t.cancel()
    try: await t
    except asyncio.CancelledError: print("cancelled")
async def fail(): raise ValueError("in a task")
asyncio.run(main())
