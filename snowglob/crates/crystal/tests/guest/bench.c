/* Kernel paths in a loop; the host times each phase between the marks written to stderr. */
#include "t.h"
#define PHASE(name, n, body) do { write(2, name, strlen(name)); long _n = (long)(n) * (only && !strcmp(only, name) ? 20 : 1); for (long i = 0; i < _n; i++) { body; } char _m[32]; write(2, _m, sprintf(_m, "/%ld\n", _n)); } while (0)
static void h(int s) {}
static void *spin(void *a) { return a; }
static char *only;
int main(int c, char **v) {
    only = v[1];
    static char b[4096]; int p[2], q[2], st; pipe(p); pipe(q); struct stat s; int z = open("/tmp/f", O_RDWR | O_CREAT, 0600); write(z, b, 4096);
    PHASE("getppid", 200000, syscall(SYS_getppid));
    PHASE("clock_gettime", 100000, struct timespec t; clock_gettime(1, &t));
    PHASE("pread 8", 100000, pread(z, b, 8, 0));
    PHASE("pread 4k", 100000, pread(z, b, 4096, 0));
    PHASE("pwrite 4k", 100000, pwrite(z, b, 4096, 0));
    PHASE("stat", 100000, stat("/tmp/f", &s));
    PHASE("open+close", 50000, close(open("/tmp/f", O_RDONLY)));
    PHASE("pipe self", 100000, write(p[1], b, 1); read(p[0], b, 1));
    if (!fork()) { while (read(p[0], b, 1) == 1) write(q[1], b, 1); _exit(0); }
    PHASE("ping-pong", 50000, write(p[1], b, 1); read(q[0], b, 1));
    int e = epoll_create1(0); struct epoll_event ev = {EPOLLIN}; for (int i = 0; i < 1; i++) epoll_ctl(e, EPOLL_CTL_ADD, q[0], &ev);
    PHASE("epoll_wait 0", 100000, epoll_wait(e, &ev, 1, 0));
    signal(SIGUSR1, h); PHASE("signal", 50000, raise(SIGUSR1));
    PHASE("mmap+touch+unmap", 50000, char *m = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); *m = 1; munmap(m, 4096));
    { char *m = mmap(0, 256 << 20, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); PHASE("first touch", 20000, m[i % 65536 * 4096] = 1); PHASE("tlb miss", 200000, *(volatile char *)(m + (i * 257 % 20000) * 4096)); munmap(m, 256 << 20); }
    PHASE("fork+exit+wait", 5000, if (!fork()) _exit(0); wait(&st));
    PHASE("thread", 5000, pthread_t t; pthread_create(&t, 0, spin, 0); pthread_join(t, 0));
    { char *a[] = {"/bin/true", 0}; PHASE("fork+exec", 1000, if (!vfork()) { execv("/true", a); _exit(1); } wait(&st)); }
    PHASE("futex wake", 100000, syscall(SYS_futex, b, 1, 1, 0, 0, 0));
}
