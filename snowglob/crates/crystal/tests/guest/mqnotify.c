// mq_notify with SIGEV_THREAD: glibc builds it on a netlink socket, with the socket's number in sigev_signo and a
// 32-byte cookie in sigev_value.sival_ptr. The kernel sends the cookie to the socket when a message arrives at an empty
// queue. Also SIGEV_THREAD_ID, refused with EINVAL as on Linux, and /proc/sys/fs/mqueue.
#include "t.h"
#include <mqueue.h>
#include <linux/netlink.h>
#define RAWNOTIFY(q, n) syscall(SYS_mq_notify, q, n)
#define KID(...) do { fflush(stdout); pid_t _p = fork(); if (!_p) { alarm(5); __VA_ARGS__; fflush(stdout); _exit(0); } int _s; waitpid(_p, &_s, 0); printf("kid: %s %d\n", WIFSIGNALED(_s) ? "signal" : "exit", WIFSIGNALED(_s) ? WTERMSIG(_s) : WEXITSTATUS(_s)); } while (0)
static mqd_t mk(const char *n, int fl) {
    struct mq_attr a = {.mq_maxmsg = 4, .mq_msgsize = 16};
    mq_unlink(n);
    return mq_open(n, fl | O_CREAT, 0600, &a);
}
static volatile int hits;
static volatile int got_val;
static void on_thread(union sigval v) { hits++; got_val = v.sival_int; }
int main(void) {
    char buf[64]; unsigned pr;
    puts("== SIGEV_THREAD through glibc");
    mqd_t q = mk("/n_a", O_RDWR | O_NONBLOCK);
    P(q >= 0);
    struct sigevent ev = {.sigev_notify = SIGEV_THREAD, .sigev_notify_function = on_thread};
    ev.sigev_value.sival_int = 77;
    P(mq_notify(q, &ev));
    P(mq_notify(q, &ev));
    hits = 0; got_val = 0;
    P(mq_send(q, "x", 1, 0));
    for (int i = 0; i < 100 && !hits; i++) usleep(10000);
    printf("hits %d val %d\n", hits, got_val);
    P(mq_receive(q, buf, 16, &pr));
    // One shot: the next message tells nobody.
    P(mq_send(q, "y", 1, 0));
    usleep(50000);
    printf("hits after second %d\n", hits);
    P(mq_receive(q, buf, 16, &pr));
    // Register again, then unregister.
    P(mq_notify(q, &ev));
    P(mq_notify(q, 0));
    P(mq_send(q, "z", 1, 0));
    usleep(50000);
    printf("hits after unregister %d\n", hits);
    P(mq_receive(q, buf, 16, &pr));
    mq_close(q); mq_unlink("/n_a");
    puts("== raw SIGEV_THREAD with a netlink socket");
    q = mk("/n_b", O_RDWR | O_NONBLOCK);
    int nl = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, 0);
    P(nl >= 0);
    struct sigevent raw;
    memset(&raw, 0, sizeof raw);
    raw.sigev_notify = 2;
    raw.sigev_signo = nl;
    char cookie[32]; memset(cookie, 0, sizeof cookie); cookie[31] = 1;
    raw.sigev_value.sival_ptr = cookie;
    P(RAWNOTIFY(q, &raw));
    P(mq_send(q, "x", 1, 0));
    char rb[64];
    struct timeval tv = {.tv_sec = 1, .tv_usec = 0};
    setsockopt(nl, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    int n = recv(nl, rb, sizeof rb, MSG_NOSIGNAL);
    printf("recv %d last %d\n", n, n > 0 ? (unsigned char)rb[n - 1] : -1);
    P(mq_receive(q, buf, 16, &pr));
    // A descriptor that is not a socket.
    int pfd[2]; P(pipe(pfd) == 0);
    memset(&raw, 0, sizeof raw);
    raw.sigev_notify = 2; raw.sigev_signo = pfd[0]; raw.sigev_value.sival_ptr = cookie;
    P(RAWNOTIFY(q, &raw));
    // A socket that is not netlink.
    int uv[2]; P(socketpair(AF_UNIX, SOCK_DGRAM, 0, uv) == 0);
    raw.sigev_signo = uv[0];
    P(RAWNOTIFY(q, &raw));
    close(pfd[0]); close(pfd[1]); close(uv[0]); close(uv[1]); close(nl);
    mq_close(q); mq_unlink("/n_b");
    puts("== SIGEV_THREAD_ID raw");
    q = mk("/n_c", O_RDWR | O_NONBLOCK);
    struct sigevent th = {.sigev_notify = 4, .sigev_signo = SIGUSR1};
    ((int *)&th)[4] = gettid();
    P(RAWNOTIFY(q, &th));
    mq_close(q); mq_unlink("/n_c");
    puts("== /proc/sys/fs/mqueue");
    const char *files[] = {"msg_max", "msgsize_max", "queues_max"};
    for (int i = 0; i < 3; i++) {
        char path[64]; sprintf(path, "/proc/sys/fs/mqueue/%s", files[i]);
        int f = open(path, O_RDONLY);
        printf("open %s = %d ", files[i], f);
        if (f >= 0) {
            char b[32] = ""; int r = read(f, b, 31);
            printf("read %d %s", r, b);
            close(f);
        } else printf("%s", strerrorname_np(errno));
        printf("\n");
    }
    return 0;
}
