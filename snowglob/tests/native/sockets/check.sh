#!/bin/sh
# check.sh [PK]: sockets against what Linux said: the scenes of sock.c, every option of opts.c, the recorded sequences (seq.c) ports in two networks and of two users (ports.c), C libraries on netlink (names.c), IPv4 on an IPv6 socket (dual.c), groups of receivers (groups.c), and what full queues cost and do (flood.c, press.c).
# `check.sh record` runs them natively and writes what Linux says (needs root for networks of its own). WORK: where programs and results go. Called by ../test.sh, part `sockets`.
[ -e "$1" ] && set -- "$(readlink -f "$1")"; cd "$(dirname "$0")"; W=${WORK:-/tmp/snowglob-sockets}; R=${ROOT:-$W/root}; mkdir -p "$R/bin" "$R/in" "$R/tmp" "$R/proc" "$R/dev"
for f in sock opts seq speed ports flood keep press names dual groups; do [ "$R/bin/$f" -nt $f.c ] || gcc -O2 -static -w $f.c -o "$R/bin/$f" -lpthread || exit 1; done; [ "$W/nsrun" -nt nsrun.c ] || gcc -O2 -static -w nsrun.c -o "$W/nsrun" || exit 1
cp seqs "$R/in/seqs"; MUSL=$(command -v musl-gcc) && { [ "$R/bin/names-musl" -nt names.c ] || musl-gcc -O2 -static -w -idirafter /usr/include -idirafter /usr/include/$(uname -m)-linux-gnu names.c -o "$R/bin/names-musl" || exit 1; }
if [ "$1" = record ]; then N="$W/nsrun $R"; $N /bin/sock > sock.want; $N /bin/opts | grep -vE ': E(92|95) 0=E(92|95) 1=E(92|95) ' > opts.want; $N /bin/seq /in/seqs > seqs.want; $N /bin/ports > ports.want; $N /bin/names > names.want; ./groups.sh chroot "$R" /bin/groups > groups.want; exit; fi
P=$(readlink -f "${1:-../../../target/release/pk}"); bad=0
# name, what Linux said, CPUs, command
same() { n=$1; w=$2; c=$3; shift 3; "$P" run "$R" $c -- "$@" 2>/dev/null > "$W/$n.got"; if diff "$w" "$W/$n.got" > "$W/$n.diff"; then echo "ok      $n, $(wc -l < "$w") lines as on Linux"; else echo "DIFFER  $n (<: Linux, >: snowglob): $W/$n.diff, $(grep -c '^[<>]' "$W/$n.diff") lines"; bad=1; fi; }
same scenes sock.want ${CPUS:-2} /bin/sock
same ports ports.want ${CPUS:-2} /bin/ports
same names names.want ${CPUS:-2} /bin/names
[ -n "$MUSL" ] && same names-musl names.want ${CPUS:-2} /bin/names-musl; [ -n "$MUSL" ] || echo "skip    names-musl: no musl-gcc (musl-tools)"
o=$("$P" run "$R" ${CPUS:-2} -- /bin/dual 2>/dev/null); [ "$(echo "$o" | grep -c '^ok  ')" = 14 ] && echo "ok      UDP on [::] serves IPv4 too, 14 cases" || { echo "DIFFER  UDP on [::]: $(echo "$o" | grep FAIL | head -3 | tr '\n' ';')"; bad=1; }
same groups groups.want ${CPUS:-2} /bin/groups
o=$("$P" run "$R" ${CPUS:-2} -- /bin/groups 6 2>/dev/null | tr '\n' ';'); [ "$o" = "join an IPv4 group: 0;  it: 'l' from ::ffff:10.0.2.15;send to it: 1;  it: 'm' from ::ffff:10.0.2.15;" ] && echo "ok      IPv4 groups on an IPv6 socket" || { echo "DIFFER  IPv4 groups on an IPv6 socket: $o"; bad=1; }
# With five times the usual patience: 3 ms was too little for "at once" on a slow host. Any difference counts: a wake-up lost now and then is one.
PK_SECS=200 same sequences seqs.want 1 /bin/seq /in/seqs 5; [ -s "$W/sequences.diff" ] && head -30 "$W/sequences.diff"
# opts.known: what we refuse or answer differently on purpose.
"$P" run "$R" 1 -- /bin/opts 2>/dev/null > "$W/opts.got"; python3 -I opts.py opts.want "$W/opts.got" > "$W/opts.diff"
diff opts.known "$W/opts.diff" > "$W/opts.new" && echo "ok      options, $(wc -l < opts.want) lines as on Linux but for opts.known" || { echo "DIFFER  options: $W/opts.new, $(grep -c '^[<>]' "$W/opts.new") kinds"; bad=1; }
# What queues hold is our own memory: it counts against the machine's, and nobody else in the machine stops because of it (held in pk, press.c).
for a in "64 /bin/flood 4" "64 /bin/flood 4 pipes" "64 /bin/flood 4 groups" "256 /bin/flood 4"; do set -- $a; o=$("$P" held "$R" $a 2>/dev/null | tail -1); case "$o" in "ok held"*) echo "ok      $*:${o#ok held:}";; *) echo "DIFFER  $*: $o"; bad=1;; esac; done
o=$(PK_MB=64 PK_SECS=50 "$P" run "$R" ${CPUS:-2} -- /bin/press 2>/dev/null); case "$o" in *"ok all went on"*) echo "ok      others go on beside full queues";; *) echo "DIFFER  beside full queues: $(echo "$o" | grep FAIL | head -3 | tr '\n' ';')"; bad=1;; esac
exit $bad
