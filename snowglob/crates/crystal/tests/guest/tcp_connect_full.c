// A blocking TCP connect to a listener whose accept queue is full. Linux sends the SYN and drops it at the listener: the socket is
// in SYN_SENT and polls as nothing (no POLLOUT, no POLLHUP) until a later SYN finds room, a second or so after accept made some.
// snowglob's socket stood as a fresh one meanwhile, POLLOUT|POLLHUP (the random sequences of tests/native/sockets, seed 29761193).
// Then each way the wait ends: accept makes room; the listener is closed (the next SYN gets a RST); SO_SNDTIMEO ends it
// (EINPROGRESS, and the connection goes on); a signal interrupts it (EINTR, and it goes on; with SA_RESTART it waits on);
// shutdown ends it (ECONNRESET). Where the connection goes on, what a connect and poll say once it had time to be made.
#define _GNU_SOURCE
#include <errno.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

static struct sockaddr_in to;
static volatile int done, err;
static int l, first, waiter;
static pthread_t t;

static void nothing(int s) { (void)s; }
static const char *said(void) {
    static char b[64];
    if (!done) return "asleep";
    snprintf(b, sizeof b, "%s", err ? strerrorname_np(err) : "ok");
    return b;
}
static const char *call(int r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
static int mask(int fd) {
    struct pollfd p = {.fd = fd, .events = POLLIN | POLLOUT | POLLPRI | POLLRDHUP};
    poll(&p, 1, 0);
    return p.revents;
}
static void *dial(void *x) {
    (void)x;
    err = connect(waiter, (void *)&to, sizeof to) ? errno : 0;
    done = 1;
    return 0;
}
// A listener with room for one and one in its queue already, and a client that waits to connect to it.
static void wait_at_full(const char *what, int timeo_ms) {
    l = socket(AF_INET, SOCK_STREAM, 0);
    to = (struct sockaddr_in){.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t n = sizeof to;
    if (bind(l, (void *)&to, sizeof to) || listen(l, 0) || getsockname(l, (void *)&to, &n)) printf("setup: %s\n", strerrorname_np(errno));
    first = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(first, (void *)&to, sizeof to)) printf("first: %s\n", strerrorname_np(errno));
    waiter = socket(AF_INET, SOCK_STREAM, 0);
    struct timeval tv = {0, timeo_ms * 1000};
    if (timeo_ms) setsockopt(waiter, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
    done = err = 0;
    pthread_create(&t, 0, dial, 0);
    usleep(300000);
    printf("%s: %s, poll 0x%x, SO_ERROR ", what, said(), mask(waiter));
    int e = -1;
    socklen_t el = sizeof e;
    getsockopt(waiter, SOL_SOCKET, SO_ERROR, &e, &el);
    struct sockaddr_in peer;
    socklen_t pl = sizeof peer;
    printf("%d, getpeername %s", e, call(getpeername(waiter, (void *)&peer, &pl)));
}
static void then(const char *what) {
    usleep(400000);
    printf("; %s: %s", what, said());
}
// Room: once Linux's next SYN had time to find it, the connection is made, and the listener has it.
static void room(void) {
    int a = accept(l, 0, 0);
    usleep(2500000);
    int b = accept4(l, 0, 0, SOCK_NONBLOCK);
    printf("; room made: connect %s, poll 0x%x, the listener has it: %s", said(), mask(waiter), call(b));
    close(a), close(b);
}
static void again(void) {
    printf(", connect again: %s", call(connect(waiter, (void *)&to, sizeof to)));
    printf(", and again: %s, poll 0x%x", call(connect(waiter, (void *)&to, sizeof to)), mask(waiter));
}
static void end(void) {
    close(l);
    printf("\n");
    pthread_join(t, 0);
    close(waiter), close(first);
}

int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction sa = {.sa_handler = nothing}, sr = {.sa_handler = nothing, .sa_flags = SA_RESTART};
    sigaction(SIGUSR1, &sa, 0), sigaction(SIGUSR2, &sr, 0);

    wait_at_full("accept", 0);
    room();
    end();

    wait_at_full("the listener closed", 0);
    close(l);
    usleep(2500000);
    printf("; %s, poll 0x%x", said(), mask(waiter));
    l = -1;
    end();

    wait_at_full("SO_SNDTIMEO 500 ms", 500);
    then("after it");
    room();
    again();
    end();

    wait_at_full("a signal", 0);
    pthread_kill(t, SIGUSR1);
    then("after it");
    room();
    again();
    end();

    wait_at_full("a signal with SA_RESTART", 0);
    pthread_kill(t, SIGUSR2);
    then("after it");
    room();
    end();

    wait_at_full("shutdown", 0);
    printf("; shutdown: %s", call(shutdown(waiter, SHUT_RDWR)));
    then("then the connect");
    printf(", poll 0x%x", mask(waiter));
    end();
    return 0;
}
