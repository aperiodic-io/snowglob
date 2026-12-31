#include "t.h"

struct poll_arg {
    struct pollfd p;
    long r;
    int e;
};

struct select_arg {
    int fd;
    fd_set set[3];
    long r;
    int e;
    int isset[3];
};

static void *poll_wait(void *p) {
    struct poll_arg *a = p;
    errno = 0;
    a->r = poll(&a->p, 1, -1);
    a->e = errno;
    return 0;
}

static void *select_wait(void *p) {
    struct select_arg *a = p;
    for (int i = 0; i < 3; i++) {
        FD_ZERO(&a->set[i]);
        FD_SET(a->fd, &a->set[i]);
    }
    errno = 0;
    a->r = select(a->fd + 1, &a->set[0], &a->set[1], &a->set[2], 0);
    a->e = errno;
    for (int i = 0; i < 3; i++) a->isset[i] = FD_ISSET(a->fd, &a->set[i]);
    return 0;
}

static void poll_replaced(void) {
    int old[2], new[2];
    P(pipe(old));
    P(pipe(new));
    int keep = dup(old[0]);
    struct poll_arg a = {.p = {old[0], POLLIN, 0}};
    pthread_t t;
    P(pthread_create(&t, 0, poll_wait, &a));
    usleep(100000);
    P(dup2(new[0], old[0]));
    P(write(new[1], "N", 1));
    P(write(old[1], "O", 1));
    P(pthread_join(t, 0));
    printf("poll replaced = %ld %s %x\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.p.revents);
    close(keep);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    close(new[1]);
}

static void poll_closed(void) {
    int p[2];
    P(pipe(p));
    struct poll_arg a = {.p = {p[0], POLLIN, 0}};
    pthread_t t;
    P(pthread_create(&t, 0, poll_wait, &a));
    usleep(100000);
    P(close(p[0]));
    P(close(p[1]));
    P(pthread_join(t, 0));
    printf("poll closed = %ld %s %x\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.p.revents);
}

static void select_replaced(void) {
    int old[2], new[2];
    P(pipe(old));
    P(pipe(new));
    int keep = dup(old[0]);
    struct select_arg a = {.fd = old[0]};
    pthread_t t;
    P(pthread_create(&t, 0, select_wait, &a));
    usleep(100000);
    P(dup2(new[0], old[0]));
    P(write(new[1], "N", 1));
    P(write(old[1], "O", 1));
    P(pthread_join(t, 0));
    printf("select replaced = %ld %s %d%d%d\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.isset[0], a.isset[1], a.isset[2]);
    close(keep);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    close(new[1]);
}

static void select_closed(void) {
    int p[2];
    P(pipe(p));
    struct select_arg a = {.fd = p[0]};
    pthread_t t;
    P(pthread_create(&t, 0, select_wait, &a));
    usleep(100000);
    P(close(p[0]));
    P(close(p[1]));
    P(pthread_join(t, 0));
    printf("select closed = %ld %s %d%d%d\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.isset[0], a.isset[1], a.isset[2]);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    poll_replaced();
    poll_closed();
    select_replaced();
    select_closed();
    return 0;
}
