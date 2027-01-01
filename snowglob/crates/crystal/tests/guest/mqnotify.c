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
static void rd(int nl, const char *what) {
    unsigned char b[64];
    int n = recv(nl, b, sizeof b, 0), same = 1;
    for (int i = 0; i < n - 1; i++) same &= b[i] == i + 1;
    printf("%s: recv %d %s", what, n, n < 0 ? strerrorname_np(errno) : "");
    if (n > 0) printf("cookie %d last %d", same, b[n - 1]);
    printf("\n");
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
    // The cookie is read first: a bad one is EFAULT whatever the descriptors are.
    int fds[] = {nl, -1, 9999, pfd[0], uv[0], q};
    for (int i = 0; i < 6; i++) {
        raw.sigev_signo = fds[i]; raw.sigev_value.sival_ptr = (void *)8;
        printf("descriptor %d, bad cookie: ", i); P(RAWNOTIFY(q, &raw));
        printf("descriptor %d, bad cookie, bad queue: ", i); P(RAWNOTIFY(9998, &raw));
        raw.sigev_value.sival_ptr = cookie;
        printf("descriptor %d, bad queue: ", i); P(RAWNOTIFY(9998, &raw));
    }
    close(pfd[0]); close(pfd[1]); close(uv[0]); close(uv[1]);
    // Other kinds of descriptor: an O_PATH one is none (EBADF, as for the queue), the others are no socket.
    struct sockaddr_un sun = {.sun_family = AF_UNIX, .sun_path = "/tmp/mqnotify.sock"};
    unlink(sun.sun_path);
    int bound = socket(AF_UNIX, SOCK_DGRAM, 0);
    bind(bound, (struct sockaddr *)&sun, sizeof sun);
    int kinds[] = {open("/", O_PATH), open("/proc/self/exe", O_PATH), open(sun.sun_path, O_PATH), epoll_create1(0),
                   eventfd(0, 0), -1, open("/proc/self/exe", O_RDONLY)};
    int closed = kinds[5] = dup(0);
    close(closed);
    const char *names[] = {"O_PATH of a folder", "O_PATH of a file", "O_PATH of a socket", "epoll", "eventfd", "closed", "a file"};
    for (int i = 0; i < 7; i++) {
        raw.sigev_signo = kinds[i];
        printf("%s: ", names[i]); P(RAWNOTIFY(q, &raw));
        printf("%s, as the queue: ", names[i]); P(RAWNOTIFY(kinds[i], 0));
        if (kinds[i] != closed) close(kinds[i]);
    }
    close(bound); unlink(sun.sun_path);
    // Removing the registration sends the cookie with 2: by mq_notify(NULL), by the owner's close, by the owner's exit.
    for (int i = 0; i < 32; i++) cookie[i] = i + 1;
    raw.sigev_signo = nl;
    tv.tv_sec = 0; tv.tv_usec = 200000;
    setsockopt(nl, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    P(RAWNOTIFY(q, &raw)); P(RAWNOTIFY(q, 0)); rd(nl, "removed");
    P(RAWNOTIFY(q, 0)); rd(nl, "removed again");
    P(RAWNOTIFY(q, &raw)); P(mq_close(q)); rd(nl, "closed");
    q = mq_open("/n_b", O_RDWR | O_NONBLOCK);
    P(RAWNOTIFY(q, &raw));
    KID(close(q); RAWNOTIFY(q, 0));
    rd(nl, "a child that closes");
    KID(mq_send(q, "c", 1, 0));
    rd(nl, "a child that sends");
    P(mq_receive(q, buf, 16, &pr));
    KID(P(RAWNOTIFY(q, &raw)));
    rd(nl, "a child that exits");
    // A socket closed is not told, nor the one that takes its place.
    P(RAWNOTIFY(q, &raw)); P(close(nl));
    nl = socket(AF_NETLINK, SOCK_RAW, 0);
    setsockopt(nl, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    P(mq_send(q, "y", 1, 0)); rd(nl, "in its place");
    P(mq_receive(q, buf, 16, &pr));
    close(nl);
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
