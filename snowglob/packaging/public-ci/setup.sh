#!/bin/sh
# setup.sh: makes GitHub's ubuntu-latest the host the tests compare with. Our machine answers as a Linux with the kernel's own
# defaults, and the tests of crystal compare it with the same program run by the host (CONTRIBUTING.md: Linux is the reference, in a
# setup that is otherwise the same). Ubuntu sets five things otherwise, each seen on ubuntu-latest (26.04, Linux 7.0) on
# 29 December 2026; each line says which test it decides. Prints what it found and what it set. Needs sudo.
set -e
show() { echo "host: $1 was $2"; }
# Only said: the tests take care of these themselves. What a step inherits (abi.rs resets both for the program it compares with),
# and /dev/shm, which host.rs replaces by a tmpfs of its own where it is nodev.
t=/sys/kernel/mm/transparent_hugepage
echo "host: huge pages $(cat $t/enabled), for shmem $(cat $t/shmem_enabled); by size: $(for d in "$t"/hugepages-*; do printf '%s %s; ' "${d##*-}" "$(grep -o '\[[a-z_]*\]' "$d/shmem_enabled" 2>/dev/null)"; done)"
echo "host: a step starts with oom_score_adj $(cat /proc/self/oom_score_adj), $(grep SigIgn /proc/self/status); /dev/shm $(findmnt -no OPTIONS /dev/shm)"
# at_the_limit_of_mappings and a_move_near_the_limit_of_mappings (abi.rs): the limit a process meets, Linux's 65530; Ubuntu 1048576.
show vm.max_map_count "$(sysctl -n vm.max_map_count)"
sudo sysctl -q -w vm.max_map_count=65530
# caps (abi.rs): what PR_GET_DUMPABLE says after a change of ids, 0 as Linux's default; Ubuntu 2, for its crash reporter.
show fs.suid_dumpable "$(sysctl -n fs.suid_dumpable)"
sudo sysctl -q -w fs.suid_dumpable=0
# the_host_is_checked (server_walls.rs) starts the program as root without any capability, as an ordinary user is. Without
# CAP_DAC_READ_SEARCH root can't go through a home directory of mode 750, Ubuntu's since 21.04, to the checkout in it.
show "mode of $HOME" "$(stat -c %a "$HOME")"
sudo chmod o+x "$HOME"
# "walls, user/root" (tests/native, part spaces) compares our machine with Linux in a new user namespace, where the process has all
# capabilities. Ubuntu's AppArmor takes them away from an unconfined program there (since 23.10); Linux's own default leaves them.
a=/proc/sys/kernel/apparmor_restrict_unprivileged_userns
if [ -e $a ]; then show kernel.apparmor_restrict_unprivileged_userns "$(cat $a)"; sudo sysctl -q -w kernel.apparmor_restrict_unprivileged_userns=0; fi
# "walls, user/root" (spaces) binds /dev/null and remounts it with nodev, nosuid and relatime: Linux refuses that (EPERM) where the
# host's /dev is noexec or has another way of keeping times, flags a new namespace may not change. ubuntu-latest comes both ways
# (noexec,relatime; and a tmpfs without relatime, so strictatime); the kernel's own devtmpfs is exec,relatime. Our machine's /dev is
# exec,noatime, and it takes relatime as noatime: no atime moves in it.
show "/dev" "$(findmnt -no OPTIONS /dev)"
case ,$(findmnt -no OPTIONS /dev), in *,noexec,*|*,noatime,*) d=1;; *,relatime,*) d=0;; *) d=1;; esac
[ $d = 0 ] || sudo mount -o remount,exec,relatime /dev
echo "host: vm.max_map_count=$(sysctl -n vm.max_map_count) fs.suid_dumpable=$(sysctl -n fs.suid_dumpable), $HOME $(stat -c %a "$HOME"), /dev $(findmnt -no OPTIONS /dev)"
