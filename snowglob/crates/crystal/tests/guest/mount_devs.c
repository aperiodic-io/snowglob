// The device numbers of new mounts, as Linux gives them: major 0, and a minor that stat, statx and mountinfo agree on, also above
// 255, where stat's number puts the minor's upper bits above the major's; a number that a mount gave back is given again, so that
// many mounts and unmounts one after the other never run out of numbers or give two mounts the same.
// `devices_of_mounts_are_numbered_as_in_linux` in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>
#define MANY 300
#define AGAIN 3000
// The minor of the mount at `point`, as mountinfo says, or -1.
static long minor_listed(const char *point) {
    FILE *f = fopen("/proc/self/mountinfo", "r");
    char l[1024], p[256];
    unsigned ma, mi;
    long r = -1;
    while (f && fgets(l, sizeof l, f))
        if (sscanf(l, "%*s %*s %u:%u %*s %255s", &ma, &mi, p) == 3 && !strcmp(p, point)) r = ma ? -2 : mi;
    if (f) fclose(f);
    return r;
}
// Whether stat, statx and mountinfo say the same of `point`: major 0 and one minor.
static int agree(const char *point, unsigned *minor) {
    struct stat s;
    struct statx x;
    if (stat(point, &s) || statx(AT_FDCWD, point, 0, STATX_BASIC_STATS, &x)) return 0;
    long m = minor_listed(point);
    *minor = x.stx_dev_minor;
    return major(s.st_dev) == 0 && x.stx_dev_major == 0 && x.stx_dev_minor == minor(s.st_dev) && m == minor(s.st_dev) &&
           s.st_dev == makedev(0, minor(s.st_dev));
}
static int cmp(const void *a, const void *b) { return *(unsigned *)a < *(unsigned *)b ? -1 : *(unsigned *)a > *(unsigned *)b; }
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    if (unshare(CLONE_NEWNS)) return puts("no mount namespace"), 1;
    if (mount(0, "/", 0, MS_REC | MS_PRIVATE, 0)) return puts("no private mounts"), 1;
    mkdir("/tmp/md", 0700);
    if (mount("t", "/tmp/md", "tmpfs", 0, 0)) return puts("no tmpfs"), 1;
    unsigned first, minors[MANY];
    printf("one mount: stat, statx and mountinfo agree: %d\n", agree("/tmp/md", &first));
    char d[64];
    int bad = 0, made = 0;
    for (int i = 0; i < MANY; i++) {
        snprintf(d, sizeof d, "/tmp/md/%d", i);
        mkdir(d, 0700);
        made += !mount("t", d, "tmpfs", 0, 0);
        bad += !agree(d, &minors[i]);
    }
    qsort(minors, MANY, sizeof *minors, cmp);
    int same = 0, high = 0;
    for (int i = 0; i < MANY; i++) {
        same += i && minors[i] == minors[i - 1];
        high += minors[i] > 255;
    }
    printf("%d mounts at once: made %d, where they disagree %d, numbers twice %d, some above 255 %d\n", MANY, made, bad, same, high > 0);
    for (int i = 0; i < MANY; i++) {
        snprintf(d, sizeof d, "/tmp/md/%d", i);
        umount(d);
    }
    // Over and over: the numbers come again.
    int failed = 0;
    unsigned top = 0, m;
    for (int i = 0; i < AGAIN; i++) {
        failed += mount("t", "/tmp/md/0", "tmpfs", 0, 0) != 0 || !agree("/tmp/md/0", &m) || umount("/tmp/md/0") != 0;
        top = m > top ? m : top;
    }
    printf("%d mounts one after the other: failed %d, all below the first number and %d: %d\n", AGAIN, failed, AGAIN, top < first + AGAIN);
    return 0;
}
