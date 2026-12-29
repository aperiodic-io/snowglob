// Only a round-robin task has an interval, and nobody can be one in snowglob. For the fair policy Linux says its slice in
// whole ticks: zero where the timer has 250 or fewer a second, 2 or 3 ms where it has 1000, so only that it is little is compared.
// Compared with this host's Linux by `an_ordinary_task_has_no_round_robin_interval` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <sched.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>
int main(void) {
    struct timespec ts = {-1, -1};
    errno = 0;
    int r = sched_rr_get_interval(0, &ts);
    printf("own %d %d %ld little %d\n", r, errno, (long)ts.tv_sec, ts.tv_nsec >= 0 && ts.tv_nsec < 10000000);
    ts = (struct timespec){-1, -1};
    errno = 0;
    r = sched_rr_get_interval(getpid(), &ts);
    printf("by pid %d %d %ld little %d\n", r, errno, (long)ts.tv_sec, ts.tv_nsec >= 0 && ts.tv_nsec < 10000000);
    errno = 0;
    r = sched_rr_get_interval(0, NULL);
    printf("nowhere %d %d\n", r, errno);
    return 0;
}
