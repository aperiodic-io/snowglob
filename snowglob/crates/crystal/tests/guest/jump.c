/* Periodic timers of 10 ms, and a sleep of 1 s, while the clock jumps ten hours. */
#include "t.h"
#include <sys/timerfd.h>
#include <signal.h>
#include <time.h>
static volatile int n; static void h(int s) { n++; }
int main(void) {
    struct sigaction a = {.sa_handler = h, .sa_flags = SA_RESTART}; sigaction(SIGUSR1, &a, 0);
    struct sigevent e = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1}; timer_t t; timer_create(CLOCK_MONOTONIC, &e, &t);
    struct itimerspec s = {{100, 0}, {100, 0}}; timer_settime(t, 0, &s, 0);
    int f = timerfd_create(CLOCK_MONOTONIC, 0); timerfd_settime(f, 0, &s, 0);
    struct timespec x, y; clock_gettime(CLOCK_MONOTONIC, &x);
    uint64_t v; read(f, &v, 8); clock_gettime(CLOCK_MONOTONIC, &y);
    printf("signals %d, overruns %s, ticks %s, slept %s\n", n, timer_getoverrun(t) >= 358 ? "yes" : "no", v >= 359 ? "yes" : "no", y.tv_sec - x.tv_sec >= 36000 ? "yes" : "no");
    return 0;
}
