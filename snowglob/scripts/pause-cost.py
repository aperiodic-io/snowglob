#!/usr/bin/env python3
"""What the second witness of the log costs: scripts/pause-cost.py ROUNDS NAME=DIR...

DIR holds `snowglob` and `examples/fakeserve` of one build. The programs take turns in each round. One client sends a command that is stored, waits, and sends the
next: without a pause, and with pauses around the 500 ms after which the end of the log is noted, where the two can meet. At the end the answers are checked."""
import http.client, json, os, re, shutil, signal, socket, subprocess, sys, tempfile, time

rounds, builds = int(sys.argv[1]), [a.split('=', 1) for a in sys.argv[2:]]
PAUSES = [(0, 400), (.1, 40), (.5, 20), (.52, 20), (.55, 20), (1, 8)]
took = {}
for r in range(rounds):
    for name, d in builds:
        data = tempfile.mkdtemp(prefix='snowglob-pause-')
        try:
            o = subprocess.run([f'{d}/snowglob', 'keys', 'add', 'test', '--data', data], capture_output=True, text=True)
            key = re.search(r'(?:sg|mote)_[\w-]+', o.stdout + o.stderr).group()
            with socket.socket() as s:
                s.bind(('127.0.0.1', 0)); port = s.getsockname()[1]
            p = subprocess.Popen([f'{d}/examples/fakeserve', data, str(port), 'delta'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            c = None
            while not c:
                try:
                    c = http.client.HTTPConnection('127.0.0.1', port); c.request('GET', '/healthz'); c.getresponse().read()
                except OSError:
                    c = None; time.sleep(.01)

            def do(cmd):
                c.request('POST', '/v1/sessions/a/exec', json.dumps({'command': cmd, 'create_if_missing': True}), {'Authorization': 'Bearer ' + key})
                a = c.getresponse(); b = json.loads(a.read())
                assert a.status == 200 and b['result']['exit_code'] == 0, b
                return b['result']['output']

            n = 0
            do('append /work/f start,')
            for pause, times in PAUSES:
                for _ in range(times):
                    time.sleep(pause)
                    t = time.perf_counter()
                    do(f'append /work/f {n},')
                    took.setdefault((pause, name), []).append((time.perf_counter() - t) * 1e3)
                    n += 1
            assert do('cat /work/f') == 'start,' + ''.join(f'{i},' for i in range(n)), 'an answer is wrong'
            p.send_signal(signal.SIGKILL); p.wait()
        finally:
            shutil.rmtree(data)
print(f'{rounds} rounds, milliseconds for one stored command, load {os.getloadavg()[0]:.1f}')
for (pause, name), l in sorted(took.items()):
    l.sort()
    print(f'pause {pause:4} s  {name:8} p50 {l[len(l) // 2]:7.2f}  p99 {l[min(len(l) - 1, len(l) * 99 // 100)]:7.2f}  n {len(l)}')
