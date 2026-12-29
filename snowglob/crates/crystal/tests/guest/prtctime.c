// How the kernel counts time is a question programs ask at start: `prctl(PR_GET_TIMING)` and
// `prctl(PR_GET_TSC)`. Linux answers 0; snowglob says EINVAL, which a program reads as "no such thing".
// Compared with this host's Linux by `the_options_about_time_are_answered` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <sys/prctl.h>
// PR_GET_TIMING and its friends, which glibc's <sys/prctl.h> may not know yet.
#define GET_TIMING 13
#define SET_TIMING 14
#define GET_TSC 25
#define SET_TSC 26
#define TIMING_STATISTICAL 0
#define TIMING_TIMESTAMP 1
#define TSC_ENABLE 1
int main(void) {
    errno = 0;
    long r = prctl(GET_TIMING, 0, 0, 0, 0);
    printf("get timing %ld %d\n", r, errno);
    errno = 0;
    r = prctl(SET_TIMING, TIMING_STATISTICAL, 0, 0, 0);
    printf("set statistical %ld %d\n", r, errno);
    errno = 0;
    r = prctl(SET_TIMING, TIMING_TIMESTAMP, 0, 0, 0);
    printf("set timestamp %ld %d\n", r, errno);
    int tsc = -1;
    errno = 0;
    r = prctl(GET_TSC, &tsc, 0, 0, 0);
    printf("get tsc %ld %d %d\n", r, errno, tsc);
    errno = 0;
    r = prctl(SET_TSC, TSC_ENABLE, 0, 0, 0);
    printf("set tsc %ld %d\n", r, errno);
    tsc = -1;
    errno = 0;
    r = prctl(GET_TSC, &tsc, 0, 0, 0);
    printf("get tsc after %ld %d %d\n", r, errno, tsc);
    return 0;
}
