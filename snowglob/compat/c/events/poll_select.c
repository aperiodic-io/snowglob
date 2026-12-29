// poll, ppoll, select, pselect on pipes, files, closed and bad descriptors; timeouts; signal masks
#include "t.h"
#include <poll.h>
#include <sys/select.h>
static volatile int hits; static void h(int s) { hits++; }
static const char *ev(int e) { static char b[99]; b[0] = 0; if (e & POLLIN) strcat(b, "IN "); if (e & POLLOUT) strcat(b, "OUT "); if (e & POLLERR) strcat(b, "ERR "); if (e & POLLHUP) strcat(b, "HUP "); if (e & POLLNVAL) strcat(b, "NVAL "); return b; }
int main(void) {
    int p[2], q[2]; char c; MUST(pipe(p)); MUST(pipe(q)); int f = MUST(open("f", O_CREAT | O_RDWR, 0644));
    struct pollfd a[5] = {{p[0], POLLIN}, {p[1], POLLOUT}, {f, POLLIN | POLLOUT}, {-1, POLLIN}, {999, POLLIN}};
    R(poll(a, 5, 0)); for (int i = 0; i < 5; i++) out("%d: %s\n", i, ev(a[i].revents));
    MUST(write(p[1], "x", 1)); R(poll(a, 1, -1)); out("%s\n", ev(a[0].revents)); close(p[1]); R(poll(a, 1, 0)); out("%s\n", ev(a[0].revents)); read(p[0], &c, 1); R(poll(a, 1, 0)); out("%s\n", ev(a[0].revents));
    MUST(pipe(p)); close(p[0]); a[0] = (struct pollfd){p[1], POLLOUT}; R(poll(a, 1, 0)); out("%s\n", ev(a[0].revents));
    a[0] = (struct pollfd){q[0], POLLIN}; long long t = now_ms(); R(poll(a, 1, 30)); OK(now_ms() - t >= 29); R(poll(0, 0, 10)); R(poll((void *)8, 1, 0)); static struct pollfd big[2000]; R(poll(big, 2000, 0));
    pid_t k = MUST(fork()); if (!k) { ms(20); wr(q[1], "y", 1); _exit(0); } R(poll(a, 1, 5000)); reap("writer", k); read(q[0], &c, 1);
    fd_set r, w; FD_ZERO(&r); FD_ZERO(&w); FD_SET(q[0], &r); FD_SET(q[1], &w); struct timeval tv = {0, 0}; R(select(20, &r, &w, 0, &tv)); R(FD_ISSET(q[0], &r) != 0); R(FD_ISSET(q[1], &w) != 0);
    FD_ZERO(&r); FD_SET(q[0], &r); tv.tv_usec = 20000; R(select(20, &r, 0, 0, &tv)); R(tv.tv_usec); R(FD_ISSET(q[0], &r) != 0); FD_SET(900, &r); R(select(901, &r, 0, 0, &tv)); R(select(-1, 0, 0, 0, &tv));
    signal(SIGUSR1, h); sigset_t b, o; sigemptyset(&b); sigaddset(&b, SIGUSR1); sigprocmask(SIG_BLOCK, &b, &o); raise(SIGUSR1); R(hits); a[0] = (struct pollfd){q[0], POLLIN}; struct timespec ts = {5, 0};
    R(ppoll(a, 1, &ts, &o)); R(hits); raise(SIGUSR1); FD_ZERO(&r); FD_SET(q[0], &r); R(pselect(20, &r, 0, 0, &ts, &o)); R(hits); ts = (struct timespec){0, 0}; R(ppoll(a, 1, &ts, 0));
    return 0;
}
