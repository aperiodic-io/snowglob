// blocking, pending, coalescing of standard signals, queueing and order of real-time signals, sigwait
#include "t.h"
static volatile int n1, nr; static int seq[16];
static void h(int s, siginfo_t *i, void *c) { if (s == SIGUSR1) n1++; else seq[nr++] = (s - SIGRTMIN) * 100 + i->si_value.sival_int; }
int main(void) {
    struct sigaction a = {.sa_sigaction = h, .sa_flags = SA_SIGINFO}; sigfillset(&a.sa_mask);
    sigaction(SIGUSR1, &a, 0); sigaction(SIGRTMIN + 1, &a, 0); sigaction(SIGRTMIN + 2, &a, 0);
    sigset_t all, old, pen; sigfillset(&all);
    R(sigprocmask(SIG_BLOCK, &all, &old));
    for (int i = 0; i < 5; i++) raise(SIGUSR1);
    for (int i = 0; i < 6; i++) sigqueue(getpid(), SIGRTMIN + 1, (union sigval){.sival_int = i});
    R(sigpending(&pen)); R(sigismember(&pen, SIGUSR1)); R(sigismember(&pen, SIGUSR2)); R(n1);
    R(sigprocmask(SIG_SETMASK, &old, 0)); R(n1); R(nr); for (int i = 0; i < nr; i++) out("%d ", seq[i]); out("\n");
    R(sigprocmask(77, &all, 0));
    sigset_t s; sigemptyset(&s); sigaddset(&s, SIGUSR1); sigaddset(&s, SIGUSR2); sigprocmask(SIG_BLOCK, &s, 0);
    raise(SIGUSR2); int g; PT(sigwait(&s, &g)); out("%s\n", sname(g));
    struct timespec z = {0, 0}; siginfo_t si; R(sigtimedwait(&s, &si, &z)); z.tv_nsec = 20000000; long long t = now_ms(); R(sigtimedwait(&s, &si, &z)); OK(now_ms() - t >= 19);
    pid_t me = getpid(), p = MUST(fork()); if (!p) { ms(20); kill(me, SIGUSR2); _exit(0); }
    OK(sigwaitinfo(&s, &si) == SIGUSR2); OK(si.si_pid == p); reap("child", p);
    // sigsuspend lets the signal in atomically and restores the mask
    p = MUST(fork()); if (!p) { kill(me, SIGUSR1); _exit(0); }
    n1 = 0; sigemptyset(&s); R(sigsuspend(&s)); R(n1); sigprocmask(0, 0, &s); R(sigismember(&s, SIGUSR1)); reap("child", p);
    // SIGKILL and SIGSTOP cannot be blocked
    sigprocmask(SIG_BLOCK, &all, 0); sigprocmask(0, 0, &s); R(sigismember(&s, SIGKILL)); R(sigismember(&s, SIGSTOP));
    signal(SIGUSR1, SIG_IGN); raise(SIGUSR1); sigpending(&pen); R(sigismember(&pen, SIGUSR1));
    return 0;
}
