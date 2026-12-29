#!/bin/sh
# groups.sh COMMAND...: runs it in a network like that of a machine: lo and eth0 (number 2) at 10.0.2.15/24, a way out by 10.0.2.2 that leads nowhere. Needs root and iproute2.
[ "$IN" ] || IN=1 exec unshare -n "$0" "$@"
set -e; ip link set lo up; ip link add eth0 index 2 type veth peer name eth1 index 3; ip link set eth1 up; ip addr add 10.0.2.15/24 brd + dev eth0; ip link set eth0 up; ip route add default via 10.0.2.2; unset IN; exec "$@"
