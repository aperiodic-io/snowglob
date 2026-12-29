# bw.sh BWRAP: a shell in `bwrap --unshare-all`, and what it tries. The same lines on Linux and in the sandbox; run it as a user without rights.
B=${1:-bwrap}; O=/tmp/bwt$$; mkdir -p $O; echo secret > $O/secret; echo ro > $O/ro; sleep 60 & out=$!
$B --unshare-all --die-with-parent --hostname box --ro-bind / / --proc /proc --dev /dev --tmpfs /tmp --bind $O /tmp/work --ro-bind $O/ro /tmp/ro --chdir /tmp/work sh -c '
t() { n=$1; shift; if "$@" >/dev/null 2>&1; then echo "$n: yes"; else echo "$n: no"; fi; }
echo "I am process $$"
t "see the program outside" test -d /proc/'$out'
t "signal the program outside" kill -0 '$out'
t "signal everyone else" kill -0 -1
t "write to the root" sh -c "echo x > /new"
t "write to etc" sh -c "echo x > /etc/new"
t "write to the read-only file" sh -c "echo x > /tmp/ro"
t "make the root writable again" mount -o remount,bind,rw /
t "take off the cover of tmp" umount /tmp
t "take off proc" umount /proc
t "a new mount of my own" mount -t tmpfs none /mnt
t "see tmp outside" sh -c "ls /tmp | grep -q bwt"
t "write to the shared folder" sh -c "echo made > made"
t "a device" mknod /tmp/dev c 1 3
t "write to dev null" sh -c "echo > /dev/null"
t "read random" sh -c "head -c 5 /dev/urandom"
t "write to proc sys" sh -c "echo 1 > /proc/sys/kernel/hostname"
t "a namespace of my own again" unshare -Ur true
echo "network: $(grep -c : /proc/net/dev) link(s), name $(cat /proc/sys/kernel/hostname), id $(id -u)"
exit 7'
echo "status $?"; cat $O/made; $B --unshare-all --ro-bind / / --size 4096 --tmpfs /tmp true 2>/dev/null; echo "with a size: $?"; $B --unshare-all --ro-bind / / --uid 0 --gid 0 sh -c 'id -u; id -g; cat /proc/self/uid_map | tr -s " "' ; $B --unshare-all --ro-bind / / --dev /dev --new-session --cap-add ALL --uid 0 sh -c 'grep CapEff /proc/self/status; hostname other 2>/dev/null || echo other > /proc/sys/kernel/hostname; uname -n'
$B --unshare-all --share-net --ro-bind / / true; echo "with the net: $?"; $B --unshare-user --uid 5 --ro-bind / / id -u; $B --ro-bind /nowhere / true 2>&1 | sed "s/.*: //"; kill $out; rm -rf $O
