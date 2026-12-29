// nsrun ROOT PROG ARGS: runs a program natively, in ROOT and in a network of its own that looks like snowglob's: loopback, 10.0.2.15, no TIME_WAIT leftovers, a /tmp of its own.
#define _GNU_SOURCE
#include <stdlib.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <net/if.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
static void put(const char *f, const char *v) { int d = open(f, O_WRONLY); if (d < 0 || write(d, v, strlen(v)) < 0) perror(f); close(d); }
int main(int n, char **a) {
    if (unshare(CLONE_NEWNET | CLONE_NEWNS)) { perror("unshare"); return 99; }
    mount("none", "/", 0, MS_REC | MS_PRIVATE, 0);
    struct ifreq r = {0}; int s = socket(AF_INET, SOCK_DGRAM, 0); strcpy(r.ifr_name, "lo"); r.ifr_flags = IFF_UP | IFF_RUNNING;
    if (ioctl(s, SIOCSIFFLAGS, &r)) perror("lo");
    struct sockaddr_in *i = (void *)&r.ifr_addr; strcpy(r.ifr_name, "lo:0"); i->sin_family = AF_INET; i->sin_addr.s_addr = inet_addr("10.0.2.15");
    if (ioctl(s, SIOCSIFADDR, &r)) perror("address");
    close(s); put("/proc/sys/net/ipv4/tcp_max_tw_buckets", "0");
    // Not chroot: whoever is in one makes no user namespace.
    if (mount(a[1], a[1], 0, MS_BIND, 0) || chdir(a[1]) || mount("tmpfs", "tmp", "tmpfs", 0, "") || mount("proc", "proc", "proc", 0, "") || syscall(SYS_pivot_root, ".", ".") || umount2(".", MNT_DETACH) || chdir("/")) { perror(a[1]); return 97; }
    mknod("/dev/null", 020666, 259); execvp(a[2], a + 2); perror(a[2]); return 98;
}
