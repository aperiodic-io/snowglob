// Issue #218, the news an edge-triggered outer set is told of through an inner set: on Linux it is each event on an item of
// the inner set that its interest takes, while the inner set has something ready. Not a change that the count of the ready
// items makes look the same, and not a read, which is no event for an item that waits to read.
#include "t.h"
#include <mqueue.h>

static int sets(int depth, int *inner) {
    int in = epoll_create1(0), top = in;
    struct epoll_event ev = {.events = EPOLLIN};
    for (int d = 1; d < depth; d++) {
        int mid = epoll_create1(0);
        epoll_ctl(mid, EPOLL_CTL_ADD, top, &ev);
        top = mid;
    }
    int outer = epoll_create1(0);
    ev.events = EPOLLIN | EPOLLET;
    epoll_ctl(outer, EPOLL_CTL_ADD, top, &ev);
    *inner = in;
    return outer;
}

static void watch(int set, int fd, unsigned events) {
    struct epoll_event ev = {.events = events};
    if (epoll_ctl(set, EPOLL_CTL_ADD, fd, &ev)) printf("ctl %s\n", strerrorname_np(errno));
}

static int look(int outer) {
    struct epoll_event out[4];
    return epoll_wait(outer, out, 4, 0);
}

static void put(int fd) {
    if (write(fd, "x", 1) != 1) printf("write %s\n", strerrorname_np(errno));
}
static void take(int fd) {
    char c;
    if (read(fd, &c, 1) != 1) printf("read %s\n", strerrorname_np(errno));
}

int main(void) {
    for (int depth = 1; depth <= 3; depth++) {
        int a[2], b[2], inner;
        if (pipe(a) || pipe(b)) return 1;

        // One ready item gives way to another that was as often written: new to Linux.
        int outer = sets(depth, &inner);
        watch(inner, a[0], EPOLLIN);
        watch(inner, b[0], EPOLLIN);
        put(a[1]);
        printf("%d first: %d\n", depth, look(outer));
        take(a[0]);
        put(b[1]);
        printf("%d another: %d\n", depth, look(outer));
        take(b[0]);
        printf("%d none: %d\n", depth, look(outer));

        // Two are ready and told of; one is read empty. No event on Linux.
        put(a[1]);
        put(b[1]);
        printf("%d both: %d\n", depth, look(outer));
        take(b[0]);
        printf("%d one read: %d\n", depth, look(outer));
        put(a[1]);
        printf("%d written again: %d\n", depth, look(outer));
        take(a[0]);
        take(a[0]);
        close(outer);
        close(inner);

        // Waiting to write: a write to the pipe is news to its reader, not to its writer.
        outer = sets(depth, &inner);
        watch(inner, b[1], EPOLLOUT);
        printf("%d writable: %d\n", depth, look(outer));
        put(b[1]);
        printf("%d after a write: %d\n", depth, look(outer));
        close(outer);
        close(inner);

        // A socket: written by its peer twice, and read once in between.
        int s[2];
        if (socketpair(AF_UNIX, SOCK_STREAM, 0, s)) return 1;
        outer = sets(depth, &inner);
        watch(inner, s[0], EPOLLIN);
        put(s[1]);
        printf("%d sock: %d\n", depth, look(outer));
        put(s[1]);
        take(s[0]);
        printf("%d sock again: %d\n", depth, look(outer));
        close(outer);
        close(inner);
        close(s[0]);
        close(s[1]);
        close(a[0]);
        close(a[1]);
        close(b[0]);
        close(b[1]);
    }

    // The edge in the middle: a level-triggered set watches a set that watches the inner one with EPOLLET. The middle set is
    // ready while it has news it did not tell in a wait of its own.
    int p[2];
    if (pipe(p)) return 1;
    int inner = epoll_create1(0), middle = epoll_create1(0), top = epoll_create1(0);
    watch(inner, p[0], EPOLLIN);
    watch(middle, inner, EPOLLIN | EPOLLET);
    watch(top, middle, EPOLLIN);
    put(p[1]);
    int t1 = look(top), t2 = look(top);
    printf("middle: %d %d\n", t1, t2);
    int m1 = look(middle), t3 = look(top);
    printf("middle told: %d, then %d\n", m1, t3);
    put(p[1]);
    int t4 = look(top), m2 = look(middle);
    printf("middle again: %d %d\n", t4, m2);
    int t5 = look(top), m3 = look(middle);
    printf("middle nothing new: %d %d\n", t5, m3);
    close(top);
    close(middle);
    close(inner);
    close(p[0]);
    close(p[1]);

    for (int depth = 1; depth <= 3; depth++) {
        // A pipe drained and closed, and a new one in its place, written once: news.
        int a[2], b[2], inner;
        if (pipe(a)) return 1;
        int outer = sets(depth, &inner);
        watch(inner, a[0], EPOLLIN);
        put(a[1]);
        printf("%d old pipe: %d\n", depth, look(outer));
        take(a[0]);
        close(a[1]);
        close(a[0]);
        if (pipe(b)) return 1;
        watch(inner, b[0], EPOLLIN);
        printf("%d new pipe: %d\n", depth, look(outer));
        put(b[1]);
        printf("%d new pipe written: %d\n", depth, look(outer));

        // Another item added that is not ready, taken away, and added when it is.
        int c[2];
        if (pipe(c)) return 1;
        watch(inner, c[0], EPOLLIN);
        printf("%d added, not ready: %d\n", depth, look(outer));
        struct epoll_event ev = {0};
        epoll_ctl(inner, EPOLL_CTL_DEL, c[0], &ev);
        printf("%d taken away: %d\n", depth, look(outer));
        put(c[1]);
        watch(inner, c[0], EPOLLIN);
        printf("%d added, ready: %d\n", depth, look(outer));
        close(outer);
        close(inner);
        close(b[0]);
        close(b[1]);
        close(c[0]);
        close(c[1]);

        // A read from a pipe that had room is no news to who waits to write.
        if (pipe(a)) return 1;
        outer = sets(depth, &inner);
        watch(inner, a[1], EPOLLOUT);
        put(a[1]);
        put(a[1]);
        printf("%d out: %d\n", depth, look(outer));
        take(a[0]);
        printf("%d out after a read: %d\n", depth, look(outer));
        close(outer);
        close(inner);
        close(a[0]);
        close(a[1]);

        // A signalfd: a signal, read, and the same signal again.
        sigset_t set;
        sigemptyset(&set);
        sigaddset(&set, SIGUSR1);
        sigprocmask(SIG_BLOCK, &set, NULL);
        int sfd = signalfd(-1, &set, SFD_NONBLOCK);
        outer = sets(depth, &inner);
        watch(inner, sfd, EPOLLIN);
        for (int i = 0; i < 3; i++) {
            struct signalfd_siginfo si;
            raise(SIGUSR1);
            printf("%d signal %d: %d\n", depth, i, look(outer));
            if (read(sfd, &si, sizeof si) != sizeof si) printf("signalfd read %s\n", strerrorname_np(errno));
        }
        close(outer);
        close(inner);
        close(sfd);

        // A POSIX message queue: sent to, and sent to again without a receive, then after one.
        struct mq_attr at = {.mq_maxmsg = 8, .mq_msgsize = 8};
        mq_unlink("/epoll_et_nested_news");
        mqd_t q = mq_open("/epoll_et_nested_news", O_RDWR | O_CREAT | O_NONBLOCK, 0600, &at);
        if (q < 0) { printf("mq_open %s\n", strerrorname_np(errno)); return 1; }
        outer = sets(depth, &inner);
        watch(inner, q, EPOLLIN);
        char m[8] = "x";
        for (int i = 0; i < 3; i++) {
            mq_send(q, m, 1, 0);
            printf("%d mq %d: %d\n", depth, i, look(outer));
            mq_send(q, m, 1, 0);
            printf("%d mq %d more: %d\n", depth, i, look(outer));
            mq_receive(q, m, 8, NULL);
            mq_receive(q, m, 8, NULL);
        }
        close(outer);
        close(inner);
        mq_close(q);
        mq_unlink("/epoll_et_nested_news");
    }
    return 0;
}
