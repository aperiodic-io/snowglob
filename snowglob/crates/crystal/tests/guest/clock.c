/* The vDSO and the system call must agree, and time must never run backwards. */
#include "t.h"
#include <sys/auxv.h>
int main(void) {
    int bad = 0, order = 0; P(getauxval(AT_SYSINFO_EHDR) != 0);
    for (int c = 0; c < 12; c++) {
        if (c == 8 || c == 9 || c == 10) continue; /* need a clock chip; depends on the machine */
        struct timespec a, b, d; int r1 = clock_gettime(c, &a), r2 = syscall(SYS_clock_gettime, c, &b), r3 = clock_gettime(c, &d);
        P(r1); long x = a.tv_sec * 1000000000 + a.tv_nsec, y = b.tv_sec * 1000000000 + b.tv_nsec, z = d.tv_sec * 1000000000 + d.tv_nsec;
        if (!r1) { bad += x > y || y > z; order += z - x > 1000000000; }
    }
    P(bad); P(order);
    struct timeval tv; struct timespec t; gettimeofday(&tv, 0); clock_gettime(CLOCK_REALTIME, &t); P(t.tv_sec - tv.tv_sec < 2); P(tv.tv_sec > 1600000000);
}
