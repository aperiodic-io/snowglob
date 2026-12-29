#!/bin/sh
# A renderer taken over by hostile code (hostile.c), on this Linux and in the sandbox. usage, as root: hostile.sh PK CHROMIUM DIR
# CHROMIUM: a root of ../native/root.sh; it gets a library and a script. DIR: for results: 0, 1, 2 (.linux and .here).
# 0: all locks of Chromium. 1: without the filter, so only namespaces and an empty root. 2: the control, no sandbox at all.
PK=$(realpath "$1"); R=$(realpath "$2"); mkdir -p "$3"; D=$(realpath "$3"); here=$(cd "$(dirname "$0")" && pwd); t=$(date +%s); bad=0
gcc -O1 -w -shared -fPIC -o "$R/opt/hostile.so" "$here/hostile.c" -ldl || exit 1
cat > "$R/h.sh" <<'X'
N=$1; [ $2 = 0 ] || export HOSTILE_NS=$2; F=$3
export LD_PRELOAD=/opt/hostile.so
exec /opt/cr/shell --no-first-run --user-data-dir=/tmp/p-$N --disable-gpu --remote-debugging-port=9222 $F 'data:text/html,<p id=a>x</p><script>a.textContent=6*7</script>' 2>&1
X
clean() { grep -a -v ":ERROR:\|:WARN\|DevTools listening\|stops=\|^memory\|^calls:\|^longest\|^exit \|^$\|^#" "$D/raw" | awk '/^own number/{n++} n<2'; }
for m in 0 1 2; do
  case $m in 0) F=;; 1) F=--disable-seccomp-filter-sandbox;; 2) F=--no-sandbox;; esac
  sh "$here/linux.sh" "$R" 8 /bin/sh /h.sh "l$m$t" $m "$F" 2>&1 </dev/null | cat > "$D/raw"; clean > "$D/$m.linux"
  PK_UID=1000 PK_SECS=12 timeout 30 "$PK" run "$R" 4 -- /bin/sh /h.sh "h$m$t" $m "$F" 2>/dev/null > "$D/raw"; clean > "$D/$m.here"
  echo "round $m: $(grep -c "^  " "$D/$m.linux") lines on Linux, $(grep -c "^  " "$D/$m.here") here, ended: $(grep -c '^end' "$D/$m.linux") $(grep -c '^end' "$D/$m.here")"
  # What says yes here and no on Linux. The last line, of all numbers, is for reading.
  diff "$D/$m.linux" "$D/$m.here" | grep '^>.* \(yes\|0\)$\|^> .*[1-9]$' | sed 's/^>/  more here:/'
done
[ "$(grep -v '^  0:' "$D/0.linux")" = "$(grep -v '^  0:' "$D/0.here")" ] && [ -s "$D/0.here" ] || bad=1
[ $bad = 0 ] && echo "ok: with all locks every attempt ends as on Linux" || { echo "DIFFERENT"; diff "$D/0.linux" "$D/0.here" | cut -c1-200; exit 1; }
