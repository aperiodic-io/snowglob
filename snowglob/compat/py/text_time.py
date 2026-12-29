"""re, datetime, zoneinfo-free time, locale, hashlib, random with a seed, collections, unicode, struct"""
import base64, calendar, collections, csv, datetime as dt, difflib, hashlib, hmac, io, itertools, locale, random, re, secrets, string, textwrap, time, unicodedata, uuid
print(re.sub(r"(?P<a>\w+) (\w+)", r"\2 \g<a>", "hello world foo bar"), re.findall(r"\d+(?:\.\d+)?", "1 2.5 x3"), re.match(r"(a+)+b", "a" * 18), re.split(r"[,;]\s*", "a, b;c"))
d = dt.datetime(2024, 2, 29, 12, 30, tzinfo=dt.timezone.utc); print(d.isoformat(), d.timestamp(), d + dt.timedelta(days=366), d.strftime("%A %d %B %Y %j %U %y"), dt.datetime.fromisoformat("2024-01-01T00:00:00+05:30").astimezone(dt.timezone.utc), dt.datetime.strptime("3 Mar 2021", "%d %b %Y"), dt.date(2024, 12, 30).isocalendar())
print(time.gmtime(0)[:6], time.strftime("%Y-%m-%d", time.gmtime(86400 * 365)), calendar.monthrange(2023, 2), time.tzname, time.mktime((2020, 1, 1, 0, 0, 0, 0, 0, 0)), abs(time.time() - dt.datetime.now().timestamp()) < 5)
for h in ("md5", "sha1", "sha256", "sha512", "sha3_256", "blake2b"): print(h, hashlib.new(h, b"abc").hexdigest()[:32])
print(hmac.new(b"k", b"m", "sha256").hexdigest()[:32], hashlib.pbkdf2_hmac("sha256", b"p", b"s", 1000).hex()[:32], base64.b64encode(bytes(range(20))), uuid.uuid5(uuid.NAMESPACE_DNS, "example.org"), len(secrets.token_hex(8)))
random.seed(42); print(random.random(), random.randint(1, 100), random.sample(range(100), 5), random.gauss(0, 1), random.choices("abc", k=5)); r = list(range(10)); random.shuffle(r); print(r)
print(collections.Counter("mississippi").most_common(2), list(itertools.permutations("abc", 2))[:3], textwrap.fill("the quick brown fox jumps over the lazy dog", 20), string.Template("$a b").substitute(a=1), list(difflib.unified_diff(["a"], ["b"], lineterm=""))[2:])
print(unicodedata.normalize("NFD", "\u00e9").encode(), unicodedata.name("\u20ac"), "\u00df".upper(), "\u0130".lower().encode(), "caf\u00e9".encode("latin-1"), locale.setlocale(locale.LC_ALL, "C.UTF-8"), ascii("\U0001f600"))
w = io.StringIO(); csv.writer(w).writerows([[1, "a,b", 'q"q'], ["", None, 2.5]]); print(repr(w.getvalue()), list(csv.reader(io.StringIO(w.getvalue()))))
print(hash((1, 2.5)), hash("x") == hash("x"), sorted({3, 1, 2}), b"\xff\xfe".decode("utf-8", "replace") == "\ufffd\ufffd", "%05.2f|%-6s|%x" % (3.14159, "ab", 255))
