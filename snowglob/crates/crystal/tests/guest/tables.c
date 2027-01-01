// Tables of descriptors and lists of groups are memory of the machine: 200 processes that each want a table up to 65,535 and
// 65,536 groups get ENOMEM when it is used up, as under a memory limit on Linux. Before, all 200 got both, and our kernel
// held 150 MB for a 64 MiB machine (13 times the machine at the server's 1,024 processes). Run by `large_tables_are_memory`.
#define _GNU_SOURCE
#include <errno.h>
#include <grp.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
// Epoll items: up to 64 sets of 4,096 each.
static int epolls(void) {
    struct rlimit r = {65536, 65536}; setrlimit(RLIMIT_NOFILE, &r);
    static int f[4096]; int p[2]; pipe(p); for (int i = 0; i < 4096; i++) f[i] = dup(p[0]);
    long n = 0; int no = 0;
    for (int s = 0; s < 64 && !no; s++) { int ep = epoll_create1(0); if (ep < 0) no = errno; for (int i = 0; i < 4096 && !no; i++) { struct epoll_event e = {.events = EPOLLIN}; if (epoll_ctl(ep, EPOLL_CTL_ADD, f[i], &e)) no = errno; else n++; } }
    printf("%ld items, %s\n", n, no ? strerror(no) : "none refused");
    return 0;
}
// Epoll items in many small sets: up to 16,000 sets of 63 each.
static int small_epolls(void) {
    struct rlimit r = {65536, 65536}; setrlimit(RLIMIT_NOFILE, &r);
    static int f[63]; int p[2]; pipe(p); for (int i = 0; i < 63; i++) f[i] = dup(p[0]);
    long n = 0; int no = 0;
    for (int s = 0; s < 16000 && !no; s++) { int ep = epoll_create1(0); if (ep < 0) no = errno; for (int i = 0; i < 63 && !no; i++) { struct epoll_event e = {.events = EPOLLIN}; if (epoll_ctl(ep, EPOLL_CTL_ADD, f[i], &e)) no = errno; else n++; } }
    printf("%ld items, %s\n", n, no ? strerror(no) : "none refused");
    return 0;
}
int main(int argc, char **argv) {
    if (argc > 1 && !strcmp(argv[1], "small")) return small_epolls();
    if (argc > 1) return epolls();
    static gid_t g[65536]; for (int i = 0; i < 65536; i++) g[i] = i;
    struct rlimit r = {65536, 65536}; setrlimit(RLIMIT_NOFILE, &r);
    int p[2]; pipe(p); int made = 0, no = 0; static pid_t k[200];
    for (int i = 0; i < 200; i++) {
        k[i] = fork();
        if (k[i] < 0) { if (!no) no = errno; break; }
        if (!k[i]) { int e = 0; if (dup2(0, 65535) != 65535 || syscall(SYS_setgroups, 65536, g)) e = errno; write(p[1], &e, 4); pause(); _exit(0); }
        int e = -1; read(p[0], &e, 4); if (e) { no = e; break; } made++;
        // Who is refused stops asking: with nothing left, whoever wants the next page is ended (KNOWN_ISSUES.md).
    }
    printf("%d of 200, %s\n", made, no ? strerror(no) : "none refused");
    for (int i = 0; i < 200; i++) if (k[i] > 0) { kill(k[i], SIGKILL); waitpid(k[i], 0, 0); }
    // All of it came back. A table that was large once and has nothing high open costs a child nothing.
    int n = 0; if (dup2(0, 65535) == 65535) close(65535);
    for (int i = 0; i < 100; i++) { pid_t c = fork(); if (!c) { pause(); _exit(0); } if (c < 0) break; k[n++] = c; }
    printf("afterwards %d of 100 children\n", n);
    for (int i = 0; i < n; i++) { kill(k[i], SIGKILL); waitpid(k[i], 0, 0); }
    printf("a list again: %s\n", syscall(SYS_setgroups, 65536, g) ? strerror(errno) : "set");
    return 0;
}
