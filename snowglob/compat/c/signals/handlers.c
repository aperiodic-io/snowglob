// sigaction semantics: SA_SIGINFO fields, SA_RESETHAND, invalid signals
#include "t.h"
static volatile int count; static volatile siginfo_t last;
static void h(int s) { count++; }
static void info(int s, siginfo_t *i, void *c) { last = *i; out("got %s\n", sname(s)); }
int main(void) {
    struct sigaction a = {.sa_handler = h}, o;
    R(sigaction(SIGUSR1, &a, 0)); raise(SIGUSR1); R(count);
    R(sigaction(SIGUSR1, 0, &o)); OK(o.sa_handler == h);
    a.sa_flags = SA_RESETHAND; sigaction(SIGUSR1, &a, 0); raise(SIGUSR1); sigaction(SIGUSR1, 0, &o); OK(o.sa_handler == SIG_DFL);
    a = (struct sigaction){.sa_sigaction = info, .sa_flags = SA_SIGINFO}; sigaction(SIGUSR1, &a, 0); sigaction(SIGCHLD, &a, 0); sigaction(SIGRTMIN + 1, &a, 0);
    kill(getpid(), SIGUSR1); OK(last.si_code == SI_USER); OK(last.si_pid == getpid()); R(last.si_uid);
    raise(SIGUSR1); OK(last.si_code == SI_TKILL);
    union sigval v = {.sival_int = 1234}; R(sigqueue(getpid(), SIGRTMIN + 1, v)); OK(last.si_code == SI_QUEUE); R(last.si_value.sival_int);
    pid_t p = MUST(fork()); if (!p) _exit(6); int st; while (waitpid(p, &st, 0) < 0) {}
    OK(last.si_pid == p); OK(last.si_code == CLD_EXITED); R(last.si_status);
    R(sigaction(SIGKILL, &a, 0)); R(sigaction(SIGSTOP, &a, 0)); R(sigaction(999, &a, 0)); R(sigaction(SIGKILL, 0, &o)); R(kill(getpid(), 999)); R(kill(getpid(), 0)); R(kill(99999999, 0));
    return 0;
}
