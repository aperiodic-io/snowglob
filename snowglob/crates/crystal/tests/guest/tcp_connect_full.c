// A blocking TCP connect to a listener whose accept queue is full. Linux sends the SYN and drops it at the listener: the socket is
// in SYN_SENT and polls as nothing (no POLLOUT, no POLLHUP) until a later SYN finds room, a second or so after accept made some.
// snowglob's socket stood as a fresh one meanwhile, POLLOUT|POLLHUP (the random sequences of tests/native/sockets, seed 29761193).
// Then each way the wait ends: accept makes room; the listener is closed (the next SYN gets a RST); SO_SNDTIMEO ends it
// (EINPROGRESS, and the connection goes on); a signal interrupts it (EINTR, and it goes on; with SA_RESTART it waits on);
// shutdown ends it (ECONNRESET); a process that waits there on a socket it shares is killed (and it goes on), or on one of its own
// (and it goes with it). Where the connection goes on, what a connect and poll say once it had time to be made.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <sched.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/wait.h>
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
// A listener with room for one and one in its queue already, and a client socket.
static void full(void) {
    l = socket(AF_INET, SOCK_STREAM, 0);
    to = (struct sockaddr_in){.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t n = sizeof to;
    if (bind(l, (void *)&to, sizeof to) || listen(l, 0) || getsockname(l, (void *)&to, &n)) printf("setup: %s\n", strerrorname_np(errno));
    first = socket(AF_INET, SOCK_STREAM, 0);
    if (connect(first, (void *)&to, sizeof to)) printf("first: %s\n", strerrorname_np(errno));
    waiter = socket(AF_INET, SOCK_STREAM, 0);
}
// The same, and a thread that waits to connect to it.
static void wait_at_full(const char *what, int timeo_ms) {
    full();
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

// A child process waits to connect on the same socket, and is killed; `also`: a thread of ours waits there too, and a signal ends
// its wait after that; `ends`: a thread of the child's waits, and the child ends (exit_group) with it. Before the fix the socket
// counted the child's call as waiting for good: it polled as nothing and a connect that may not wait heard EALREADY, whatever came.
static void *child_dial(void *x) {
    (void)x;
    connect(waiter, (void *)&to, sizeof to);
    return 0;
}
static void killed(const char *what, int also, int ends) {
    full();
    pid_t p = fork();
    if (!p) {
        if (ends) {
            pthread_t c;
            pthread_create(&c, 0, child_dial, 0);
            usleep(600000);
            _exit(0);
        }
        connect(waiter, (void *)&to, sizeof to);
        _exit(0);
    }
    done = err = 0;
    if (also) pthread_create(&t, 0, dial, 0);
    usleep(300000);
    printf("%s: poll 0x%x", what, mask(waiter));
    if (!ends) kill(p, SIGKILL);
    waitpid(p, 0, 0);
    printf(", gone");
    if (also) {
        usleep(300000);
        printf(", poll 0x%x", mask(waiter));
        pthread_kill(t, SIGUSR1);
        then("a signal to the thread");
        pthread_join(t, 0);
    }
    int a = accept(l, 0, 0);
    usleep(2500000);
    int b = accept4(l, 0, 0, SOCK_NONBLOCK);
    printf("; room made: poll 0x%x, the listener has it: %s", mask(waiter), call(b));
    close(a), close(b);
    int f = fcntl(waiter, F_GETFL);
    fcntl(waiter, F_SETFL, f | O_NONBLOCK);
    printf(", a connect that may not wait: %s", call(connect(waiter, (void *)&to, sizeof to)));
    printf(", and again: %s, poll 0x%x\n", call(connect(waiter, (void *)&to, sizeof to)), mask(waiter));
    close(l), close(waiter), close(first);
}

// A child with a socket of its own waits to connect there and is killed (`how` 1: a thread of it waits, and the child exits; 2: it
// has sent the socket over a socketpair of its own, which goes with it). Linux's socket closes in SYN_SENT and the listener gets
// nothing; at first the fix above let such a socket in just before it went. 3: it sent the socket over a socketpair that we have
// too, so the socket is on its way to us, and goes on.
static int pair[2] = {-1, -1};
static void *own_dial(void *x) {
    int w = socket(AF_INET, SOCK_STREAM, 0);
    if (x) {
        int q[2] = {pair[0], pair[1]};
        char c[CMSG_SPACE(sizeof(int))] = {0}, b = 'x';
        struct iovec v = {&b, 1};
        struct msghdr h = {.msg_iov = &v, .msg_iovlen = 1, .msg_control = c, .msg_controllen = sizeof c};
        struct cmsghdr *m = CMSG_FIRSTHDR(&h);
        m->cmsg_level = SOL_SOCKET, m->cmsg_type = SCM_RIGHTS, m->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(m), &w, sizeof w);
        if ((q[0] < 0 && socketpair(AF_UNIX, SOCK_STREAM, 0, q)) || sendmsg(q[1], &h, 0) != 1) printf("sendmsg: %s\n", strerrorname_np(errno));
    }
    connect(w, (void *)&to, sizeof to);
    return 0;
}
// Once Linux's next SYN had time to find the room that accept makes: has the listener another connection?
static void another(const char *what, int us) {
    int a = accept(l, 0, 0);
    usleep(us);
    int f = fcntl(l, F_GETFL);
    fcntl(l, F_SETFL, f | O_NONBLOCK);
    int b = accept(l, 0, 0);
    printf("%s: the listener has another: %s\n", what, call(b));
    close(a), close(b), close(l), close(first);
}
static void own(const char *what, int how) {
    full();
    close(waiter);
    if (how == 3) socketpair(AF_UNIX, SOCK_STREAM, 0, pair);
    pid_t p = fork();
    if (!p) {
        pthread_t c;
        if (how == 1) {
            pthread_create(&c, 0, own_dial, 0);
            usleep(200000);
            _exit(0);
        }
        own_dial(how >= 2 ? "" : 0);
        _exit(0);
    }
    if (how != 1) {
        usleep(300000);
        kill(p, SIGKILL);
    }
    waitpid(p, 0, 0);
    another(what, how == 3 ? 2500000 : 1200000);
    if (how == 3) close(pair[0]), close(pair[1]), pair[0] = pair[1] = -1;
}
// A child process that shares our descriptor table (clone with CLONE_FILES; and CLONE_VM, as LeakSanitizer's tracer does: snowglob
// refuses CLONE_FILES to a process without it) waits to connect on a socket of it and is killed: the socket stays ours, and Linux's
// SYN_SENT goes on and connects.
static int files_dial(void *x) {
    (void)x;
    connect(waiter, (void *)&to, sizeof to);
    return 0;
}
static void shared_table(const char *what) {
    static char stack[1 << 16];
    full();
    pid_t p = clone(files_dial, stack + sizeof stack, CLONE_VM | CLONE_FILES | CLONE_UNTRACED | SIGCHLD, 0);
    if (p < 0) {
        printf("%s: clone: %s\n", what, strerrorname_np(errno));
        return;
    }
    usleep(300000);
    kill(p, SIGKILL);
    waitpid(p, 0, 0);
    int w = waiter;
    another(what, 2500000);
    close(w);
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

    killed("killed", 0, 0);
    killed("killed, and a thread too", 1, 0);
    killed("a thread of a process that ends", 0, 1);
    own("a socket of its own, killed", 0);
    own("a socket of its own, and the process ends", 1);
    own("a socket of its own, on its way in a socketpair of the process, killed", 2);
    own("a socket on its way to us, killed", 3);
    shared_table("a table shared with a child that is killed");
    return 0;
}
