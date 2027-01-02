// A client waits in a blocking connect for room in the queue of an AF_UNIX listener, and the server shuts the listener down.
// Linux wakes only who polls the listener: the client waits on until the listener is closed, and then hears ECONNREFUSED.
// snowglob woke the client at the shutdown and refused it there (the night's random sequences, seed 1798851898, where the
// listener itself was the one that waited). Who polls the listener is woken, and hears POLLHUP once both directions are shut.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static struct sockaddr_un name;
static socklen_t len;
static volatile int done, err, polled, revents;
static int waiter, l;

static const char *said(void) {
    static char b[64];
    if (!done) return "asleep";
    snprintf(b, sizeof b, "%s", err ? strerrorname_np(err) : "ok");
    return b;
}
static void *dial(void *x) {
    (void)x;
    err = connect(waiter, (void *)&name, len) ? errno : 0;
    done = 1;
    return 0;
}
static void *look(void *x) {
    (void)x;
    struct pollfd p = {.fd = l, .events = POLLOUT};
    poll(&p, 1, 1000);
    revents = p.revents;
    polled = 1;
    return 0;
}
static void run(int how, int k) {
    name = (struct sockaddr_un){.sun_family = AF_UNIX};
    snprintf(name.sun_path + 1, sizeof name.sun_path - 1, "uls-%d-%d", getpid(), k);
    len = offsetof(struct sockaddr_un, sun_path) + 1 + strlen(name.sun_path + 1);
    l = socket(AF_UNIX, SOCK_STREAM, 0);
    if (bind(l, (void *)&name, len) || listen(l, 0)) { printf("setup: %s\n", strerrorname_np(errno)); return; }
    // The queue is full with one that was not accepted.
    int first = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0);
    printf("%s: first connect: %s", how == SHUT_RD ? "SHUT_RD" : how == SHUT_WR ? "SHUT_WR" : "SHUT_RDWR",
           connect(first, (void *)&name, len) ? strerrorname_np(errno) : "ok");
    waiter = socket(AF_UNIX, SOCK_STREAM, 0);
    done = err = polled = revents = 0;
    pthread_t t, p;
    pthread_create(&t, 0, dial, 0);
    pthread_create(&p, 0, look, 0);
    usleep(200000);
    printf("; before: %s", said());
    printf("; shutdown: %s", shutdown(l, how) ? strerrorname_np(errno) : "ok");
    usleep(300000);
    printf("; after it: %s", said());
    printf("; a poll for POLLOUT %s", polled ? "was woken" : "sleeps");
    if (polled) printf(" with 0x%x", revents);
    // Nobody else holds the listener when it is closed: a poll that sleeps ends after its second.
    pthread_join(p, 0);
    close(l);
    usleep(300000);
    printf("; after close: %s\n", said());
    pthread_join(t, 0);
    close(first);
    close(waiter);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    int k = 0;
    for (int how = SHUT_RD; how <= SHUT_RDWR; how++) run(how, k++);
    return 0;
}
