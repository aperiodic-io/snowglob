// Filters on system calls: rules, random programs, ways around. Prints the same on Linux and here. amd64.
// gcc -O1 -static -o OUT seccomp.c; run as root. "N SEED [each]": N random programs. "cost": time of a call under 0, 1 and 8 filters.
// "race ROUNDS": threads that call and map while others install filters, on themselves or on all; "ok" at the end.
// "real FILE...": a filter of a real program (filters.py, DUMP=DIR), every call number with 12 sets of arguments; its answers become errors, so nothing is carried out.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <ucontext.h>
#include <unistd.h>
#define N(a) (sizeof(a) / sizeof *(a))
#define LD(f) BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, f))
#define EQ(v, t, f) BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, v, t, f)
#define RET(v) BPF_STMT(BPF_RET | BPF_K, v)
#define ERR(e) (SECCOMP_RET_ERRNO | (e))
#define OK SECCOMP_RET_ALLOW
typedef struct sock_filter F;
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) ? strerrorname_np(errno) : "?" : "ok"; }
static long put(F *f, int n, int flags) { struct sock_fprog p = {n, f}; return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, flags, &p); }
#define PUT(...) ({ F _f[] = {__VA_ARGS__}; put(_f, N(_f), 0); })
/* One call gets an answer, the others pass. */
#define ONLY(nr, what) PUT(LD(nr_), EQ(nr, 0, 1), RET(what), RET(OK))
#define nr_ nr
static void nnp(void) { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0); }
static void end(int s) { if (WIFSIGNALED(s)) printf("  killed by %d\n", WTERMSIG(s)); else if (WEXITSTATUS(s)) printf("  exit %d\n", WEXITSTATUS(s)); }
#define T(name, ...) do { printf("%s\n", name); fflush(stdout); pid_t _k = fork(); if (_k < 0) return 9; if (!_k) { alarm(10); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_k, &_s, 0); end(_s); } while (0)
#define P(x) do { errno = 0; long _r = (long)(x); int _e = errno; printf("  %s = %ld %d\n", #x, _r, _r == -1 ? _e : 0); fflush(stdout); } while (0)
static void seccomp_line(void) { char l[256]; FILE *f = fopen("/proc/self/status", "r"); while (fgets(l, 256, f)) if (!strncmp(l, "Seccomp", 7)) printf("  %s", l); fclose(f); }
static volatile int got, go;
static void sys(int s, siginfo_t *i, void *c) { greg_t *g = ((ucontext_t *)c)->uc_mcontext.gregs; printf("  signal %d code %d errno %d nr %d arch %x address is next: %d rax %lld rdi %lld\n", s, i->si_code, i->si_errno, i->si_syscall, i->si_arch, (long)i->si_call_addr == g[REG_RIP], g[REG_RAX], g[REG_RDI]); g[REG_RAX] = 77; got = 1; }
static void quiet(int s) { got++; }
static void *other(void *a) { while (!go) usleep(1000); long r = syscall(SYS_getppid); printf("  the other thread: %s\n", r == -1 ? er(-1) : "a parent"); return 0; }
static void *dies(void *a) { syscall(SYS_getppid); printf("  still here\n"); return 0; }
static void *adds(void *a) { P(ONLY(SYS_getuid, ERR(7))); go = 1; while (go < 2) usleep(1000); return 0; }
static void *small(void *a) { int bad = 0; for (int i = 0; i < 300; i++) bad += mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != MAP_FAILED; printf("  the other thread got %d of 300\n", bad); return 0; }
static unsigned long long rs; static unsigned rnd(unsigned n) { rs = rs * 6364136223846793005ull + 1442695040888963407ull; return (rs >> 33) % n; }
static unsigned word(void) { static const unsigned w[] = {0, 1, 2, 31, 32, 0x7fffffff, 0x80000000, 0xffffffff, 0xff, 0x10000}; return rnd(3) ? w[rnd(N(w))] : rnd(1u << 31) * 2 + rnd(2); }
/* A random program. Mostly valid; `wild` puts in things that must be refused. */
static int make(F *f, int wild) {
    static const unsigned short alu[] = {4, 0xc, 0x14, 0x1c, 0x24, 0x2c, 0x34, 0x3c, 0x44, 0x4c, 0x54, 0x5c, 0x64, 0x6c, 0x74, 0x7c, 0x84, 0xa4, 0xac, 7, 0x87, 0, 1, 0x80, 0x81}, jmp[] = {0x15, 0x1d, 0x25, 0x2d, 0x35, 0x3d, 0x45, 0x4d};
    int n = 4 + rnd(40), at = 0; for (int i = 0; i < 4; i++) f[at++] = (F){0x20, 0, 0, 16 + 4 * rnd(12)}, f[at++] = (F){rnd(2) ? 2 : 3, 0, 0, i};
    for (int e = at + n; at < e; at++) {
        int left = e - at - 1; unsigned short c; unsigned k = word();
        switch (rnd(6)) {
        case 0: f[at] = (F){0x20, 0, 0, 4 * rnd(16)}; break;
        case 1: f[at] = (F){rnd(2) ? 0x60 : 0x61, 0, 0, rnd(4)}; break;
        case 2: f[at] = (F){rnd(2) ? 2 : 3, 0, 0, rnd(16)}; break;
        case 3: f[at] = rnd(5) ? (F){jmp[rnd(8)], rnd(left < 9 ? left + 1 : 9), rnd(left < 9 ? left + 1 : 9), k} : (F){5, 0, 0, rnd(left < 5 ? left + 1 : 5)}; break;
        default: c = alu[rnd(N(alu))]; if ((c == 0x64 || c == 0x74)) k %= 32; if (c == 0x34 && !k) k = 3; f[at] = (F){c, 0, 0, k};
        }
    }
    if (wild) for (int i = 1 + rnd(2); i--;) { F *g = f + rnd(at); switch (rnd(6)) { case 0: g->code = rnd(256); break; case 1: g->k = word(); break; case 2: g->jt = rnd(256); break; case 3: g->code = rnd(2) ? 0x60 : 0x61; g->k = rnd(18); break; case 4: *g = (F){0x20, 0, 0, rnd(80)}; break; case 5: g->code = 0x34; g->k = rnd(2); } }
    return at;
}
static int random_programs(int n, unsigned seed, int each) {
    unsigned long sum = 5381; int refused = 0;
    for (int i = 0; i < n; i++) {
        F f[128] = {LD(nr), EQ(9999, 1, 0), RET(OK)}; rs = seed * 1000003ull + i; int wild = i % 4 == 3, l = 3 + make(f + 3, wild), sh = 12 * rnd(3);
        if (sh) f[l++] = (F){0x74, 0, 0, sh}; f[l++] = (F){0x54, 0, 0, 0x7ff}; f[l++] = (F){0x44, 0, 0, SECCOMP_RET_ERRNO}; f[l++] = (F){0x16, 0, 0, 0};
        long a[6]; for (int j = 0; j < 6; j++) a[j] = (long)word() << 32 | word();
        int q[2]; pipe(q); pid_t k = fork(); if (k < 0) return 9;
        if (!k) { int r = put(f, l, 0) ? -errno : 1; if (r == 1) { errno = 0; long v = syscall(9999, a[0], a[1], a[2], a[3], a[4], a[5]); r = 10000 + (v == -1 ? errno : v == 0 ? 5000 : 6000); } write(q[1], &r, 4); _exit(0); }
        close(q[1]); int r = -999, s; read(q[0], &r, 4); close(q[0]); waitpid(k, &s, 0); if (s) r = -2000 - (s & 127); refused += r == -EINVAL; sum = sum * 33 ^ (unsigned)r;
        if (each) printf("%d %d\n", i, r);
        if (i % 500 == 499) printf("%d programs, %d refused, sum %lx\n", i + 1, refused, sum), fflush(stdout);
    }
    return 0;
}
static int real(const char *file) {
    static F f[4096]; int d = open(file, O_RDONLY), n = read(d, f, sizeof f) / 8, count[4] = {0}; unsigned long sum = 5381; close(d);
    for (int i = 0; i < n; i++) if (f[i].code == 6) { unsigned a = f[i].k & 0xffff0000; f[i].k = ERR(a == OK ? 1000 : a == SECCOMP_RET_TRAP ? 1001 : a == SECCOMP_RET_ERRNO ? 1100 + (f[i].k & 0xff) : 1002); }
    volatile unsigned short *r = mmap(0, 1 << 20, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0); volatile int *done = (void *)(r + 500000); pid_t k = fork(); if (k < 0) return 9;
    if (!k) { if (put(f, n, 0)) { *done = 2; for (;;); } for (int nr = 0; nr < 470; nr++) for (int j = 0; j < 12 && nr != 335 && nr != 336; j++) { long a[6]; rs = nr * 12 + j; for (int i = 0; i < 6; i++) a[i] = j < 6 ? (rnd(2) ? 1u << rnd(20) : rnd(8)) : j < 9 ? (long)word() << 32 | word() : rnd(0x300); r[nr * 12 + j] = -({ long v; register long r10 asm("r10") = a[3], r8 asm("r8") = a[4], r9 asm("r9") = a[5]; asm volatile("syscall" : "=a"(v) : "a"(nr), "D"(a[0]), "S"(a[1]), "d"(a[2]), "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory"); v; }); } *done = 1; for (;;); }
    for (int i = 0; !*done && i < 5000; i++) usleep(2000); kill(k, SIGKILL); wait(0);
    for (int i = 0; i < 470 * 12; i++) { sum = sum * 33 ^ r[i]; count[r[i] == 1000 ? 0 : r[i] == 1001 ? 1 : r[i] >= 1100 && r[i] < 1356 ? 2 : 3]++; }
    printf("%s: %d instructions, done %d; %d allowed, %d trapped, %d refused, %d other; sum %lx\n", strrchr(file, '/') + 1, n, *done, count[0], count[1], count[2], count[3], sum); return 0;
}
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e6 + t.tv_nsec / 1e3; }
/* Threads at work while filters come. A call that begins after the filter is on must meet it; a thread without one must not. */
enum { W = 6 };
static atomic_int on[W + 2], stop, wrong; static atomic_long calls, maps, met, *sum;
#define WRONG(...) do { if (!atomic_fetch_add(&wrong, 1)) printf("WRONG: " __VA_ARGS__), printf("\n"), fflush(stdout); } while (0)
static void *worker(void *a) {
    long me = (long)a, n = 0; unsigned long *had[8] = {0}; int own = 0;
    while (!stop || n < 200) {
        int all = on[W], mine = own; long r = syscall(SYS_getppid);
        if (all && r != -1) WRONG("a call passed the filter for all threads");
        if (mine && (r != -1 || errno != (all ? errno : 10 + me))) WRONG("thread %ld got %ld %d instead of its own answer", me, r, errno);
        if (!mine && !all && r == -1 && errno != 99) WRONG("thread %ld met a filter of another: %d", me, errno);
        met += r == -1; int k = n % 8, no = on[W + 1]; if (had[k]) { if (*had[k] != (unsigned long)had[k] * 31 + me) WRONG("a small block changed"); if (munmap(had[k], 4096)) WRONG("munmap"); }
        had[k] = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (had[k] == MAP_FAILED) { had[k] = 0; if (errno != 98) WRONG("mmap: %d", errno); } else { if (no) WRONG("a small mapping passed the filter"); if (*had[k]) WRONG("a new block is not empty"); *had[k] = (unsigned long)had[k] * 31 + me; maps++; }
        if (me < 3 && n == 40 + me * 30) { ONLY(SYS_getppid, ERR(10 + me)); own = 1; }
        n++; calls++;
    }
    return 0;
}
static void *late(void *all) { long r = syscall(SYS_getppid); if (all && r != -1) WRONG("a new thread has no filter"); return 0; }
static void *starts(void *a) { pthread_t t; while (!stop) { int all = on[W]; pthread_create(&t, 0, late, (void *)(long)all); pthread_join(t, 0); } return 0; }
static int race(int rounds) {
    sum = mmap(0, 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    for (int i = 0; i < rounds && !wrong; i++) {
        pid_t k = fork(); if (k < 0) return 9;
        if (!k) {
            nnp(); pthread_t t[W + 1]; int alone = i % 3 == 0;
            for (long j = 0; j < W; j++) pthread_create(t + j, 0, worker, (void *)(alone ? j : j + 3)); pthread_create(t + W, 0, starts, 0);
            usleep(500 * (i % 13));
            if (alone) usleep(3000);
            else {
                F f[] = {LD(nr), EQ(SYS_getppid, 0, 1), RET(ERR(99)), RET(OK)}, g[] = {LD(nr), EQ(SYS_mmap, 0, 4), LD(args[1]), EQ(4096, 0, 2), LD(args[2]), EQ(3, 1, 0), RET(OK), RET(ERR(98))};
                long r = put(f, 4, SECCOMP_FILTER_FLAG_TSYNC); if (r) WRONG("all at once: %ld", r); on[W] = 1;
                if (i % 5 == 1 && !fork()) { errno = 0; if (syscall(SYS_getppid) != -1 || errno != 99) WRONG("a fork lost it"); _exit(wrong ? 1 : 0); }
                usleep(200 * (i % 7)); r = put(g, 8, SECCOMP_FILTER_FLAG_TSYNC); if (r) WRONG("all at once, second: %ld", r); on[W + 1] = 1; usleep(1000);
                if (i % 5 == 1) { int s; wait(&s); if (s) WRONG("the fork"); }
            }
            stop = 1; for (int j = 0; j <= W; j++) pthread_join(t[j], 0);
            sum[0] += calls; sum[1] += met; sum[2] += maps;
            _exit(wrong ? 1 : 0);
        }
        int s; waitpid(k, &s, 0); if (s) { printf("round %d: status %x\n", i, s); return 1; }
    }
    printf("ok: %ld calls, %ld met a filter, %ld small mappings\n", sum[0], sum[1], sum[2]); return 0;
}
int main(int c, char **v) {
    if (c > 2 && !strcmp(v[1], "race")) return race(atoi(v[2]));
    if (c == 2 && !strcmp(v[1], "after")) { P(getppid() > 0 ? 1 : getppid()); seccomp_line(); return 0; }
    if (c == 2 && !strcmp(v[1], "cost")) {
        nnp(); F f[200]; int n = 0; f[n++] = (F)LD(nr); for (int i = 0; i < 190; i++) f[n++] = (F)EQ(1000 + i, 0, 0); f[n++] = (F)RET(OK);
        for (int k = 0, had = 0; k <= 8; k = k ? k * 8 : 1) { while (had < k) put(f, n, 0), had++; double b = 1e9; for (int r = 0; r < 20; r++) { double t = now(); for (int i = 0; i < 1000; i++) syscall(SYS_getppid); t = now() - t; if (t < b) b = t; } printf("%d filters of 192 steps: %.3f us per call\n", k, b / 1000); }
        return 0;
    }
    if (c > 2 && !strcmp(v[1], "real")) { nnp(); for (int i = 2; i < c; i++) real(v[i]); return 0; }
    if (c > 2) { nnp(); return random_programs(atoi(v[1]), atoi(v[2]), c > 3); }
    T("who may", setuid(1000); P(ONLY(SYS_getppid, ERR(5))); nnp(); P(ONLY(SYS_getppid, ERR(5))); P(getppid()));
    nnp();
    T("bad requests", P(syscall(SYS_seccomp, 1, 0, 0)); P(syscall(SYS_seccomp, 1, 1, 0)); P(prctl(PR_SET_SECCOMP, 2, 0)); P(put(0, 0, 0)); P(put(0, 1, 0)); P(put(0, 4097, 0)); P(syscall(SYS_seccomp, 1, 64, 0)); P(syscall(SYS_seccomp, 9, 0, 0)); P(syscall(SYS_seccomp, 0, 1, 0)); P(prctl(PR_SET_SECCOMP, 3, 0)); P(prctl(PR_GET_SECCOMP));
      unsigned a = SECCOMP_RET_TRAP; P(syscall(SYS_seccomp, 2, 0, &a)); a = 0x12340000; P(syscall(SYS_seccomp, 2, 0, &a)); P(syscall(SYS_seccomp, 2, 1, &a)));
    T("bad programs", P(PUT(LD(nr))); P(PUT(EQ(1, 1, 0), RET(OK))); P(PUT({0x20, 0, 0, 62}, RET(OK))); P(PUT({0x20, 0, 0, 64}, RET(OK))); P(PUT({0x60, 0, 0, 1}, RET(OK))); P(PUT({0x02, 0, 0, 16}, RET(OK))); P(PUT({0x34, 0, 0, 0}, RET(OK))); P(PUT({0x64, 0, 0, 32}, RET(OK))); P(PUT({0x94, 0, 0, 2}, RET(OK))); P(PUT({0x28, 0, 0, 0}, RET(OK))); P(PUT({0x05, 0, 0, 0xffffffff}, RET(OK))));
    T("errors", P(ONLY(SYS_getppid, ERR(13))); P(getppid()); P(prctl(PR_GET_SECCOMP)); seccomp_line());
    T("error 0 and errors that do not exist", ONLY(SYS_getppid, ERR(0)); P(syscall(SYS_getppid)); ONLY(SYS_getuid, ERR(1000)); ONLY(SYS_getgid, ERR(1001)); ONLY(SYS_geteuid, ERR(1002)); ONLY(SYS_getegid, ERR(65535)); P(syscall(SYS_getuid)); P(syscall(SYS_getgid)); P(syscall(SYS_geteuid)); P(syscall(SYS_getegid)));
    T("by argument, all 64 bits", PUT(LD(nr), EQ(SYS_lseek, 0, 3), LD(args[1]), EQ(5, 0, 1), RET(ERR(33)), {0x20, 0, 0, 28}, EQ(1, 0, 1), RET(ERR(34)), RET(OK)); P(lseek(99, 5, 0)); P(lseek(99, 6, 0)); P(lseek(99, 0x100000006, 0)));
    T("the strictest wins", ONLY(SYS_getppid, ERR(1)); ONLY(SYS_getppid, ERR(2)); ONLY(SYS_getppid, SECCOMP_RET_LOG); P(getppid()); seccomp_line(); ONLY(SYS_getppid, SECCOMP_RET_TRACE); P(getppid()); ONLY(SYS_getppid, SECCOMP_RET_KILL_PROCESS); P(getppid()));
    T("trace and notify with nobody there", ONLY(SYS_getppid, SECCOMP_RET_TRACE | 5); ONLY(SYS_getuid, SECCOMP_RET_USER_NOTIF); P(syscall(SYS_getppid)); P(syscall(SYS_getuid)));
    T("kill process", ONLY(SYS_getppid, SECCOMP_RET_KILL_PROCESS); signal(SIGSYS, SIG_IGN); P(getppid()));
    T("unknown answer", ONLY(SYS_getppid, 0x00010000); P(getppid()));
    T("kill thread, alone", ONLY(SYS_getppid, SECCOMP_RET_KILL_THREAD); P(getppid()));
    T("kill thread, one of two", ONLY(SYS_getppid, SECCOMP_RET_KILL_THREAD); pthread_t t; pthread_create(&t, 0, dies, 0); usleep(100000); printf("  the first thread lives\n"));
    T("trap", struct sigaction a = {.sa_sigaction = sys, .sa_flags = SA_SIGINFO}; sigaction(SIGSYS, &a, 0); ONLY(SYS_getppid, SECCOMP_RET_TRAP | 42); P(syscall(SYS_getppid, 11)); P(got));
    T("trap, unhandled", ONLY(SYS_getppid, SECCOMP_RET_TRAP); P(getppid()));
    T("trap, ignored", signal(SIGSYS, SIG_IGN); ONLY(SYS_getppid, SECCOMP_RET_TRAP); P(getppid()));
    T("trap, blocked", struct sigaction a = {.sa_sigaction = sys, .sa_flags = SA_SIGINFO}; sigaction(SIGSYS, &a, 0); sigset_t s; sigfillset(&s); sigprocmask(SIG_BLOCK, &s, 0); ONLY(SYS_getppid, SECCOMP_RET_TRAP); P(getppid()));
    T("strict: may write", P(prctl(PR_SET_SECCOMP, 1)); syscall(SYS_write, 1, "  hi\n", 5); syscall(SYS_exit, 3));
    T("strict: may not ask", P(prctl(PR_SET_SECCOMP, 1)); syscall(SYS_getppid); syscall(SYS_write, 1, "  still here\n", 13));
    T("strict after filters", ONLY(SYS_getppid, ERR(1)); P(prctl(PR_SET_SECCOMP, 1)));
    T("a child has them too", ONLY(SYS_getppid, ERR(1)); if (!fork()) { P(getppid()); _exit(0); } wait(0));
    T("a child cannot put them on the parent", if (!fork()) { ONLY(SYS_getppid, ERR(1)); _exit(0); } wait(0); P(getppid() > 0));
    T("vfork: only the child", if (!vfork()) { ONLY(SYS_getppid, ERR(1)); _exit(0); } P(getppid() > 0));
    T("exec keeps them", ONLY(SYS_getppid, ERR(1)); execl("/proc/self/exe", "t", "after", NULL); P(-1));
    T("a new thread has them, an old one not", pthread_t t; pthread_create(&t, 0, other, 0); usleep(10000); ONLY(SYS_getppid, ERR(1)); go = 1; pthread_join(t, 0); pthread_create(&t, 0, other, 0); pthread_join(t, 0));
    T("all threads at once", pthread_t t; pthread_create(&t, 0, other, 0); usleep(10000); F f[] = {LD(nr), EQ(SYS_getppid, 0, 1), RET(ERR(1)), RET(OK)}; P(put(f, 4, SECCOMP_FILTER_FLAG_TSYNC)); go = 1; pthread_join(t, 0));
    T("all at once, but one has its own", pthread_t t; pthread_create(&t, 0, adds, 0); while (!go) usleep(1000); F f[] = {RET(OK)}; P(put(f, 1, SECCOMP_FILTER_FLAG_TSYNC) > 0); P(put(f, 1, SECCOMP_FILTER_FLAG_TSYNC | 16)); P(put(f, 1, 0)); go = 2; pthread_join(t, 0));
    T("too many", F f[4096]; for (int i = 0; i < 4096; i++) f[i] = (F)RET(OK); int k = 0; while (!put(f, 4096, 0)) k++; printf("  there is a limit: %d, %s\n", k > 1 && k < 9, er(-1)));
    /* Since 6.14 Linux lets 335 (uretprobe) pass every filter: from anywhere but its own page it is SIGILL. */
    T("the call no filter sees", PUT(LD(nr), EQ(335, 0, 1), RET(ERR(1)), RET(OK)); P(syscall(335)));
    /* Ways around. */
    T("around: small mappings, given out before the filter came", void *p[400]; for (int i = 0; i < 400; i++) p[i] = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); for (int i = 0; i < 400; i += 2) munmap(p[i], 4096); PUT(LD(nr), EQ(SYS_mmap, 0, 1), RET(ERR(1)), EQ(SYS_munmap, 0, 1), RET(ERR(2)), RET(OK)); int a = 0, b = 0; for (int i = 0; i < 400; i++) a += mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != MAP_FAILED; for (int i = 1; i < 400; i += 2) b += !munmap(p[i], 4096); printf("  got %d, gave back %d\n", a, b); for (int i = 1; i < 400; i += 2) *(char *)p[i] = 1);
    T("around: small mappings in a child, and after exec", for (int i = 0; i < 400; i++) munmap(mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), 4096); ONLY(SYS_mmap, ERR(1)); if (!fork()) { int a = 0; for (int i = 0; i < 400; i++) a += mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != MAP_FAILED; printf("  got %d\n", a); fflush(stdout); _exit(0); } wait(0));
    T("around: small mappings, all threads at once", pthread_t t; for (int i = 0; i < 400; i++) munmap(mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), 4096); pthread_create(&t, 0, other, 0); F f[] = {LD(nr), EQ(SYS_mmap, 0, 1), RET(ERR(1)), RET(OK)}; put(f, 4, SECCOMP_FILTER_FLAG_TSYNC); small(0); go = 1; pthread_join(t, 0));
    T("around: small mappings allowed, giving back not", PUT(LD(nr), EQ(SYS_munmap, 0, 1), RET(ERR(2)), RET(OK)); int a = 0; for (int i = 0; i < 400; i++) a += !munmap(mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), 4096); printf("  gave back %d\n", a));
    T("around: upper half of the number", ONLY(SYS_getppid, ERR(1)); long r; asm volatile("syscall" : "=a"(r) : "a"(0x100000000l | SYS_getppid) : "rcx", "r11", "memory"); printf("  %ld\n", r));
    T("around: a signal in the middle, call repeated", int q[2]; pipe(q); struct sigaction a = {.sa_handler = quiet, .sa_flags = SA_RESTART}; sigaction(SIGUSR1, &a, 0); pid_t me = getpid(); if (!fork()) { usleep(50000); kill(me, SIGUSR1); usleep(50000); write(q[1], "x", 1); _exit(0); } ONLY(SYS_getppid, ERR(1)); char b; P(read(q[0], &b, 1)); P(got));
    T("around: give the signal handler's place away", struct sigaction a = {.sa_sigaction = sys, .sa_flags = SA_SIGINFO | SA_RESETHAND}; sigaction(SIGSYS, &a, 0); ONLY(SYS_getppid, SECCOMP_RET_TRAP); P(getppid()); P(getppid()));
    T("around: a filter that takes itself off", ONLY(SYS_seccomp, ERR(1)); P(ONLY(SYS_getppid, OK)); P(prctl(PR_SET_SECCOMP, 0)); P(prctl(PR_SET_NO_NEW_PRIVS, 0, 0, 0, 0)); seccomp_line());
    return 0;
}
