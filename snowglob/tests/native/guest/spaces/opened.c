// What was true of a file at `open` must not outlive a new id map, or reach a thread that has filters.
// Same output as natively. Build: gcc -O2 -static -pthread. Run as an ordinary user or root: opened [rounds]
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static char F[64];
static int put(const char *p, const char *t) { int f = open(p, O_WRONLY); if (f < 0) return errno; int r = write(f, t, strlen(t)) < 0 ? errno : 0; close(f); return r; }
static int owner(int f) { struct stat s; return fstat(f, &s) ? -errno : (int)s.st_uid; }
static int rd(int f) { char b[8]; int n = pread(f, b, 8, 0); return n < 0 ? -errno : n; }
static int refuse_reads(void) {
    struct sock_filter i[] = { BPF_STMT(BPF_LD | BPF_W | BPF_ABS, 0), BPF_JUMP(BPF_JMP | BPF_JEQ, SYS_pread64, 2, 0), BPF_JUMP(BPF_JMP | BPF_JEQ, SYS_fstat, 1, 0),
        BPF_STMT(BPF_RET, SECCOMP_RET_ALLOW), BPF_STMT(BPF_RET, SECCOMP_RET_ERRNO | EDOM) };
    struct sock_fprog p = { 5, i };
    prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
    return prctl(PR_SET_SECCOMP, 2, &p) ? errno : 0;
}
static volatile int fd = -1, go, bad, rounds = 2000;
static void *filtered(void *x) {
    (void)x;
    if (refuse_reads()) bad = 1000000;
    __atomic_store_n(&go, 1, __ATOMIC_SEQ_CST);
    while (go != 2) { int f = fd; if (f >= 0 && (rd(f) != -EDOM || owner(f) != -EDOM)) __atomic_fetch_add(&bad, 1, __ATOMIC_SEQ_CST); sched_yield(); }
    return 0;
}
#define KID(...) do { fflush(stdout); if (!fork()) { __VA_ARGS__; fflush(stdout); _exit(0); } wait(0); } while (0)
int main(int c, char **v) {
    if (c > 1) rounds = atoi(v[1]);
    int me = getuid(); char m[64];
    snprintf(F, 64, "/tmp/opened.%d", getpid());
    int f = open(F, O_RDWR | O_CREAT, 0644); if (write(f, "12345", 5) != 5) return 1; close(f);
    KID(int f = open(F, O_RDONLY); printf("mine %d", owner(f) == me); printf(", unshare %d", unshare(CLONE_NEWUSER) ? errno : 0); printf(", no map %d", owner(f));
        int g = open(F, O_RDONLY); int h = open(F, O_RDONLY); printf(" %d", owner(h)); snprintf(m, 64, "7 %d 1", me); int r = put("/proc/self/uid_map", m); printf(", write %d, new map %d %d %d\n", r, owner(f), owner(g), owner(h)));
    KID(int f = open(F, O_RDONLY); printf("read %d", rd(f)); printf(", filter %d", refuse_reads()); int g = open(F, O_RDONLY); printf(", read %d %d, stat %d %d\n", rd(f), rd(g), owner(f), owner(g)));
    KID(unshare(CLONE_NEWUSER | CLONE_NEWNS); int f = open(F, O_RDONLY); struct stat a, b; fstat(f, &a); snprintf(m, 64, "0 %d 1", me); put("/proc/self/uid_map", m);
        printf("tmpfs over it %d", mount("x", "/tmp", "tmpfs", 0, 0) ? errno : 0); fstat(f, &b); printf(", old file still %d %d", a.st_ino == b.st_ino && a.st_dev == b.st_dev, rd(f)); int g = open(F, O_RDONLY); printf(", by name %d\n", g < 0 ? errno : 0));
    KID(pthread_t t; pthread_create(&t, 0, filtered, 0); while (go != 1) sched_yield();
        for (int i = 0; i < rounds; i++) { int f = open(F, O_RDONLY); fd = f; if (i % 3) sched_yield(); if (rd(f) != 5) bad += 1000; fd = -1; close(f); if (!(i % 16)) usleep(10); }
        go = 2; pthread_join(t, 0); printf("a filtered thread beside one that opens: %d answers it must not get\n", bad));
    unlink(F);
    return 0;
}
