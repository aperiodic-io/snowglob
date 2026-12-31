// Signal-driven I/O (issue #221): with O_ASYNC or FIOASYNC on, the owner set with F_SETOWN gets SIGIO when a pipe or a socket
// becomes readable or writable, as plain SIGIO or, after F_SETSIG(SIGIO), with the descriptor and the reason. nginx's master
// asks for it on the socket pair of each worker and does not start a worker when it is refused.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile int n, code, sfd;
static volatile long band;

static void on_io(int s, siginfo_t *i, void *u) {
    (void)s, (void)u;
    n++;
    code = i->si_code;
    sfd = i->si_fd;
    band = i->si_band;
}

// What came since the last look: how many, and of the last one its code, descriptor and band.
static void seen(const char *what) {
    printf("%s: n=%d", what, n);
    if (n)
        printf(" code=%d fd=%d band=%#lx", code, code == SI_KERNEL ? 0 : sfd, band);
    printf("\n");
    n = code = sfd = 0;
    band = 0;
}

static void owned(int fd) {
    fcntl(fd, F_SETOWN, getpid());
}

static int told[2], back[2];
static void *waits(void *a) {
    (void)a;
    sigset_t s;
    siginfo_t i;
    sigemptyset(&s);
    sigaddset(&s, SIGIO);
    // Says who it is, and waits until it is told to look: the main thread has SIGIO blocked, so it can only come here.
    pid_t me = gettid();
    write(back[1], &me, sizeof me);
    char c;
    read(told[0], &c, 1);
    struct timespec t = {5, 0};
    int r = sigtimedwait(&s, &i, &t);
    printf("thread: %s code=%d\n", r == SIGIO ? "SIGIO" : "nothing", r == SIGIO ? i.si_code : 0);
    return 0;
}

int main(void) {
    struct sigaction sa = {0};
    sa.sa_sigaction = on_io;
    sa.sa_flags = SA_SIGINFO;
    sigaction(SIGIO, &sa, 0);
    setvbuf(stdout, 0, _IONBF, 0);
    char b[256];
    int on = 1, off = 0;

    // A pipe: who reads hears of each write, who writes of each read.
    int p[2];
    pipe(p);
    owned(p[0]);
    printf("F_SETFL O_ASYNC: %d\n", fcntl(p[0], F_SETFL, O_ASYNC));
    printf("F_GETFL O_ASYNC: %d\n", !!(fcntl(p[0], F_GETFL) & O_ASYNC));
    write(p[1], "x", 1);
    seen("write, reader async");
    read(p[0], b, 1);
    seen("read, writer not async");
    printf("F_SETSIG SIGIO: %d\n", fcntl(p[0], F_SETSIG, SIGIO));
    printf("F_GETSIG: %d\n", fcntl(p[0], F_GETSIG));
    write(p[1], "xy", 2);
    seen("write, F_SETSIG");
    owned(p[1]);
    printf("FIOASYNC on writer: %d\n", ioctl(p[1], FIOASYNC, &on));
    fcntl(p[1], F_SETSIG, SIGIO);
    read(p[0], b, 1);
    seen("read, both async");
    read(p[0], b, 1);
    seen("read the last byte");
    fcntl(p[0], F_SETFL, O_ASYNC | O_NONBLOCK);
    printf("read empty: %zd\n", read(p[0], b, 1));
    seen("read empty, nonblocking");
    printf("FIOASYNC off: %d\n", ioctl(p[0], FIOASYNC, &off));
    printf("F_GETFL O_ASYNC: %d\n", !!(fcntl(p[0], F_GETFL) & O_ASYNC));
    write(p[1], "x", 1);
    seen("write, reader off");
    read(p[0], b, 1);
    seen("read, writer still on");
    printf("FIOASYNC off again: %d\n", ioctl(p[0], FIOASYNC, &off));
    // A write that finds the pipe full tells the readers too, once for each call.
    fcntl(p[0], F_SETFL, O_ASYNC | O_NONBLOCK);
    fcntl(p[1], F_SETFL, O_NONBLOCK);
    int writes = 0;
    while (write(p[1], b, sizeof b) > 0)
        writes++;
    n = 0;
    printf("filled after %d writes: %s\n", writes, strerrorname_np(errno));
    printf("write to a full pipe: n=%d\n", (write(p[1], b, 1), n));
    n = 0;
    while (read(p[0], b, sizeof b) > 0)
        ;
    n = 0;
    fcntl(p[1], F_SETFL, 0);
    fcntl(p[0], F_SETFL, O_ASYNC);
    fcntl(p[1], F_SETFL, 0);
    close(p[1]);
    seen("the last writer closes");
    fcntl(p[0], F_SETOWN, 0);
    close(p[0]);

    // Nobody is told when the owner is 0.
    pipe(p);
    fcntl(p[0], F_SETFL, O_ASYNC);
    write(p[1], "x", 1);
    seen("owner 0");
    close(p[0]);
    close(p[1]);

    // A socket pair: data for the one that is async; room only after a send found none.
    int sv[2];
    socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
    owned(sv[0]);
    fcntl(sv[0], F_SETSIG, SIGIO);
    printf("socket F_SETFL O_ASYNC: %d\n", fcntl(sv[0], F_SETFL, O_ASYNC));
    send(sv[1], "x", 1, 0);
    seen("send to the async end");
    owned(sv[1]);
    fcntl(sv[1], F_SETSIG, SIGIO);
    ioctl(sv[1], FIOASYNC, &on);
    recv(sv[0], b, 1, 0);
    seen("recv, the sender had room");
    fcntl(sv[0], F_SETFL, O_ASYNC | O_NONBLOCK);
    fcntl(sv[1], F_SETFL, O_ASYNC | O_NONBLOCK);
    int sent = 0;
    while (send(sv[1], b, sizeof b, 0) > 0)
        sent++;
    printf("filled: %s\n", errno == EAGAIN ? "EAGAIN" : strerror(errno));
    n = 0;
    while (recv(sv[0], b, sizeof b, 0) > 0)
        ;
    printf("drained: n>0 %d, last code=%d fd=%d band=%#lx\n", n > 0, code, sfd == sv[1], band);
    n = 0;
    close(sv[0]);
    seen("the partner closes");
    close(sv[1]);

    // A datagram pair.
    socketpair(AF_UNIX, SOCK_DGRAM, 0, sv);
    owned(sv[0]);
    fcntl(sv[0], F_SETFL, O_ASYNC);
    send(sv[1], "x", 1, 0);
    seen("datagram");
    close(sv[0]);
    close(sv[1]);

    // A listening socket hears of a connection.
    int l = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    socklen_t al = sizeof a;
    bind(l, (void *)&a, sizeof a);
    listen(l, 4);
    getsockname(l, (void *)&a, &al);
    owned(l);
    fcntl(l, F_SETSIG, SIGIO);
    fcntl(l, F_SETFL, O_ASYNC);
    int c = socket(AF_INET, SOCK_STREAM, 0);
    connect(c, (void *)&a, sizeof a);
    usleep(100000);
    seen("a connection to the listener");
    int acc = accept(l, 0, 0);
    owned(acc);
    fcntl(acc, F_SETFL, O_ASYNC);
    write(c, "x", 1);
    usleep(100000);
    seen("TCP data");
    close(acc);
    close(c);
    close(l);

    // Opened with O_ASYNC: Linux keeps the flag and nobody is told (open(2), BUGS), also after F_SETFL with the same flags.
    char fifo[64];
    snprintf(fifo, sizeof fifo, "/dev/shm/sigio-%d", getpid());
    mkfifo(fifo, 0600);
    int f = open(fifo, O_RDWR | O_ASYNC);
    owned(f);
    printf("fifo opened O_ASYNC: F_GETFL O_ASYNC %d\n", !!(fcntl(f, F_GETFL) & O_ASYNC));
    write(f, "x", 1);
    seen("fifo opened O_ASYNC, write");
    fcntl(f, F_SETFL, O_ASYNC);
    write(f, "x", 1);
    seen("fifo, F_SETFL with the same flags");
    fcntl(f, F_SETFL, 0);
    fcntl(f, F_SETFL, O_ASYNC);
    write(f, "x", 1);
    seen("fifo, off and on again");
    close(f);
    unlink(fifo);

    // F_SETFL leaves O_ASYNC alone on what has no signal-driven I/O on Linux, and FIOASYNC is ENOTTY where it would change it.
    int e = eventfd(0, 0);
    owned(e);
    printf("eventfd F_SETFL O_ASYNC: %d\n", fcntl(e, F_SETFL, O_ASYNC));
    printf("eventfd F_GETFL O_ASYNC: %d\n", !!(fcntl(e, F_GETFL) & O_ASYNC));
    uint64_t one = 1;
    write(e, &one, 8);
    seen("eventfd write");
    errno = 0;
    int r = ioctl(e, FIOASYNC, &on);
    printf("eventfd FIOASYNC on: %d %s\n", r, strerrorname_np(errno));
    printf("eventfd FIOASYNC off: %d\n", ioctl(e, FIOASYNC, &off));
    close(e);
    // Where open(2) could set it: a regular file opened with O_ASYNC keeps it, and turning it off says ENOTTY.
    char reg[64];
    snprintf(reg, sizeof reg, "/dev/shm/sigio-reg-%d", getpid());
    int g = open(reg, O_RDWR | O_CREAT | O_ASYNC, 0600);
    printf("file opened O_ASYNC: F_GETFL O_ASYNC %d\n", !!(fcntl(g, F_GETFL) & O_ASYNC));
    errno = 0;
    r = ioctl(g, FIOASYNC, &off);
    printf("file FIOASYNC off: %d %s\n", r, strerrorname_np(errno));
    printf("file F_SETFL 0: %d\n", fcntl(g, F_SETFL, 0));
    printf("file F_GETFL O_ASYNC: %d\n", !!(fcntl(g, F_GETFL) & O_ASYNC));
    close(g);
    unlink(reg);

    // The owner is a process group, of its own: a child in it gets one too.
    setpgid(0, 0);
    int go[2];
    pipe(go);
    pipe(p);
    sigset_t io;
    sigemptyset(&io);
    sigaddset(&io, SIGIO);
    pid_t kid = fork();
    if (kid == 0) {
        sigprocmask(SIG_BLOCK, &io, 0);
        write(go[1], "r", 1);
        siginfo_t i;
        struct timespec t = {5, 0};
        int r = sigtimedwait(&io, &i, &t);
        printf("child: %s code=%d\n", r == SIGIO ? "SIGIO" : "nothing", r == SIGIO ? i.si_code : 0);
        _exit(0);
    }
    read(go[0], b, 1);
    fcntl(p[0], F_SETOWN, -getpgrp());
    fcntl(p[0], F_SETFL, O_ASYNC);
    write(p[1], "x", 1);
    waitpid(kid, 0, 0);
    seen("group, parent");
    close(p[0]);
    close(p[1]);

    // The owner is a thread: it alone is told.
    pthread_t th;
    sigprocmask(SIG_BLOCK, &io, 0);
    pipe(told);
    pipe(back);
    pthread_create(&th, 0, waits, 0);
    pipe(p);
    struct f_owner_ex o = {F_OWNER_TID, 0};
    read(back[0], &o.pid, sizeof o.pid);
    printf("F_SETOWN_EX thread: %d\n", fcntl(p[0], F_SETOWN_EX, &o));
    fcntl(p[0], F_SETFL, O_ASYNC);
    write(p[1], "x", 1);
    write(told[1], "t", 1);
    pthread_join(th, 0);
    sigset_t pend;
    sigpending(&pend);
    printf("main thread has one pending: %d\n", sigismember(&pend, SIGIO));
    return 0;
}
