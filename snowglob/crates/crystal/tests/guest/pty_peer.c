// TIOCGPTPEER and the names of terminals of a devpts of its own (newinstance), as Linux has them: each instance counts its
// terminals from 0, and the peer that TIOCGPTPEER opens is the file of that instance, with its device, inode and name, not the
// file of the same number in another instance. `the_peer_of_a_terminal_of_a_devpts_of_its_own` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <termios.h>
#include <unistd.h>
#ifndef TIOCGPTPEER
#define TIOCGPTPEER _IO('T', 0x41)
#endif
static void say(const char *w, long r) { printf("%s: %s\n", w, r < 0 ? strerrorname_np(errno) : "0"); }
// What the peer of the master `m` is, beside the file at `dir`/N.
static void peer(const char *what, int m, const char *dir) {
    unsigned n = 99;
    int unlock = 0;
    say("TIOCGPTN", ioctl(m, TIOCGPTN, &n));
    ioctl(m, TIOCSPTLCK, &unlock);
    int p = ioctl(m, TIOCGPTPEER, O_RDWR | O_NOCTTY);
    // The machine's own devpts has terminals of others on the host: its numbers are not compared.
    if (strcmp(dir, "/dev/pts"))
        printf("%s: number %u, peer %s\n", what, n, p < 0 ? strerrorname_np(errno) : "opened");
    else
        printf("%s: peer %s\n", what, p < 0 ? strerrorname_np(errno) : "opened");
    if (p < 0) return;
    char name[80], link[80] = "", fd[40];
    snprintf(name, sizeof name, "%s/%u", dir, n);
    snprintf(fd, sizeof fd, "/proc/self/fd/%d", p);
    struct stat a, b, d;
    int ra = fstat(p, &a), rb = stat(name, &b), rd = stat(dir, &d);
    printf("  stat of the peer, of %s/N: %d %d\n", dir, ra, rb);
    printf("  same inode and device as that file: %d\n", !ra && !rb && a.st_ino == b.st_ino && a.st_dev == b.st_dev);
    printf("  on the device of the instance: %d\n", !ra && !rd && a.st_dev == d.st_dev);
    printf("  rdev 136:N: %d\n", !ra && major(a.st_rdev) == 136 && minor(a.st_rdev) == n);
    readlink(fd, link, sizeof link - 1);
    printf("  its name is that file: %d\n", !strcmp(link, name));
    char *t = ttyname(p);
    printf("  ttyname: %d\n", t && !strcmp(t, name));
    write(m, "hi\n", 3);
    char buf[8] = "";
    int r = read(p, buf, sizeof buf - 1);
    printf("  what the master wrote: %d %s", r, r > 0 ? buf : "\n");
    close(p);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNS)) return puts("no mount namespace"), 1;
    if (mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)) return puts("no private mounts"), 1;
    mkdir("/tmp/pa", 0755);
    mkdir("/tmp/pb", 0755);
    say("a devpts of its own", mount("devpts", "/tmp/pa", "devpts", 0, "newinstance,ptmxmode=0666,mode=0620"));
    say("another", mount("devpts", "/tmp/pb", "devpts", 0, "newinstance,ptmxmode=0666,mode=0620"));
    int a = open("/tmp/pa/ptmx", O_RDWR | O_NOCTTY);
    say("open its ptmx", a);
    peer("first of the first instance", a, "/tmp/pa");
    int a2 = open("/tmp/pa/ptmx", O_RDWR | O_NOCTTY);
    peer("second of the first instance", a2, "/tmp/pa");
    int b = open("/tmp/pb/ptmx", O_RDWR | O_NOCTTY);
    peer("first of the other instance", b, "/tmp/pb");
    struct stat s;
    printf("the other instance's first terminal in the first instance's folder: %d\n", stat("/tmp/pa/2", &s) == 0);
    close(a2);
    printf("a closed terminal's file gone: %d\n", stat("/tmp/pa/1", &s) != 0);
    a2 = open("/tmp/pa/ptmx", O_RDWR | O_NOCTTY);
    peer("a new one takes the free number", a2, "/tmp/pa");
    int o = ioctl(a, TIOCGPTPEER, O_RDWR | O_APPEND);
    say("a peer with other flags", o);
    close(o);
    close(a);
    close(a2);
    close(b);
    say("unmount the first", umount("/tmp/pa"));
    int d = open("/dev/ptmx", O_RDWR | O_NOCTTY);
    say("open /dev/ptmx", d);
    peer("one of the machine's own devpts", d, "/dev/pts");
    close(d);
    say("unmount the other", umount("/tmp/pb"));
    return 0;
}
