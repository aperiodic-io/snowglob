// Somebody sleeps on an epoll that is itself in an epoll, in poll or in select. Meanwhile another thread puts a pipe into the inner
// one, or arms one that is in there, and then data comes. Java's virtual threads wait this way: unwoken, a server accepts and never answers.
#include "own.h"
#include <sys/select.h>
static int inner, how, got; static double woken;
static void *sleeper(void *a) {
    if (how == 0) {
        struct epoll_event e = {EPOLLIN | EPOLLONESHOT}; int o = epoll_create1(0);
        epoll_ctl(o, EPOLL_CTL_ADD, inner, &e); got = epoll_wait(o, &e, 1, 2000); close(o);
    } else if (how == 1) {
        struct pollfd p = {inner, POLLIN}; got = poll(&p, 1, 2000);
    } else {
        fd_set s; FD_ZERO(&s); FD_SET(inner, &s); struct timeval t = {2, 0}; got = select(inner + 1, &s, 0, 0, &t);
    }
    woken = now(); return 0;
}
int main() {
    const char *names[] = {"epoll", "poll", "select"};
    for (how = 0; how < 3; how++) for (int before = 0; before < 2; before++) {
        int p[2]; CHECK(!pipe(p), "pipe"); inner = epoll_create1(0);
        struct epoll_event e = {0};
        if (before) CHECK(!epoll_ctl(inner, EPOLL_CTL_ADD, p[0], &e), "add");
        pthread_t t; pthread_create(&t, 0, sleeper, 0); usleep(200000);
        e.events = EPOLLIN | EPOLLONESHOT;
        CHECK(!epoll_ctl(inner, before ? EPOLL_CTL_MOD : EPOLL_CTL_ADD, p[0], &e), "arm");
        usleep(100000); double at = now(); if (write(p[1], "x", 1) != 1) return 2;
        pthread_join(t, 0);
        CHECK(got == 1 && woken - at < 1, "%s, %s later: %d, %.0f ms after the data", names[how], before ? "armed" : "added", got, (woken - at) * 1000);
        close(p[0]); close(p[1]); close(inner);
    }
    DONE();
}
