// pending real-time signals are delivered lowest number first, each number in the order sent
#include "t.h"
static volatile int nr; static int seq[16];
static void h(int s, siginfo_t *i, void *c) { seq[nr++] = (s - SIGRTMIN) * 100 + i->si_value.sival_int; }
int main(void) {
    struct sigaction a = {.sa_sigaction = h, .sa_flags = SA_SIGINFO}; sigfillset(&a.sa_mask);
    sigaction(SIGRTMIN + 1, &a, 0); sigaction(SIGRTMIN + 2, &a, 0);
    sigset_t all, old; sigfillset(&all); sigprocmask(SIG_BLOCK, &all, &old);
    for (int i = 0; i < 3; i++) { sigqueue(getpid(), SIGRTMIN + 2, (union sigval){.sival_int = i}); sigqueue(getpid(), SIGRTMIN + 1, (union sigval){.sival_int = i}); }
    sigprocmask(SIG_SETMASK, &old, 0);
    for (int i = 0; i < nr; i++) out("%d ", seq[i]);
    out("\n");
    // with sigtimedwait too
    sigprocmask(SIG_BLOCK, &all, 0);
    sigqueue(getpid(), SIGRTMIN + 2, (union sigval){0}); sigqueue(getpid(), SIGRTMIN + 1, (union sigval){0}); raise(SIGUSR1);
    siginfo_t si; for (int i = 0; i < 3; i++) out("%s\n", sname(sigwaitinfo(&all, &si)));
    return 0;
}
