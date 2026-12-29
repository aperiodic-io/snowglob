// RLIMIT_NICE: how far a process without CAP_SYS_NICE may lower its nice value. Linux's can_nice() (kernel/sched/syscalls.c): to
// nice n only if 20 - n <= the soft limit. The host of the tests can't raise the limit (its root lacks CAP_SYS_RESOURCE), so the
// answers are spelled out in abi.rs.
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>
static void to(int n) {
    const char *r = setpriority(PRIO_PROCESS, 0, n) ? strerrorname_np(errno) : "yes";
    printf("nice %d: %s; now %d\n", n, r, getpriority(PRIO_PROCESS, 0));
}
static void limit(long n) {
    struct rlimit r = {n, n};
    printf("limit %ld: %s\n", n, setrlimit(RLIMIT_NICE, &r) ? strerrorname_np(errno) : "yes");
}
int main(void) {
    limit(30);
    printf("user: %s\n", setuid(1000) ? strerrorname_np(errno) : "yes");
    to(-5);   // 25 <= 30
    to(-11);  // 31 > 30
    to(-10);  // 30 <= 30
    to(5);    // up is always allowed
    limit(10);
    to(11);   // up
    to(9);    // 11 > 10
    to(10);   // 10 <= 10
    limit(20);
    printf("limit above the hard one: %s\n", setrlimit(RLIMIT_NICE, &(struct rlimit){30, 30}) ? strerrorname_np(errno) : "yes");
    return 0;
}
