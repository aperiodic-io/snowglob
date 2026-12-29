// eventfd counter and semaphore modes, blocking, poll; signalfd reads queued signals
#include "t.h"
#include <poll.h>
#include <sys/eventfd.h>
#include <sys/signalfd.h>
int main(void) {
    uint64_t v; int e = MUST(eventfd(3, EFD_NONBLOCK)); R(read(e, &v, 8)); R(v); R(read(e, &v, 8)); v = 5; R(write(e, &v, 8)); v = 6; R(write(e, &v, 8)); R(read(e, &v, 8)); R(v); R(read(e, &v, 4)); R(write(e, &v, 4));
    v = UINT64_MAX; R(write(e, &v, 8)); v = UINT64_MAX - 1; R(write(e, &v, 8)); v = 1; R(write(e, &v, 8)); struct pollfd p = {e, POLLIN | POLLOUT}; R(poll(&p, 1, 0)); R(p.revents == POLLIN); read(e, &v, 8); R(poll(&p, 1, 0)); R(p.revents == POLLOUT);
    int s = MUST(eventfd(2, EFD_SEMAPHORE | EFD_NONBLOCK)); R(read(s, &v, 8)); R(v); R(read(s, &v, 8)); R(read(s, &v, 8));
    int b = MUST(eventfd(0, 0)); pid_t c = MUST(fork()); if (!c) { ms(20); v = 9; write(b, &v, 8); _exit(0); } R(read(b, &v, 8)); R(v); reap("child", c);
    sigset_t m; sigemptyset(&m); sigaddset(&m, SIGUSR1); sigaddset(&m, SIGCHLD); sigaddset(&m, SIGRTMIN); sigprocmask(SIG_BLOCK, &m, 0); int f = MUST(signalfd(-1, &m, SFD_NONBLOCK | SFD_CLOEXEC)); struct signalfd_siginfo i[4]; R(read(f, i, sizeof i));
    kill(getpid(), SIGUSR1); sigqueue(getpid(), SIGRTMIN, (union sigval){.sival_int = 42}); p = (struct pollfd){f, POLLIN}; R(poll(&p, 1, 1000)); R(read(f, i, sizeof i) / sizeof *i); out("%s then %s %d\n", sname(i[0].ssi_signo), i[1].ssi_signo == SIGRTMIN ? "rt" : "?", i[1].ssi_int); OK(i[0].ssi_pid == getpid()); R(read(f, i, sizeof i)); R(read(f, i, 10));
    c = MUST(fork()); if (!c) _exit(12); R(poll(&p, 1, 5000)); R(read(f, i, sizeof i) / sizeof *i); OK(i[0].ssi_pid == c); R(i[0].ssi_status); reap("child", c); sigdelset(&m, SIGUSR1); R(signalfd(f, &m, 0) == f); raise(SIGUSR1); R(read(f, i, sizeof i)); R(signalfd(0, &m, 0));
    return 0;
}
