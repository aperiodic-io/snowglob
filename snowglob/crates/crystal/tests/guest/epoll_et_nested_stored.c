// Issue #218, in a machine stored and read back between the writes: an outer epoll set watching an inner one with EPOLLET
// still reports each new event on the inner set. Waits for a byte on stdin between rounds so the machine can be stored.
#include "t.h"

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

// Set up inner and outer sets for `watch`; the outer watches the inner with EPOLLET. Returns the outer set.
static int setup(int watch) {
    int inner = epoll_create1(0), outer = epoll_create1(0);
    struct epoll_event ev = {.events = EPOLLIN};
    if (epoll_ctl(inner, EPOLL_CTL_ADD, watch, &ev)) { printf("inner ctl %s\n", strerrorname_np(errno)); return -1; }
    ev.events = EPOLLIN | EPOLLET;
    if (epoll_ctl(outer, EPOLL_CTL_ADD, inner, &ev)) { printf("outer ctl %s\n", strerrorname_np(errno)); return -1; }
    return outer;
}

static void wait_stdin(void) {
    char c;
    if (read(0, &c, 1) != 1) printf("stdin %s\n", strerrorname_np(errno));
}

int main(void) {
    struct epoll_event out[4];
    int p[2], s[2], e;
    if (pipe(p)) return 1;
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) return 1;
    e = eventfd(0, EFD_NONBLOCK);
    pipe_w = p[1];
    sock_w = s[1];
    eventfd_f = e;

    int po = setup(p[0]), so = setup(s[0]), eo = setup(e);
    if (po < 0 || so < 0 || eo < 0) return 1;
    printf("ready\n");
    fflush(stdout);

    // Three rounds; between them the machine may be stored and read back.
    for (int i = 0; i < 3; i++) {
        wait_stdin();
        poke_pipe();
        poke_sock();
        poke_eventfd();
        int wp = epoll_wait(po, out, 4, 0);
        int ws = epoll_wait(so, out, 4, 0);
        int we = epoll_wait(eo, out, 4, 0);
        printf("round %d: pipe %d sock %d eventfd %d\n", i, wp, ws, we);
        fflush(stdout);
    }
    return 0;
}
