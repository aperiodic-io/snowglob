#include "t.h"

struct mmsg_arg {
    int fd;
    struct mmsghdr m[2];
    struct iovec iov[2];
    char b[2][2];
    long r;
    int e;
};

static void *mmsg_wait(void *p) {
    struct mmsg_arg *a = p;
    for (int i = 0; i < 2; i++) {
        a->iov[i].iov_base = a->b[i];
        a->iov[i].iov_len = 1;
        a->m[i].msg_hdr.msg_iov = &a->iov[i];
        a->m[i].msg_hdr.msg_iovlen = 1;
    }
    errno = 0;
    a->r = syscall(SYS_recvmmsg, a->fd, a->m, 2, MSG_WAITFORONE, 0);
    a->e = errno;
    return 0;
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    int old[2], new[2];
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, old));
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, new));
    int keep = dup(old[0]);
    struct mmsg_arg a = {.fd = old[0]};
    pthread_t t;
    P(pthread_create(&t, 0, mmsg_wait, &a));
    usleep(100000);
    P(dup2(new[0], old[0]));
    P(write(new[1], "N", 1));
    P(write(old[1], "O", 1));
    P(pthread_join(t, 0));
    printf("recvmmsg = %ld %s %u %c %u %c\n", a.r, a.r < 0 ? strerrorname_np(a.e) : "", a.m[0].msg_len, a.b[0][0], a.m[1].msg_len, a.b[1][0]);
    close(keep);
    close(old[0]);
    close(old[1]);
    close(new[0]);
    close(new[1]);
    return 0;
}
