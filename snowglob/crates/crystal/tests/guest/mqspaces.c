// A short message always fits an empty queue, and queues are limited for each namespace only. One process leaves each
// namespace full of queues that it still holds: empty ones first, then one message in each.
#include "t.h"
#include <mqueue.h>
#include <sys/sysinfo.h>
static int d[30000]; static char m[4096];
int main(void) {
    struct mq_attr a = {.mq_maxmsg = 1, .mq_msgsize = 4096}; struct sysinfo si;
    struct rlimit l = {RLIM_INFINITY, RLIM_INFINITY}, f = {30000, 30000};
    P(setrlimit(RLIMIT_MSGQUEUE, &l)); P(setrlimit(RLIMIT_NOFILE, &f));
    int n = 0, spaces = 0; const char *why = "enough";
    while (n < 20000) { char s[16]; sprintf(s, "/s%d", n); d[n] = mq_open(s, O_CREAT | O_RDWR | O_NONBLOCK, 0600, &a);
        if (d[n] >= 0) { n++; continue; }
        if (errno != ENOSPC || unshare(CLONE_NEWIPC)) { why = strerrorname_np(errno); break; } spaces++; }
    syscall(SYS_sysinfo, &si); printf("machine %lu KiB; %d queues in %d namespaces, ended by %s, free %lu\n", si.totalram / 1024, n, spaces + 1, why, si.freeram / 1024); fflush(stdout);
    int all = 0; for (int i = 0; i < n; i++) { if (mq_send(d[i], m, 4096, 0)) { printf("send %s\n", strerrorname_np(errno)); break; } all++; if (all % 1000 == 0) { syscall(SYS_sysinfo, &si); struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); printf("%d: free %lu KiB, %ld.%03ld s\n", all, si.freeram / 1024, (long)t.tv_sec, t.tv_nsec / 1000000); fflush(stdout); } }
    syscall(SYS_sysinfo, &si); printf("%d messages of 4 KiB accepted = %d KiB, free %lu\n", all, all * 4, si.freeram / 1024);
    return 0;
}
