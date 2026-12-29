// setitimer, alarm, timer_create with signal and overrun, timerfd
#include "t.h"
#include <poll.h>
#include <sys/timerfd.h>
static volatile int n, val; static void h(int s, siginfo_t *i, void *c) { n++; val = i->si_value.sival_int; }
int main(void) {
    struct sigaction a = {.sa_sigaction = h, .sa_flags = SA_SIGINFO}; sigaction(SIGALRM, &a, 0); sigaction(SIGUSR1, &a, 0); sigaction(SIGVTALRM, &a, 0);
    struct itimerval it = {{0, 10000}, {0, 10000}}, o; R(setitimer(ITIMER_REAL, &it, 0)); while (n < 3) pause();
    it = (struct itimerval){{0}}; R(setitimer(ITIMER_REAL, &it, &o)); OK(o.it_interval.tv_usec == 10000); R(getitimer(ITIMER_REAL, &o)); R(o.it_value.tv_usec);
    n = 0; ms(30); R(n);
    it.it_value.tv_usec = 10000; R(setitimer(ITIMER_VIRTUAL, &it, 0)); while (!n) {} R(n); R(setitimer(9, &it, 0)); it.it_value.tv_usec = 1000000; R(setitimer(ITIMER_REAL, &it, 0));
    R(alarm(100)); OK(alarm(0) >= 99); R(alarm(0));
    pid_t p = MUST(fork()); if (!p) { signal(SIGALRM, SIG_DFL); alarm(1); pause(); _exit(0); } reap("alarm", p);
    alarm(50); p = MUST(fork()); if (!p) { R(alarm(0)); _exit(0); } reap("alarm not inherited", p); alarm(0);
    timer_t t; struct sigevent e = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1, .sigev_value.sival_int = 77}; R(timer_create(CLOCK_MONOTONIC, &e, &t));
    struct itimerspec s = {{0, 1000000}, {0, 1000000}}; n = 0; sigset_t m; sigemptyset(&m); sigaddset(&m, SIGUSR1); sigprocmask(SIG_BLOCK, &m, 0);
    R(timer_settime(t, 0, &s, 0)); ms(50); sigprocmask(SIG_UNBLOCK, &m, 0); OK(n >= 1); R(val); OK(timer_getoverrun(t) >= 0); s = (struct itimerspec){{0}}; R(timer_settime(t, 0, &s, 0)); R(timer_delete(t));
    int f = MUST(timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK | TFD_CLOEXEC)); uint64_t v; R(read(f, &v, 8)); s = (struct itimerspec){{0, 5000000}, {0, 5000000}}; R(timerfd_settime(f, 0, &s, 0));
    struct pollfd pf = {f, POLLIN, 0}; R(poll(&pf, 1, 1000)); ms(30); R(read(f, &v, 8)); OK(v >= 4); R(read(f, &v, 4)); R(timerfd_gettime(f, &s)); R(s.it_interval.tv_nsec);
    s = (struct itimerspec){{0}, {0, 1}}; R(timerfd_settime(f, TFD_TIMER_ABSTIME, &s, 0)); R(poll(&pf, 1, 1000)); R(read(f, &v, 8)); R(v); R(poll(&pf, 1, 0));
    R(timerfd_create(99, 0)); R(timerfd_settime(0, 0, &s, 0));
    return 0;
}
