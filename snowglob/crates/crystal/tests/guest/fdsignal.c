#include "t.h"

struct recv_arg {
    int fd;
    int len;
    int flags;
    char b[8];
    long r;
    int e;
};

static void handler(int s) {
    (void)s;
}

static void *recv_wait(void *p) {
    struct recv_arg *a = p;
    errno = 0;
    a->r = recv(a->fd, a->b, a->len, a->flags);
    a->e = errno;
    return 0;
}

static void restarted(void) {
    int old[2], new[2];
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, old));
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, new));
    int keep = dup(old[0]);
    struct sigaction sa = {0};
    sa.sa_handler = handler;
    sa.sa_flags = SA_RESTART;
    P(sigaction(SIGUSR1, &sa, 0));
    struct recv_arg a = {.fd = old[0], .len = 1};
    pthread_t t;
    P(pthread_create(&t, 0, recv_wait, &a));
    usleep(100000);
    P(dup2(new[0], old[0]));
    P(pthread_kill(t, SIGUSR1));
    usleep(50000);
    P(write(new[1], "N", 1));
    P(write(old[1], "O", 1));
    P(pthread_join(t, 0));
    printf("restart = %ld %s %c\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.b[0]);
    close(keep);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    close(new[1]);
}

static void partial(void) {
    int old[2], new[2];
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, old));
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, new));
    int keep = dup(old[0]);
    struct sigaction sa = {0};
    sa.sa_handler = handler;
    P(sigaction(SIGUSR1, &sa, 0));
    struct recv_arg a = {.fd = old[0], .len = 4, .flags = MSG_WAITALL};
    pthread_t t;
    P(pthread_create(&t, 0, recv_wait, &a));
    usleep(100000);
    P(write(old[1], "abc", 3));
    usleep(100000);
    P(dup2(new[0], old[0]));
    P(pthread_kill(t, SIGUSR1));
    P(pthread_join(t, 0));
    printf("partial = %ld %s %.4s\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.b);
    close(keep);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    close(new[1]);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    restarted();
    partial();
    return 0;
}
