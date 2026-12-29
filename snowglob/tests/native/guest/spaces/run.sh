#!/bin/sh
# Namespaces, mounts and chroot in the sandbox against the Linux it runs on: the same programs must print the same lines.
# usage, as root: run.sh PK DIR BWRAP [CHROMIUM]   PK: the program; DIR: an empty folder for a root and results; BWRAP: a bwrap binary (0.9.0);
# ROOT=FOLDER: use this root, not DIR/root; the test programs and some of the host's are copied into it. No docker is needed.
# CHROMIUM: a root made by arch/chromium/native/root.sh. Needs gcc, python3 and util-linux on the host. SEEDS=6000 random sequences of mounts.
set -e
PK=$(realpath "$1"); D=$2; B=$(realpath "$3"); C=$4; here=$(cd "$(dirname "$0")" && pwd); mkdir -p "$D"; D=$(realpath "$D"); R=${ROOT:-$D/root}; N=${SEEDS:-6000}
mkdir -p "$R/bin" "$R/etc" "$R/tmp" "$R/proc" "$R/dev" "$R/sys" "$R/mnt" "$R/lib64" "$R/usr" "$R/run"; chmod 1777 "$R/tmp"
for p in walls mfuzz nsmt paths pile opened seals socks early links; do gcc -O1 -static -pthread -w -o "$R/bin/$p" "$here/$p.c"; done
cp "$B" "$R/bin/bwrap"; cp "$here/bw.sh" "$R/bw.sh"
for p in dash cat ls grep sed tr wc head sleep mkdir rm rmdir mknod mount umount unshare id touch true uname hostname test readlink; do cp -L "/usr/bin/$p" "$R/bin/"; done; mv "$R/bin/dash" "$R/bin/sh"
for l in $(ldd "$R"/bin/* 2>/dev/null | grep -oE '/[^ :]+' | grep -v "^$R" | sort -u); do mkdir -p "$R$(dirname "$l")"; cp -L "$l" "$R$l"; done
echo 'root:x:0:0:root:/root:/bin/sh' > "$R/etc/passwd"; echo 'root:x:0:' > "$R/etc/group"
bad=0; said() { if [ "$1" = 0 ]; then echo "pass  $2"; else echo "FAIL  $2"; bad=1; fi; }
pk() { cpus=$1; shift; PK_SECS=${T:-60} timeout 200 "$PK" run "$R" "$cpus" -- "$@" 2>"$D/err" | grep -v "^exit \|stops=\|^memory\|^calls:"; }
same() { diff "$D/linux" "$D/here" > "$D/diff"; c=$?; [ -s "$D/linux" ] || c=1; said $c "$1: $(wc -l < "$D/linux") lines as on Linux"; [ $c = 0 ] || head -20 "$D/diff"; }
set +e
for n in 1 4; do for who in "" root; do
  rm -rf /tmp/walls; "$R/bin/walls" $who > "$D/linux" 2>&1; rm -rf /tmp/walls; pk $n /bin/walls $who > "$D/here"; same "walls, ${who:-user}, $n CPUs"; done
  t=/tmp/bwx; rm -rf $t; mkdir -p $t; cp "$R/bin/bwrap" "$here/bw.sh" $t/; chmod -R 755 $t
  setpriv --reuid 1000 --regid 1000 --clear-groups env -i PATH="$PATH" sh $t/bw.sh $t/bwrap 2>&1 | sed "s/^$(uname -n)\$/host/" > "$D/linux"; rm -rf $t; PK_UID=1000 pk $n /bin/sh /bw.sh 2>&1 | sed 's/^pk$/host/' > "$D/here"
  # A size for a tmpfs is refused here.
  [ "$(grep "with a size" "$D/here")" = "with a size: 1" ]; said $? "bwrap --size fails, $n CPUs"; sed -i '/with a size/d' "$D/linux" "$D/here"; same "bwrap --unshare-all, $n CPUs"
  T=200 pk $n /bin/mfuzz 1 "$N" 40 > "$D/here"; "$R/bin/mfuzz" 1 "$N" 40 > "$D/linux"; rmdir /tmp/mf
  # This host's kernel says EACCES at a covered folder of a namespace that is gone. A sequence may differ if that is the first difference.
  d=0; w=0; for s in $(diff "$D/linux" "$D/here" | sed -n 's/^< \([0-9]*\) .*/\1/p'); do d=$((d + 1)); "$R/bin/mfuzz" "$s" 1 40 2 > "$D/a"; pk 1 /bin/mfuzz "$s" 1 40 2 > "$D/b"; diff "$D/a" "$D/b" | grep -m1 "^<" | grep -q 'EACCES\|!13' || { w=$((w + 1)); echo "      seed $s"; }; done
  [ $w = 0 ] && [ "$(wc -l < "$D/here")" = "$N" ]; said $? "$N random sequences of 40 mounts, moves and pivots, $n CPUs: $d differ, $w without the host's EACCES"
  o=$(pk $n /bin/nsmt 6 2000); echo "$o" | grep -q "^ok"; said $? "$o, $n CPUs"
done
o=$(PK_SECS=60 "$PK" run "$R" 2 -- /bin/pile 2>&1); w=$(echo "$o" | sed -n 's/^longest under the lock, ms: [0-9]*=\([0-9]*\).*/\1/p'); echo "$o" | grep -q "^1020 mounts" && [ "${w:-99}" -lt 50 ]; said $? "1020 mounts on one place (with /, /proc, /dev and /dev/shm 1,024): nobody waits longer than 50 ms ($w)"
for n in 1 4; do "$R/bin/opened" 20000 > "$D/linux"; pk $n /bin/opened 20000 > "$D/here"; same "an open file after a new id map, a filter, a mount, $n CPUs"; done
# Needs a pk built with --features hostile, as tests/native/test.sh has it.
PK_UNASKED=1 pk 4 /bin/opened 2000 > "$D/here"; grep -q "beside one that opens: [1-9]" "$D/here"; said $? "control, filters are not asked: $(tail -1 "$D/here")"
gcc -O1 -static -pthread -w -o "$R/bin/sc" "$here/seccomp.c"; "$R/bin/sc" > "$D/linux.sc" 2>/dev/null
for n in 1 4; do cp "$D/linux.sc" "$D/linux"; pk $n /bin/sc > "$D/here"; same "filters, $n CPUs"; o=$(pk $n /bin/sc race 200); echo "$o" | grep -q "^ok"; said $? "filters set while others call, $n CPUs: $o"; done
cp "$R/bin/socks" /tmp/socks_x; chmod 755 /tmp/socks_x; user="setpriv --reuid 1000 --regid 1000 --clear-groups"
for n in 1 4; do
  "$R/bin/seals" > "$D/linux"; pk $n /bin/seals > "$D/here"; same "seals, MADV_DONTFORK, CLONE_FILES, $n CPUs"
  $user /tmp/socks_x > "$D/linux"; PK_UID=1000 pk $n /bin/socks > "$D/here"; same "what goes beside a message, $n CPUs"
done
$user /tmp/socks_x table > "$D/linux"; PK_UID=1000 pk 1 /bin/socks table > "$D/here"; python3 -I "$here/table.py" "$D/linux" "$D/here" > "$D/table"; said $? "socket options of an ordinary user: $(tail -1 "$D/table")"
/tmp/socks_x table > "$D/linux"; pk 1 /bin/socks table > "$D/here"; o=$(python3 -I "$here/table.py" "$D/linux" "$D/here"); said $? "socket options of root: $(echo "$o" | tail -1)"; rm /tmp/socks_x
"$R/bin/links" > "$D/linux.e"; for n in 1 4; do cp "$D/linux.e" "$D/linux"; pk $n /bin/links > "$D/here"; same "the devices of a new network namespace, $n CPUs"; done
"$R/bin/early" > "$D/linux.e"; for n in 1 4; do cp "$D/linux.e" "$D/linux"; pk $n /bin/early > "$D/here"; same "a signal and data at once, $n CPUs"; done
# A run may take its time while it does something (PK_LONG): one of the four took 17 s on two CPUs with nothing beside it, 21 s and more on CI's,
# and was taken for a hang. The last two are the controls: from the 2000th time on
# no parent is woken when its child ends; and a guest that computes for ever has to be ended and to fail.
snaps() { PK_SECS=${T:-30} PK_LONG=600 PK_GUEST="${G:-/bin/nsmt 6 3000}" timeout 1200 "$PK" snap "$R" 4 60 100 2>&1; }
good() { [ "$(echo "$o" | grep -c "exit Some(0): ok")" -ge 4 ] && ! echo "$o" | grep -q "WRONG\|false\|panicked"; }
for l in 0 100; do
  s=$(date +%s); o=$(PK_LAG=$l snaps); x="exit $? after $(($(date +%s) - s)) s"; good; r=$?
  # Whoever reads "0 runs" wants to know whether it hung, ended or was slow.
  [ $r = 0 ] && x= || x="; $x: $(echo "$o" | tail -12 | tr '\n' '|' | tr -s ' ' | cut -c1-1500)"
  said $r "snapshots of programs in namespaces, lag $l: $(echo "$o" | grep -c 'ok namespaces') runs to the end$x"
done
o=$(PK_LOSTCHILD=2000 snaps); ! good && echo "$o" | grep -q "exit None\|still running"; said $? "control, a parent is not woken for its child's end: $(echo "$o" | grep -c 'ok namespaces') runs to the end"
printf 'while :; do :; done\n' > "$R/spin.sh"; o=$(T=5 G="/bin/sh /spin.sh" snaps); ! good && echo "$o" | grep -q "^still running after .*none for 5 s"; said $? "control, copies of a program that never ends: $(echo "$o" | grep "^still" | cut -c1-80)"
if [ -n "$C" ]; then
  k=0; for i in $(seq 20); do PK_UID=1000 PK_SECS=60 timeout 70 "$PK" run "$C" 4 -- /bin/sh -c "exec /opt/cr/shell --no-first-run --user-data-dir=/tmp/p --disable-gpu --dump-dom 'data:text/html,<p id=a>x</p><script>a.textContent=6*7</script>' 2>/dev/null" 2>/dev/null | grep -q '<p id="a">42' && k=$((k + 1)); done
  [ $k = 20 ]; said $? "Chromium with its own sandbox: $k of 20 pages"
  mkdir -p "$D/cr"; cp -a "$C/." "$D/cr/"; cp -a "$R/bin/." "$D/cr/bin/"; cp -an "$R/lib" "$R/lib64" "$R/usr" "$D/cr/" 2>/dev/null; cp "$here/look.sh" "$D/cr/"; chmod 1777 "$D/cr/tmp"
  for f in "" --no-sandbox; do u=1000; [ -n "$f" ] && u=0; echo "${f:-own sandbox}:"; PK_UID=$u PK_SECS=30 timeout 40 "$PK" run "$D/cr" 4 -- /bin/sh -c "F=$f sh /look.sh" 2>/dev/null | grep "type="; done
fi
[ $bad = 0 ] && echo "ALL AS EXPECTED" || { echo "SOMETHING FAILED"; exit 1; }
