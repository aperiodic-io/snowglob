# HTTP/3 from Caddy to a client in Python, both in the same root, over loopback; the certificate is made on the spot, so it is not checked. Needs /q/caddy and /q/libs (pip install --target aioquic): real.sh makes them. V4=1: the server only on 127.0.0.1.
import asyncio, os, ssl, subprocess, sys, time, hashlib
sys.path.insert(0, "/q/libs")
from aioquic.asyncio.client import connect
from aioquic.asyncio.protocol import QuicConnectionProtocol
from aioquic.h3.connection import H3_ALPN, H3Connection
from aioquic.h3.events import DataReceived
from aioquic.quic.configuration import QuicConfiguration
os.makedirs("/tmp/www", exist_ok=True); data = bytes(range(256)) * 4096; open("/tmp/www/f", "wb").write(data)
open("/tmp/Caddyfile", "w").write("{\n admin off\n auto_https disable_redirects\n skip_install_trust\n" + (" default_bind 127.0.0.1\n" if "V4" in os.environ else "") + "}\nhttps://localhost:8443 {\n tls internal\n root * /tmp/www\n file_server\n}\n")
p = subprocess.Popen(["/q/caddy", "run", "--config", "/tmp/Caddyfile"], stdout=open("/tmp/log", "w"), stderr=subprocess.STDOUT); time.sleep(4)
class C(QuicConnectionProtocol):
    def quic_event_received(self, e):
        for x in (self.h.handle_event(e) if hasattr(self, "h") else []):
            if isinstance(x, DataReceived): self.b += x.data; self.ends |= x.stream_ended; self.ends and self.f.set_result(1)
async def main():
    t = time.monotonic()
    async with connect("127.0.0.1", 8443, configuration=QuicConfiguration(is_client=True, alpn_protocols=H3_ALPN, server_name="localhost", verify_mode=ssl.CERT_NONE), create_protocol=C) as c:
        c.h = H3Connection(c._quic); c.b = b""; c.ends = False; c.f = asyncio.get_running_loop().create_future(); s = c._quic.get_next_available_stream_id()
        c.h.send_headers(s, [(b":method", b"GET"), (b":scheme", b"https"), (b":authority", b"localhost:8443"), (b":path", b"/f")], end_stream=True); c.transmit()
        try: await asyncio.wait_for(c.f, 12)
        except asyncio.TimeoutError: print("gave up after 12 s with", len(c.b), "of", len(data), "bytes"); return
        print("whole file" if c.b == data else "damaged", round(time.monotonic() - t, 1), "s", file=sys.stderr); print("ok")
try: asyncio.run(asyncio.wait_for(main(), 16))
except BaseException as e: print(type(e).__name__, e)
p.terminate(); p.wait(); print(open("/tmp/log").read()[-1500:] if "-v" in sys.argv else "")
