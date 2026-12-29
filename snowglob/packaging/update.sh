#!/usr/bin/env bash
# Another version on the data of this one, and back: what an update does to a server with machines in its store.
#
#   packaging/update.sh OLD NEW [--store files|tree]...      two programs of the same engine; default: both stores
#
# NEW takes the machines over or refuses the directory. Refusing is right as well, if it says what to do and leaves every
# file as it was, so that OLD goes on afterwards. Losing or changing anything that OLD acknowledged is never right.
# Also tried: a server that was killed before the update, and a backup that is put back. IMAGE is honoured.
set -uo pipefail
. "$(dirname "$0")/../scripts/lib.sh"
old=$(realpath "$1") new=$(realpath "$2") stores=()
shift 2
while [ $# -gt 0 ]; do case $1 in --store) stores+=("$2"); shift 2 ;; *) sed -n '2,8p' "$0" | cut -c3-; exit 2 ;; esac; done
[ ${#stores[@]} -gt 0 ] || stores=(files tree)
work=$(mktemp -d) rc=0 pid=''
image=${IMAGE:-python:3.12-alpine}
trap '[ -z "$pid" ] || kill -9 "$pid" 2> /dev/null; rm -rf "$work"' EXIT
"$old" version | sed -n 1p; "$new" version | sed -n 1p
[ "$("$old" version | sed -n 1p)" != "$("$new" version | sed -n 1p)" ] || echo "update: these two count as the same version"

serve() { # program data: returns 1 if it ends instead of serving
    local size=()
    [ "$store" != tree ] || size=(--store-mib 4096)
    "$1" serve --image "$image" --listen 127.0.0.1:0 --data "$2" --store "$store" "${size[@]}" > "$work/log" 2>&1 &
    pid=$!
    url=''
    while [ -z "$url" ]; do
        kill -0 $pid 2> /dev/null || { wait $pid; pid=; return 1; }
        sleep 0.05
        url=$(sed -n 's/^listening on //p' "$work/log")
    done
}
stop() { kill "-${1:-TERM}" "$pid"; wait "$pid" 2> /dev/null; pid=; }
key() { [ -s "$work/$store.key" ] || "$old" keys add try --data "$1" | head -n 1 > "$work/$store.key"; cat "$work/$store.key"; }
in_it() { SNOWGLOB_URL=$url SNOWGLOB_API_KEY=$(cat "$work/$store.key") timeout 60 "$new" exec -s demo "$1" 2>&1; }
say() { printf 'update: %-5s %-58s %s\n' "$store" "$1" "$2"; [ "$2" != FAILED ] || { rc=1; tail -n 15 "$work/log"; }; }
# The machine as it was left: a file, a branch point behind it, and a program that still runs with its memory.
intact() {
    local got
    got=$(in_it 'cat f; curl -s localhost:80 2>/dev/null || python3 -c "import urllib.request as u; print(u.urlopen(\"http://127.0.0.1:8000\").read().decode())"')
    [ "$got" = "$(printf 'kept\nin memory')" ] || { echo "got: $got" >> "$work/log"; return 1; }
}
files() { (cd "$1" && find . -type f ! -name lock ! -name keys.json -print0 | sort -z | xargs -0 sha256sum); }
fill() { # data
    key "$1" > /dev/null
    for _ in $(seq 600); do grep -q "template default is ready\|recovered" "$work/log" && in_it true > /dev/null && break; sleep 0.1; done
    in_it 'echo kept > f; cat > /tmp/s.py <<E
import http.server, secrets
x = b"in memory"
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self): self.send_response(200); self.end_headers(); self.wfile.write(x)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 8000), H).serve_forever()
E
python3 /tmp/s.py > /dev/null 2>&1 &
sleep 0.5; rm /tmp/s.py' > /dev/null
}

for store in "${stores[@]}"; do
    d=$work/$store
    serve "$old" "$d" || { say "the old one starts" FAILED; continue; }
    fill "$d"
    if intact; then say "a machine in the old one" ok; else say "a machine in the old one" FAILED; stop; continue; fi
    for how in TERM KILL; do
        stop $how
        what=killed; [ $how != TERM ] || what=stopped
        cp -a "$d" "$work/backup"
        before=$(files "$d")
        if serve "$new" "$d"; then
            if intact; then say "old one $what: the new one takes it over" ok; else say "old one $what: the new one takes it over" FAILED; fi
            stop
            # What the new one wrote may be unknown to the old one, which then has to say so.
            if serve "$old" "$d"; then if intact; then say "  and the old one again" ok; else say "  and the old one again" FAILED; fi; stop; else
                say "  the old one refuses what the new one left" ok; tail -n 1 "$work/log"; fi
        else
            if [ "$(files "$d")" = "$before" ]; then say "old one $what: the new one refuses, and changes nothing" ok; else say "old one $what: the new one refuses, and changes nothing" FAILED; fi
            tail -n 1 "$work/log" | cut -c1-300
            if serve "$old" "$d" && intact; then say "  the old one goes on" ok; else say "  the old one goes on" FAILED; fi
            [ -z "$pid" ] || stop
        fi
        rm -rf "$d"
        mv "$work/backup" "$d"
        if serve "$old" "$d" && intact; then say "  the backup, put back" ok; else say "  the backup, put back" FAILED; fi
    done
    [ -z "$pid" ] || stop
done
[ $rc = 0 ] && echo "update: ok" || echo "update: FAILED"
exit $rc
