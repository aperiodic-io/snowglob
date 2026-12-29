#!/bin/bash
# rootfs.sh <unpacked rootfs> <dir holding qemu-riscv64>
# Makes an unpacked linux/riscv64 image runnable with `chroot` on an x86-64 host: installs a
# (dynamically linked, plugin capable) qemu-riscv64 with its libraries under /opt/qemu and registers
# it with binfmt_misc. Undo the registration with: echo -1 > /proc/sys/fs/binfmt_misc/snowglob-riscv64
set -euo pipefail
root=$1 qemu=$2/qemu-riscv64
mkdir -p "$root"/{opt/qemu,lib64,proc,dev/shm,tmp}
cp "$qemu" "$root/opt/qemu/"
ldd "$qemu" | awk '$3 ~ /^\// {print $3} $1 ~ /^\// {print $1}' | while read -r lib; do
  mkdir -p "$root$(dirname "$lib")"; cp -L "$lib" "$root$lib"
done
mountpoint -q "$root/proc" || mount -t proc proc "$root/proc"
mountpoint -q "$root/dev" || mount --bind /dev "$root/dev"
mountpoint -q "$root/dev/shm" || mount -t tmpfs tmpfs "$root/dev/shm"
bf=/proc/sys/fs/binfmt_misc
mountpoint -q $bf || mount -t binfmt_misc none $bf
[ -e $bf/snowglob-riscv64 ] || printf '%s' ':snowglob-riscv64:M::\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\xf3\x00:\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff:/opt/qemu/qemu-riscv64:P' > $bf/register
