// What of signal-driven I/O is refused here, openly, where Linux has it (issue #221). F_SETSIG takes 0 and SIGIO: Linux queues
// another signal once for each event and falls back to plain SIGIO when the queue is full, which isn't done here. Terminals and
// their masters, and inotify, would be told on Linux; turning it on for them is refused with EINVAL rather than kept without
// the signal. A flag that open(2) set stays, as on Linux, and turning it off is no error.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <unistd.h>

static void say(const char *what, long r) {
    int e = errno;
    printf("%s: %ld %s\n", what, r, r < 0 ? strerrorname_np(e) : "ok");
    errno = 0;
}

int main(void) {
    int p[2], on = 1, off = 0;
    pipe(p);
    say("F_SETSIG SIGUSR1", fcntl(p[0], F_SETSIG, SIGUSR1));
    say("F_SETSIG SIGRTMIN", fcntl(p[0], F_SETSIG, SIGRTMIN));
    say("F_SETSIG 65", fcntl(p[0], F_SETSIG, 65));
    say("F_SETSIG SIGIO", fcntl(p[0], F_SETSIG, SIGIO));
    printf("F_GETSIG: %d\n", fcntl(p[0], F_GETSIG));
    say("F_SETSIG 0", fcntl(p[0], F_SETSIG, 0));
    printf("F_GETSIG: %d\n", fcntl(p[0], F_GETSIG));

    int m = posix_openpt(O_RDWR | O_NOCTTY);
    say("pty master F_SETFL O_ASYNC", fcntl(m, F_SETFL, O_ASYNC));
    say("pty master FIOASYNC on", ioctl(m, FIOASYNC, &on));
    say("pty master FIOASYNC off", ioctl(m, FIOASYNC, &off));
    printf("pty master F_GETFL O_ASYNC: %d\n", !!(fcntl(m, F_GETFL) & O_ASYNC));
    grantpt(m);
    unlockpt(m);
    int s = open(ptsname(m), O_RDWR | O_NOCTTY | O_ASYNC);
    printf("pty opened O_ASYNC: F_GETFL O_ASYNC %d\n", !!(fcntl(s, F_GETFL) & O_ASYNC));
    say("pty F_SETFL without O_ASYNC", fcntl(s, F_SETFL, 0));
    say("pty FIOASYNC off", ioctl(s, FIOASYNC, &off));
    say("pty F_SETFL O_ASYNC", fcntl(s, F_SETFL, O_ASYNC));
    say("pty FIOASYNC on, the flag set", ioctl(s, FIOASYNC, &on));

    int n = inotify_init1(0);
    say("inotify F_SETFL O_ASYNC", fcntl(n, F_SETFL, O_ASYNC));
    say("inotify FIOASYNC on", ioctl(n, FIOASYNC, &on));
    printf("inotify F_GETFL O_ASYNC: %d\n", !!(fcntl(n, F_GETFL) & O_ASYNC));
    return 0;
}
