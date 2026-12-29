// raw clone: shared memory and descriptors, termination signal, __WALL
#include "t.h"
static volatile int shared;
static int fn(void *a) { shared = 5; close(*(int *)a); return 9; }
int main(void) {
    pid_t p;
    static char stk[65536] __attribute__((aligned(16)));
    int fd = MUST(open("/dev/null", O_RDONLY));
    p = E(clone(fn, stk + sizeof stk, CLONE_VM | CLONE_FILES | SIGCHLD, &fd));
    reap("clone vm+files", p); R(shared); R(fcntl(fd, F_GETFD));
    shared = 0; fd = MUST(open("/dev/null", O_RDONLY));
    p = MUST(clone(fn, stk + sizeof stk, SIGCHLD, &fd));
    reap("clone plain", p); R(shared); R(fcntl(fd, F_GETFD));
    p = MUST(clone(fn, stk + sizeof stk, 0, &fd));
    int st; R(waitpid(p, &st, 0)); OK(waitpid(p, &st, __WALL) == p); wstat("clone without SIGCHLD", st);
    return 0;
}
