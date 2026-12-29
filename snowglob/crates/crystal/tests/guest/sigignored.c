// At RLIMIT_SIGPENDING a real-time signal that would only be thrown away (ignored, not blocked) is accepted, as on Linux, which drops
// it before it counts; one that would be queued is refused (found by review 3: ours refused both).
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <unistd.h>
static void say(const char *what, long r) { printf("%s: %ld %s\n", what, r, r ? strerrorname_np(errno) : ""); }
int main(void) {
    setbuf(stdout, 0);
    struct rlimit r = {1, 1};
    setrlimit(RLIMIT_SIGPENDING, &r);
    // The limit is the user's: of a user of its own, whatever else of root runs on the host.
    if (setgid(4242) || setuid(4242)) return 1;
    sigset_t m;
    sigemptyset(&m);
    sigaddset(&m, SIGRTMIN + 1);
    sigaddset(&m, SIGRTMIN + 2);
    sigprocmask(SIG_BLOCK, &m, 0);
    signal(SIGRTMIN, SIG_IGN);
    say("fill", syscall(SYS_tgkill, getpid(), gettid(), SIGRTMIN + 1));
    errno = 0;
    say("ignored at the limit", syscall(SYS_tgkill, getpid(), gettid(), SIGRTMIN));
    errno = 0;
    say("blocked at the limit", syscall(SYS_tgkill, getpid(), gettid(), SIGRTMIN + 2));
    union sigval v = {0};
    errno = 0;
    say("queued, ignored, at the limit", sigqueue(getpid(), SIGRTMIN, v));
    errno = 0;
    say("queued, blocked, at the limit", sigqueue(getpid(), SIGRTMIN + 2, v));
    return 0;
}
