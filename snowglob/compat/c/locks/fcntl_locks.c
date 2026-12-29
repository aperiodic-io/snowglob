// POSIX record locks: conflicts, ranges, F_GETLK, release on close, deadlock detection, F_SETLKW
#include "t.h"
static int lk(int fd, int cmd, int type, long start, long len) { struct flock f = {.l_type = type, .l_whence = SEEK_SET, .l_start = start, .l_len = len}; return fcntl(fd, cmd, &f); }
static void who(int fd, long start, long len, pid_t holder) { struct flock f = {.l_type = F_WRLCK, .l_whence = SEEK_SET, .l_start = start, .l_len = len}; int r = fcntl(fd, F_GETLK, &f); out("getlk %ld+%ld: %d %s", start, len, r, f.l_type == F_UNLCK ? "free\n" : f.l_type == F_RDLCK ? "read" : "write"); if (f.l_type != F_UNLCK) out(" %ld+%ld holder %s\n", (long)f.l_start, (long)f.l_len, f.l_pid == holder ? "right" : "WRONG"); }
int main(void) {
    int fd = MUST(open("f", O_CREAT | O_RDWR, 0644)); MUST(ftruncate(fd, 100)); pid_t me = getpid(); gate g = gate_new(), h = gate_new();
    R(lk(fd, F_SETLK, F_WRLCK, 10, 10)); R(lk(fd, F_SETLK, F_RDLCK, 50, 0)); pid_t p = MUST(fork());
    if (!p) { R(lk(fd, F_SETLK, F_WRLCK, 15, 1)); R(lk(fd, F_SETLK, F_WRLCK, 20, 5)); R(lk(fd, F_SETLK, F_RDLCK, 60, 5)); R(lk(fd, F_SETLK, F_WRLCK, 60, 5)); who(fd, 0, 0, me); who(fd, 0, 10, me); who(fd, 70, 1, me); post(g); await(h); who(fd, 0, 50, me); post(g); R(lk(fd, F_SETLKW, F_WRLCK, 10, 2)); who(fd, 0, 0, me); _exit(0); }
    await(g); R(lk(fd, F_SETLK, F_WRLCK, 22, 1)); R(lk(fd, F_SETLK, F_UNLCK, 14, 2)); post(h); await(g); ms(20); int d = MUST(open("f", O_RDONLY)); close(d); reap("child", p);
    p = MUST(fork()); if (!p) { who(fd, 0, 0, me); _exit(0); } reap("after close of another descriptor", p); R(lk(fd, F_SETLK, F_WRLCK, 0, 0)); R(lk(fd, F_SETLK, F_RDLCK, 5, 5)); p = MUST(fork()); if (!p) { who(fd, 0, 100, me); who(fd, 5, 5, me); who(fd, 10, 5, me); _exit(0); } reap("split", p); R(lk(fd, F_SETLK, F_UNLCK, 0, 0));
    p = MUST(fork()); if (!p) { MUST(lk(fd, F_SETLK, F_WRLCK, 1, 1)); post(g); await(h); int r = lk(fd, F_SETLKW, F_WRLCK, 0, 1); _exit(r ? 1 : 0); } await(g); MUST(lk(fd, F_SETLK, F_WRLCK, 0, 1)); post(h); ms(50); R(lk(fd, F_SETLKW, F_WRLCK, 1, 1)); R(lk(fd, F_SETLK, F_UNLCK, 0, 1)); reap("other side", p);
    int ro = MUST(open("f", O_RDONLY)); R(lk(ro, F_SETLK, F_WRLCK, 0, 1)); R(lk(ro, F_SETLK, F_RDLCK, 0, 1)); R(lk(fd, F_SETLK, F_WRLCK, -1, 1)); R(lk(fd, F_SETLK, 77, 0, 1)); R(lk(999, F_SETLK, F_RDLCK, 0, 1)); R(lockf(fd, F_TLOCK, 10));
    return 0;
}
