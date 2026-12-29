/opt/cr/shell $F --no-first-run --user-data-dir=/tmp/p --disable-gpu --remote-debugging-port=9222 'data:text/html,<p>x' >/dev/null 2>&1 &
sleep 2
for p in /proc/[0-9]*; do n=${p#/proc/}; c=$(tr '\0' ' ' < $p/cmdline | grep -o -- '--type=[a-z-]*'); echo "$n ${c:-other} uid=$(sed -n 's/^Uid:\t\([0-9]*\).*/\1/p' $p/status) nspid=$(sed -n 's/^NSpid:\t//p' $p/status|tr '\t' /) seccomp=$(sed -n 's/^Seccomp:\t//p' $p/status) capeff=$(sed -n 's/^CapEff:\t//p' $p/status) user=$(readlink $p/ns/user) net=$(readlink $p/ns/net) pid=$(readlink $p/ns/pid) root=$(readlink $p/root)"; done
kill %1
