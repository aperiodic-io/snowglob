// Who set O_ASYNC on the end of a pipe that is written to gets SIGIO, which ends a program that doesn't expect it, when somebody
// reads, or when splice made a page free; not when the pipe gets another size, though that wakes those who wait for room, nor when
// splice took a part of a page or tee nothing. Run here and on Linux.
#include "t.h"
static int p[2], q[2];
static sigset_t io;
static void told(const char *what, long r) {
    struct timespec no = {0, 0};
    printf("%s: %ld, SIGIO %d\n", what, r, sigtimedwait(&io, 0, &no) == SIGIO);
}
int main(void) {
    static char b[8192];
    setvbuf(stdout, 0, _IONBF, 0);
    sigemptyset(&io), sigaddset(&io, SIGIO);
    sigprocmask(SIG_BLOCK, &io, 0);
    pipe2(p, O_NONBLOCK), pipe2(q, O_NONBLOCK);
    P(fcntl(p[1], F_SETOWN, getpid()));
    P(fcntl(p[1], F_SETFL, O_NONBLOCK | O_ASYNC));
    told("write", write(p[1], b, 8192));
    told("the same size", fcntl(p[1], F_SETPIPE_SZ, 65536));
    told("larger", fcntl(p[1], F_SETPIPE_SZ, 1 << 17));
    told("smaller", fcntl(p[1], F_SETPIPE_SZ, 8192));
    told("too small", fcntl(p[1], F_SETPIPE_SZ, 4096));
    told("larger when full", fcntl(p[1], F_SETPIPE_SZ, 65536));
    told("tee", tee(p[0], q[1], 8192, 0));
    told("splice of a part", splice(p[0], 0, q[1], 0, 100, 0));
    told("splice to the end of a page", splice(p[0], 0, q[1], 0, 3996, 0));
    int f = memfd_create("f", 0);
    told("splice of a part into a file", splice(p[0], 0, f, 0, 100, 0));
    told("read of a part", read(p[0], b, 100));
    told("splice of the rest into a file", splice(p[0], 0, f, 0, 8192, 0));
    told("splice from a file", splice(f, &(loff_t){0}, p[1], 0, 10, 0));
    // And with nothing blocked the program lives.
    sigprocmask(SIG_UNBLOCK, &io, 0);
    P(fcntl(p[1], F_SETPIPE_SZ, 1 << 17));
    return 0;
}
