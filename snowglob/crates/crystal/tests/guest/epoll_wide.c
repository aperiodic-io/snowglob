// Five sets in a chain with nothing in the last, each held K times (by dup) by the one before: K^4 ways down and no file whose
// paths could be limited. Every call on them must look at each set once, not once for each way to it.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <unistd.h>

#define K 100

int main(void) {
    int s[5], p[2];
    struct epoll_event ev = {.events = EPOLLIN}, out;
    for (int i = 0; i < 5; i++) s[i] = epoll_create1(0);
    for (int i = 3; i >= 0; i--)
        for (int j = 0; j < K; j++)
            if (epoll_ctl(s[i], EPOLL_CTL_ADD, dup(s[i + 1]), &ev)) { printf("link: %s\n", strerrorname_np(errno)); return 1; }
    printf("built\n");
    struct pollfd f = {.fd = s[0], .events = POLLIN};
    printf("poll %d\n", poll(&f, 1, 0));
    printf("wait %d\n", epoll_wait(s[0], &out, 1, 20));
    if (pipe(p)) return 1;
    int r = epoll_ctl(s[4], EPOLL_CTL_ADD, p[0], &ev);
    printf("pipe below: %s\n", r ? strerrorname_np(errno) : "ok");
    // Its own input, straight in the first set, ends the wait.
    printf("input: %d\n", epoll_ctl(s[0], EPOLL_CTL_ADD, 0, &ev));
    fflush(stdout);
    printf("woken %d\n", epoll_wait(s[0], &out, 1, -1));
    r = epoll_ctl(s[4], EPOLL_CTL_ADD, p[0], &ev);
    printf("pipe below, read back: %s\n", r ? strerrorname_np(errno) : "ok");
}
