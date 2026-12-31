// A receive, a send and a poll that wait on a message queue hold it: closing the descriptor, unlinking the queue and giving
// the number to another file changes nothing for the sleeping call. Run here and on Linux.
#include "t.h"
#include <mqueue.h>

static struct call {
    int fd;
    long r;
    int e;
    char b[16];
} c;

static volatile int sleeper;
/* Until the thread that named itself sleeps: a fixed pause isn't enough on a loaded host. */
static void until_asleep(void) {
    char path[64], s[128];
    for (char state = 0; state != 'S';) {
        usleep(10000);
        if (!sleeper) continue;
        snprintf(path, sizeof path, "/proc/self/task/%d/stat", sleeper);
        int fd = open(path, O_RDONLY);
        long n = read(fd, s, sizeof s - 1);
        close(fd);
        if (n <= 0) continue;
        s[n] = 0;
        state = strrchr(s, ')')[2];
    }
}

static void *receive(void *p) {
    sleeper = gettid();
    errno = 0;
    c.r = mq_receive(c.fd, c.b, sizeof c.b, 0);
    c.e = errno;
    return p;
}
static void *send_more(void *p) {
    sleeper = gettid();
    errno = 0;
    c.r = mq_send(c.fd, "second", 7, 0);
    c.e = errno;
    return p;
}
static void *poll_it(void *p) {
    struct pollfd q = {c.fd, POLLIN, 0};
    errno = 0;
    sleeper = gettid();
    c.r = poll(&q, 1, -1);
    c.e = errno;
    snprintf(c.b, sizeof c.b, "%d", q.revents);
    return p;
}

/* Another thread sleeps in `call` on one descriptor of a queue, which is then closed; the other one wakes it. */
static void one(const char *what, void *(*call)(void *), int full) {
    struct mq_attr a = {.mq_maxmsg = 1, .mq_msgsize = 16};
    char name[32];
    snprintf(name, sizeof name, "/fdmq%d", getpid());
    int q = mq_open(name, O_CREAT | O_RDWR, 0600, &a), other = mq_open(name, O_RDWR);
    P(mq_unlink(name));
    if (full) P(mq_send(other, "first", 6, 0));
    memset(&c, 0, sizeof c);
    c.fd = q;
    sleeper = 0;
    pthread_t t;
    pthread_create(&t, 0, call, 0);
    until_asleep();
    printf("asleep: %d\n", pthread_tryjoin_np(t, 0) == EBUSY);
    close(q);
    int n = open("/dev/null", O_RDWR);
    printf("number reused: %d\n", n == q);
    char b[16] = "";
    if (full)
        P(mq_receive(other, b, sizeof b, 0));
    else
        P(mq_send(other, "hello", 6, 0));
    pthread_join(t, 0);
    printf("%s: %ld %s %s\n", what, c.r, c.r < 0 ? strerrorname_np(c.e) : "", c.b);
    if (full) {
        long got = mq_receive(other, b, sizeof b, 0);
        printf("arrived: %ld %s\n", got, b);
    }
    close(n);
    close(other);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    alarm(10);
    one("receive", receive, 0);
    one("send", send_more, 1);
    one("poll", poll_it, 0);
    return 0;
}
