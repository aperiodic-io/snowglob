#include "t.h"
/* A descriptor closed and given out again while a thread sleeps on it: the sleeper must not get the new connection's data.
   On Linux the sleeper stays with the old file (it holds a reference); here it must at least be refused, not given another
   connection's bytes. */
static int s[2];
static char buf[100];
static long n;
static int err;
static void *sleeper(void *a) {
    errno = 0;
    n = recv(s[0], buf, sizeof buf, 0);
    err = errno;
    return 0;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    signal(SIGPIPE, SIG_IGN);
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, s));
    int fd = s[0];
    pthread_t t;
    P(pthread_create(&t, 0, sleeper, 0));
    usleep(200000);
    P(close(s[0]));
    int u[2];
    P(socketpair(AF_UNIX, SOCK_STREAM, 0, u));
    printf("old fd %d, new fd %d\n", fd, u[0]);
    P(write(u[1], "NEW", 3));
    P(write(s[1], "OLD", 3));
    P(pthread_join(t, 0));
    printf("recv = %ld %s\n", n, n == -1 ? strerrorname_np(err) : "");
    if (n > 0) printf("data = %.10s\n", buf);
    return 0;
}
