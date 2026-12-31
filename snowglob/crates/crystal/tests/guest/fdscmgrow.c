#include "t.h"
/* A sender sleeps with 253 descriptors in its control message, and another thread writes other numbers there between its wakeups. The
 * call keeps the files it began with, and no more: a machine saved while it sleeps can be read again. */
static int s[2]; static char body[1 << 20]; static union { char b[CMSG_SPACE(253 * 4)]; struct cmsghdr h; } c; static long r;
static void *snd(void *a) {
    struct iovec v = {body, sizeof body};
    struct msghdr m = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c.b, .msg_controllen = sizeof c.b};
    r = sendmsg(s[0], &m, 0);
    return a;
}
static void fill(int from) { int *f = (int *)CMSG_DATA(&c.h); for (int i = 0; i < 253; i++) f[i] = from + i; }
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    static char b[65536];
    int z = open("/dev/null", O_RDONLY), top = 0;
    while (top < 1000) top = dup(z);
    socketpair(AF_UNIX, SOCK_STREAM, 0, s);
    c.h.cmsg_level = SOL_SOCKET; c.h.cmsg_type = SCM_RIGHTS; c.h.cmsg_len = CMSG_LEN(253 * 4);
    fill(10);
    pthread_t t; pthread_create(&t, 0, snd, 0);
    usleep(50000);
    long got = 0;
    for (int k = 1; k < 4; k++) { fill(10 + 253 * k > 747 ? 747 : 10 + 253 * k); got += read(s[1], b, sizeof b); usleep(50000); }
    printf("asleep\n");
    usleep(300000);
    while (got < (long)sizeof body) { long n = read(s[1], b, sizeof b); if (n <= 0) break; got += n; }
    pthread_join(t, 0);
    printf("sent %ld got %ld\n", r, got);
}
