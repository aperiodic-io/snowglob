// O_ASYNC and F_SETSIG are refused openly: the signal they promise never comes, so the calls that would set it up
// must not succeed (issue #221). On Linux they succeed and the signal arrives; here they are refused with an errno.
// F_SETOWN, F_GETOWN, F_SETOWN_EX and F_GETOWN_EX still work: they record and return who would be told, and glibc
// implements F_GETOWN with F_GETOWN_EX. F_GETSIG returns 0, the default, as on Linux when F_SETSIG was never called.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <unistd.h>

static void say(const char *what, long r) {
    int e = errno;
    printf("%s: %ld %s\n", what, r, r < 0 ? strerrorname_np(e) : "ok");
}

int main(void) {
    int p[2], sv[2], on = 1;
    struct f_owner_ex o;

    errno = 0;
    say("open O_ASYNC", open("/t", O_RDONLY | O_ASYNC));

    pipe(p);
    errno = 0;
    say("F_SETFL O_ASYNC pipe", fcntl(p[0], F_SETFL, O_ASYNC));
    errno = 0;
    say("FIOASYNC pipe on", ioctl(p[0], FIOASYNC, &on));
    errno = 0;
    say("F_SETSIG pipe", fcntl(p[0], F_SETSIG, SIGUSR1));

    socketpair(AF_UNIX, SOCK_STREAM, 0, sv);
    errno = 0;
    say("F_SETFL O_ASYNC socket", fcntl(sv[0], F_SETFL, O_ASYNC));
    errno = 0;
    say("FIOASYNC socket on", ioctl(sv[0], FIOASYNC, &on));
    errno = 0;
    say("F_SETSIG socket", fcntl(sv[0], F_SETSIG, SIGUSR1));

    // What only records or returns a value still works.
    errno = 0;
    say("F_SETOWN pipe", fcntl(p[0], F_SETOWN, getpid()));
    printf("F_GETOWN pipe is me: %d\n", fcntl(p[0], F_GETOWN) == getpid());
    o.type = F_OWNER_PID;
    o.pid = getpid();
    errno = 0;
    say("F_SETOWN_EX pipe", fcntl(p[0], F_SETOWN_EX, &o));
    memset(&o, 0, sizeof(o));
    fcntl(p[0], F_GETOWN_EX, &o);
    printf("F_GETOWN_EX pipe: type %d is me %d\n", o.type, o.pid == getpid());
    printf("F_GETSIG pipe: %ld\n", fcntl(p[0], F_GETSIG));

    // Other F_SETFL flags are unaffected, and O_ASYNC is not among the flags kept.
    errno = 0;
    say("F_SETFL O_NONBLOCK pipe", fcntl(p[0], F_SETFL, O_NONBLOCK));
    long fl = fcntl(p[0], F_GETFL);
    printf("F_GETFL pipe: O_NONBLOCK %d O_ASYNC %d\n", !!(fl & O_NONBLOCK), !!(fl & O_ASYNC));
    return 0;
}
