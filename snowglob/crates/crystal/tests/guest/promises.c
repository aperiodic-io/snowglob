// Calls that are answered yes and must then have their effect, as on Linux: each in a child of its own, one line each, what was
// answered and what came of it. They were compared before only by a prototype script. SO_ATTACH_FILTER, which that script
// tried as well, is refused here (ENOPROTOOPT) where Linux takes it: a refusal, not a yes without effect.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "yes"; }
#define T(name, ...) do { printf("%s: ", name); fflush(stdout); pid_t _k = fork(); if (_k < 0) return 9; if (!_k) { alarm(8); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_k, &_s, 0); if (WIFSIGNALED(_s)) printf("killed by signal %d", WTERMSIG(_s)); puts(""); } while (0)
#define R(x) printf("%s; ", er(x))
#define E(what, x) printf("%s: %s; ", what, er(x))
#define V(what, x) printf("%s: %ld; ", what, (long)(x))
static void burn(double s) {
    struct timespec a, b;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &a);
    do clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &b);
    while (b.tv_sec - a.tv_sec + (b.tv_nsec - a.tv_nsec) / 1e9 < s);
}
static int rl(int r, rlim_t a, rlim_t b) { struct rlimit l = {a, b}; return setrlimit(r, &l); }
static int wr(const char *f, const char *s) {
    int d = open(f, O_WRONLY);
    if (d < 0) return -1;
    int r = write(d, s, strlen(s)), e = errno;
    close(d);
    errno = e;
    return r;
}
int main(void) {
    setbuf(stdout, 0);
    T("RLIMIT_NPROC as a user", setgid(1000); setuid(1000); R(rl(RLIMIT_NPROC, 0, 0)); pid_t k = fork(); if (!k) _exit(0); E("fork", k));
    T("RLIMIT_CPU 1 s", signal(SIGXCPU, SIG_DFL); R(rl(RLIMIT_CPU, 1, 1)); burn(2.5); printf("still running"));
    T("RLIMIT_MEMLOCK as a user", setuid(1000); R(rl(RLIMIT_MEMLOCK, 0, 0)); E("mlock", mlock(&(char){0}, 1)));
    T("RLIMIT_SIGPENDING", sigset_t s; sigemptyset(&s); sigaddset(&s, SIGRTMIN); sigprocmask(SIG_BLOCK, &s, 0); setuid(1000);
      R(rl(RLIMIT_SIGPENDING, 0, 0)); union sigval v = {0}; E("sigqueue", sigqueue(getpid(), SIGRTMIN, v)));
    T("madvise DONTFORK", char *p = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); R(madvise(p, 4096, MADV_DONTFORK));
      pid_t k = fork(); if (!k) { p[0] = 1; _exit(0); } int s; wait(&s); V("child killed", WIFSIGNALED(s)); V("by", WTERMSIG(s)));
    T("setgroups and uid_map of our own", E("setgroups", wr("/proc/self/setgroups", "deny")); E("uid_map", wr("/proc/self/uid_map", "0 0 1")));
    return 0;
}
