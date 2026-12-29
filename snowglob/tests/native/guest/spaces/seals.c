// Seals, MADV_DONTFORK and CLONE_FILES: what is promised must hold. Same output as natively. Build: gcc -O1 -static.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/sendfile.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <unistd.h>
#define ADD 1033
#define GET 1034
#define E(x) ({ errno = 0; long r_ = (long)(x); r_ == -1 ? -errno : r_; })
#define M(x) ({ errno = 0; void *r_ = (x); r_ == MAP_FAILED ? -errno : 0; })
static char b[70000];
static int again(int d, int how) { char p[64]; snprintf(p, 64, "/proc/self/fd/%d", d); return open(p, how); }
static long size(int d) { struct stat s; fstat(d, &s); return s.st_size; }
static int mk(int seals) { int d = memfd_create("s", MFD_ALLOW_SEALING); if (ftruncate(d, 8192) || pwrite(d, "abc", 3, 0) != 3) puts("?"); if (seals && fcntl(d, ADD, seals)) printf("seal %d?\n", errno); return d; }
static void tries(const char *what, int d) {
    int p[2]; if (pipe(p)) return; int src = mk(0), o = again(d, O_RDWR);
    printf("%s: seals %ld;", what, E(fcntl(d, GET)));
    printf(" write %ld %ld %ld %ld", E(pwrite(d, b, 10, 0)), E(pwrite(d, b, 0, 0)), E(pwrite(d, b, 100, 8190)), E(pwrite(d, b, 10, 9000)));
    struct iovec v[2] = {{b, 5}, {b, 6}}; lseek(d, 8185, 0); printf(", writev %ld", E(writev(d, v, 2)));
    lseek(d, 0, 0); lseek(src, 0, 0); printf(", sendfile %ld", E(sendfile(d, src, 0, 100)));
    lseek(d, 8100, 0); printf(" %ld", E(sendfile(d, src, 0, 200)));
    off_t a = 0, z = 0; printf(", copy %ld", E(copy_file_range(src, &a, d, &z, 100, 0)));
    if (write(p[1], b, 50) == 50) { z = 0; printf(", splice %ld", E(splice(p[0], 0, d, &z, 50, 0))); }
    printf(", reopened %ld", E(pwrite(o, b, 10, 0)));
    printf(", grow %ld shrink %ld same %ld", E(ftruncate(d, size(d) + 1)), E(ftruncate(d, size(d) - 1)), E(ftruncate(d, size(d))));
    printf(", fallocate %ld %ld %ld", E(fallocate(d, 0, 0, 20000)), E(fallocate(d, 1, 0, 30000)), E(fallocate(d, 3, 0, 4096)));
    printf(", map shared rw %d r %d w->private %d", (int)M(mmap(0, 4096, 3, MAP_SHARED, d, 0)), (int)M(mmap(0, 4096, 1, MAP_SHARED, d, 0)), (int)M(mmap(0, 4096, 3, MAP_PRIVATE, d, 0)));
    char *r = mmap(0, 4096, 1, MAP_SHARED, d, 0); printf(", mprotect %ld", E(mprotect(r, 4096, 3))); printf(", remove %ld", E(madvise(r, 4096, MADV_REMOVE)));
    printf(", chmod %ld %ld", E(fchmod(d, 0644)), E(fchmod(d, 0755)));
    int t = again(d, O_RDWR | O_TRUNC); printf(", O_TRUNC %d", t < 0 ? errno : 0); printf(", size %ld\n", size(d));
    close(p[0]); close(p[1]); close(src); close(o); close(t);
}
static int segv(volatile char *p) { int s; pid_t k = fork(); if (!k) { signal(SIGSEGV, SIG_DFL); char c = *p; _exit(c == 7 ? 3 : 4); } waitpid(k, &s, 0); return WIFSIGNALED(s) ? -WTERMSIG(s) : WEXITSTATUS(s); }
static int kid(void *a) { close(*(int *)a); return 0; }
int main(void) {
    for (int f = 0; f < 32; f++) if (!(f & 4)) { int d = memfd_create("x", f); if (d < 0) { printf("memfd %d: %d\n", f, errno); continue; } struct stat s; fstat(d, &s); printf("memfd %d: mode %o mine %d seals %ld add %ld\n", f, s.st_mode, s.st_uid == geteuid(), E(fcntl(d, GET)), E(fcntl(d, ADD, 2))); close(d); }
    for (int s = 0; s < 64; s++) { char n[32]; snprintf(n, 32, "sealed %d", s); int d = mk(s); tries(n, d); close(d); }
    int d = mk(0), r = again(d, O_RDONLY), p[2]; if (pipe(p)) return 1;
    printf("add through a read-only one %ld, unknown %ld, on a pipe %ld %ld, on a folder %ld\n", E(fcntl(r, ADD, 1)), E(fcntl(d, ADD, 64)), E(fcntl(p[1], ADD, 1)), E(fcntl(p[1], GET)), E(fcntl(open("/", O_RDONLY), GET)));
    int d2 = dup(d); char *m = mmap(0, 4096, 1, MAP_SHARED, r, 0); printf("mapped from read-only: %ld,", E(fcntl(d, ADD, 0)));
    char *w = mmap(0, 4096, 3, MAP_SHARED, d2, 0); w[5] = 9;
    printf(" while mapped to write %ld", E(fcntl(d, ADD, 8))); printf(", in a child"); fflush(stdout);
    if (!fork()) { printf(" %ld", E(fcntl(d, ADD, 8))); fflush(stdout); munmap(w, 4096); printf(" %ld", E(fcntl(d, ADD, 8))); fflush(stdout); _exit(0); } wait(0);
    printf(", future only %ld", E(fcntl(d, ADD, 16))); w[6] = 8; printf(", old mapping still writes %d", m[6]);
    mprotect(w, 4096, 1); printf(", made read-only %ld", E(fcntl(d, ADD, 8))); munmap(w, 4096); printf(", unmapped %ld", E(fcntl(d, ADD, 8)));
    char *pr = mmap(0, 4096, 3, MAP_PRIVATE, d, 0); pr[0] = 'z'; printf(", private copy %c, file %c", pr[0], m[0]);
    printf(", last %ld then %ld, seals %ld %ld\n", E(fcntl(d2, ADD, 1)), E(fcntl(d, ADD, 2)), E(fcntl(d, GET)), E(fcntl(r, GET)));
    if (!fork()) { printf("in a child: seals %ld write %ld\n", E(fcntl(d, GET)), E(pwrite(d, b, 1, 0))); fflush(stdout); _exit(0); } wait(0);
    for (int i = 0; i < 3000; i++) { int x = memfd_create("many", 2); if (i % 7 == 0) fcntl(x, ADD, 8); long want = i % 7 ? 1 : -EPERM; if (E(pwrite(x, b, 1, 0)) != want) { printf("round %d\n", i); break; } close(x); }
    printf("after 3000 others: write %ld\n", E(pwrite(d, b, 1, 0)));

    char *q = mmap(0, 8 * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); memset(q, 7, 8 * 4096);
    printf("dontfork %ld:", E(madvise(q + 4096, 2 * 4096, MADV_DONTFORK))); for (int i = 0; i < 5; i++) printf(" %d", segv(q + i * 4096)); printf(", mine %d", q[4096]);
    printf(", dofork %ld:", E(madvise(q + 2 * 4096, 4096, MADV_DOFORK))); for (int i = 0; i < 5; i++) printf(" %d", segv(q + i * 4096));
    munmap(q + 6 * 4096, 4096); printf(", with a hole %ld:", E(madvise(q, 8 * 4096, MADV_DONTFORK))); printf(" %d %d, odd %ld, none %ld\n", segv(q), segv(q + 7 * 4096), E(madvise(q + 1, 4096, MADV_DONTFORK)), E(madvise(q, 0, MADV_DONTFORK)));
    char *sh = mmap(0, 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0); *sh = 7; printf("shared: %d", segv(sh)); madvise(sh, 4096, MADV_DONTFORK); printf(" %d", segv(sh)); 
    char *file = mmap(0, 4096, 1, MAP_SHARED, r, 0); madvise(file, 4096, MADV_DONTFORK); printf(", file %d", segv(file));
    if (!fork()) { char *n = mmap(sh, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0); printf(", free in the child %d %d\n", n == sh, n == sh ? *n : -1); fflush(stdout); _exit(0); } wait(0);
    int bad = 0; char *z = mmap(0, 64 * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); unsigned x = 1;
    for (int i = 0; i < 300; i++) { x = x * 1103515245 + 12345; int at = x >> 8 & 63; memset(z + at * 4096, 7, 4096); madvise(z + at * 4096, 4096, MADV_DONTFORK); int o = (at + 1 + (x >> 16) % 63) & 63; madvise(z + o * 4096, 4096, MADV_DOFORK); z[o * 4096] = 7; bad += segv(z + at * 4096) != -SIGSEGV; bad += segv(z + o * 4096) != 3; }
    printf("300 rounds at random: %d wrong\n", bad);
    // Not the same as natively, and must not be: descriptors shared by processes are refused, not faked.
    int c = open("/", O_RDONLY); char *st = malloc(65536); long k = E(clone(kid, st + 65536, CLONE_FILES | SIGCHLD, &c)); if (k > 0) waitpid(k, 0, 0);
    printf("CLONE_FILES: %s\n", k == -EINVAL || (k > 0 && fcntl(c, F_GETFD) < 0) ? "honest" : "FAKED");
    return 0;
}
