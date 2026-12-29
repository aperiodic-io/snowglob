// clocks and sleeping: monotonicity, lower bounds, resolution, absolute sleep, bad arguments
#include "t.h"
int main(void) {
    struct timespec a, b; int id[] = {CLOCK_REALTIME, CLOCK_MONOTONIC, CLOCK_BOOTTIME, CLOCK_MONOTONIC_RAW, CLOCK_REALTIME_COARSE, CLOCK_MONOTONIC_COARSE, CLOCK_PROCESS_CPUTIME_ID, CLOCK_THREAD_CPUTIME_ID};
    for (int i = 0; i < 8; i++) { R(clock_gettime(id[i], &a)); int back = 0; for (int k = 0; k < 1000; k++) { clock_gettime(id[i], &b); back += b.tv_sec < a.tv_sec || (b.tv_sec == a.tv_sec && b.tv_nsec < a.tv_nsec); a = b; } R(back); OK(a.tv_nsec >= 0 && a.tv_nsec < 1000000000); }
    R(clock_gettime(77, &a)); R(clock_getres(CLOCK_MONOTONIC, &a)); OK(a.tv_sec == 0 && a.tv_nsec >= 1);
    long long t = now_ms(); ms(30); OK(now_ms() - t >= 29); OK(now_ms() - t < 2000);
    clock_gettime(CLOCK_MONOTONIC, &a); a.tv_nsec += 30000000; if (a.tv_nsec >= 1000000000) { a.tv_sec++; a.tv_nsec -= 1000000000; }
    t = now_ms(); PT(clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &a, 0)); OK(now_ms() - t >= 28); PT(clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &a, 0));
    a = (struct timespec){0, 1000000000}; R(nanosleep(&a, 0)); a = (struct timespec){-1, 0}; R(nanosleep(&a, 0));
    OK(time(0) > 1500000000); struct timeval tv; R(gettimeofday(&tv, 0)); clock_gettime(CLOCK_REALTIME, &b); OK(labs(b.tv_sec - tv.tv_sec) <= 1);
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &a); ms(50); clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &b); OK((b.tv_sec - a.tv_sec) * 1000 + (b.tv_nsec - a.tv_nsec) / 1000000 < 45);
    return 0;
}
