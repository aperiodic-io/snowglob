// Issue #218: an outer epoll set watching an inner one with EPOLLET is told of each new event on the inner set, as on Linux,
// not only of the first. Seen with pipes, UNIX sockets and eventfd: write, wait on the outer set, write again without
// draining, wait again; Linux reports each time.
#include "t.h"

// One round: the inner set watches `watch` level-triggered for EPOLLIN, the outer set watches the inner set with EPOLLET.
// `poke` makes news on the watched file three times without draining in between; each must wake the outer set, as on Linux.
static void round(const char *what, int watch, void (*poke)(void)) {
    int inner = epoll_create1(0), outer = epoll_create1(0);
    struct epoll_event ev = {.events = EPOLLIN}, out[4];
    if (epoll_ctl(inner, EPOLL_CTL_ADD, watch, &ev)) { printf("%s: inner ctl %s\n", what, strerrorname_np(errno)); return; }
    ev.events = EPOLLIN | EPOLLET;
    if (epoll_ctl(outer, EPOLL_CTL_ADD, inner, &ev)) { printf("%s: outer ctl %s\n", what, strerrorname_np(errno)); return; }
    int n = 0;
    for (int i = 0; i < 3; i++) {
        poke();
        int w = epoll_wait(outer, out, 4, 0);
        printf("%s %d: %d %x\n", what, i, w, w > 0 ? out[0].events : 0);
        n += w;
    }
    printf("%s total: %d\n", what, n);
    close(outer);
    close(inner);
}

static int pipe_w, sock_w, eventfd_f;

static void poke_pipe(void) {
    if (write(pipe_w, "x", 1) != 1) printf("pipe write %s\n", strerrorname_np(errno));
}
static void poke_sock(void) {
    if (write(sock_w, "x", 1) != 1) printf("sock write %s\n", strerrorname_np(errno));
}
static void poke_eventfd(void) {
    unsigned long one = 1;
    if (write(eventfd_f, &one, 8) != 8) printf("eventfd write %s\n", strerrorname_np(errno));
}

int main(void) {
    int p[2];
    if (pipe(p)) return 1;
    pipe_w = p[1];
    round("pipe", p[0], poke_pipe);
    close(p[0]);
    close(p[1]);

    int s[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) return 1;
    sock_w = s[1];
    round("sock", s[0], poke_sock);
    close(s[0]);
    close(s[1]);

    int e = eventfd(0, EFD_NONBLOCK);
    eventfd_f = e;
    round("eventfd", e, poke_eventfd);
    close(e);

    return 0;
}
