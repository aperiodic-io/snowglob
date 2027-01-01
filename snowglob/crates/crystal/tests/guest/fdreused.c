#include "t.h"
/* A descriptor closed and given out again while a thread sleeps on it: the sleeper stays with the old open file. */
static int s[2];
static char buf[100];
static long n;
static int err, tid;
/* Wait until the thread that stored its number in `tid` sleeps: no pause is long enough on a slow host. Before, a pause of 200 ms
 * was taken for it, and a thread that came to recv only after the close read the new connection or got EBADF. */
static void asleep(void) {
    char p[64], x[512];
    while (!__atomic_load_n(&tid, __ATOMIC_SEQ_CST)) usleep(1000);
    snprintf(p, sizeof p, "/proc/self/task/%d/stat", tid);
    for (int seen = 0; seen < 3;) {
        usleep(2000);
        int f = open(p, O_RDONLY), k = read(f, x, sizeof x - 1);
        close(f);
        char *q = k > 0 ? (x[k] = 0, strrchr(x, ')')) : 0;
        seen = q && q[2] == 'S' ? seen + 1 : 0;
    }
}
static void *sleeper(void *a) {
    __atomic_store_n(&tid, (int)syscall(SYS_gettid), __ATOMIC_SEQ_CST);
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
    asleep();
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
