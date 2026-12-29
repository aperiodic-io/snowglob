// epoll: level and edge triggering, ONESHOT, MOD, DEL, closed descriptors, dup, nesting, many events
#include "t.h"
#include <sys/epoll.h>
static int ep; static struct epoll_event e[64];
static void w(const char *s) { int n = epoll_wait(ep, e, 64, 0); out("%s: %d", s, n); for (int i = 0; i < n; i++) out(" [%ld%s%s%s%s]", (long)e[i].data.u64, e[i].events & EPOLLIN ? " in" : "", e[i].events & EPOLLOUT ? " out" : "", e[i].events & EPOLLHUP ? " hup" : "", e[i].events & EPOLLERR ? " err" : ""); out("\n"); }
static int ctl(int op, int fd, unsigned ev, long d) { struct epoll_event x = {.events = ev, .data.u64 = d}; return epoll_ctl(ep, op, fd, &x); }
int main(void) {
    char c; int p[2], q[2]; MUST(pipe(p)); MUST(pipe(q)); ep = MUST(epoll_create1(EPOLL_CLOEXEC)); R(fcntl(ep, F_GETFD));
    R(ctl(EPOLL_CTL_ADD, p[0], EPOLLIN, 1)); R(ctl(EPOLL_CTL_ADD, p[0], EPOLLIN, 1)); w("empty"); MUST(write(p[1], "ab", 2)); w("level"); w("level again"); read(p[0], &c, 1); w("one left"); read(p[0], &c, 1); w("drained");
    R(ctl(EPOLL_CTL_MOD, p[0], EPOLLIN | EPOLLET, 2)); MUST(write(p[1], "ab", 2)); w("edge"); w("edge again"); MUST(write(p[1], "c", 1)); w("edge after more data");
    R(ctl(EPOLL_CTL_MOD, p[0], EPOLLIN | EPOLLONESHOT, 3)); w("oneshot"); w("oneshot again"); R(ctl(EPOLL_CTL_MOD, p[0], EPOLLIN | EPOLLONESHOT, 4)); w("rearmed");
    R(ctl(EPOLL_CTL_ADD, p[1], EPOLLOUT, 5)); w("writable"); R(ctl(EPOLL_CTL_DEL, p[1], 0, 0)); R(ctl(EPOLL_CTL_DEL, p[1], 0, 0)); R(ctl(EPOLL_CTL_MOD, q[0], EPOLLIN, 0)); w("deleted");
    R(ctl(EPOLL_CTL_ADD, 999, EPOLLIN, 0)); int f = MUST(open("f", O_CREAT | O_RDWR, 0644)); R(ctl(EPOLL_CTL_ADD, f, EPOLLIN, 0)); R(ctl(EPOLL_CTL_ADD, ep, EPOLLIN, 0)); R(ctl(77, p[0], 0, 0)); R(epoll_wait(ep, e, 0, 0)); R(epoll_wait(p[0], e, 1, 0));
    R(ctl(EPOLL_CTL_ADD, q[0], EPOLLIN, 6)); close(q[1]); w("hangup"); int d = MUST(dup(q[0])); close(q[0]); w("closed but duplicated"); close(d); w("closed");
    MUST(pipe(q)); R(ctl(EPOLL_CTL_ADD, q[0], EPOLLIN, 7)); int outer = MUST(epoll_create1(0)); struct epoll_event x = {.events = EPOLLIN, .data.u64 = 8}; R(epoll_ctl(outer, EPOLL_CTL_ADD, ep, &x)); R(epoll_wait(outer, e, 9, 0)); MUST(write(q[1], "z", 1)); R(epoll_wait(outer, e, 9, 0));
    pid_t k = MUST(fork()); if (!k) { ms(20); wr(q[1], "y", 1); _exit(0); } read(q[0], &c, 1); R(epoll_wait(ep, e, 9, 5000)); reap("writer", k); read(q[0], &c, 1); long long t = now_ms(); R(epoll_wait(ep, e, 9, 30)); OK(now_ms() - t >= 29);
    // maxevents takes turns: all ready descriptors are reported
    int m = MUST(epoll_create1(0)), seen[20] = {0}, total = 0; for (int i = 0; i < 20; i++) { int z[2]; MUST(pipe(z)); MUST(write(z[1], "x", 1)); x.data.u64 = i; MUST(epoll_ctl(m, EPOLL_CTL_ADD, z[0], &x)); }
    for (int r = 0; r < 4; r++) { int n = epoll_wait(m, e, 5, 0); for (int i = 0; i < n; i++) total += !seen[e[i].data.u64]++; } R(total);
    return 0;
}
