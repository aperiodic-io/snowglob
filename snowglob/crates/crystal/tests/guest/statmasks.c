// /proc/PID/stat says which signals the task has blocked, ignores and catches, in fields 32, 33 and 34.
// A program that reads them (watchdogs, crash reporters, `ps`) must not be told "nothing" when there is
// something. Compared with this host's Linux by `stat_says_which_signals_are_blocked` (abi.rs).
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>
static volatile sig_atomic_t seen;
static void on(int s) { (void)s; seen = 1; }
// Field n of /proc/PID/stat, counting from 1 as Linux does; NULL if it is not there.
static const char *field(int n) {
    static char buf[4096];
    int f = open("/proc/self/stat", O_RDONLY);
    if (f < 0) return NULL;
    ssize_t got = read(f, buf, sizeof buf - 1);
    close(f);
    if (got <= 0) return NULL;
    buf[got] = 0;
    char *p = strrchr(buf, ')');
    if (!p) return NULL;
    int k = 2;
    for (char *t = strtok(p + 2, " "); t; t = strtok(NULL, " ")) {
        if (++k == n) return t;
    }
    return NULL;
}
static int bit(int n, int sig) {
    const char *f = field(n);
    if (!f) return -1;
    return (int)((strtoull(f, NULL, 10) >> (sig - 1)) & 1);
}
int main(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on;
    sigaction(SIGTERM, &sa, NULL);
    sa.sa_handler = SIG_IGN;
    sigaction(SIGUSR2, &sa, NULL);
    sigset_t block;
    sigemptyset(&block);
    sigaddset(&block, SIGUSR1);
    sigprocmask(SIG_BLOCK, &block, NULL);
    printf("blocked usr1 %d usr2 %d\n", bit(32, SIGUSR1), bit(32, SIGUSR2));
    printf("ignored usr1 %d usr2 %d\n", bit(33, SIGUSR1), bit(33, SIGUSR2));
    printf("caught term %d usr2 %d\n", bit(34, SIGTERM), bit(34, SIGUSR2));
    printf("pending usr1 %d\n", bit(31, SIGUSR1));
    // Real-time signals aren't in these fields, only in `status`.
    sigset_t late;
    sigemptyset(&late);
    sigaddset(&late, SIGRTMIN + 1);
    sigprocmask(SIG_BLOCK, &late, NULL);
    sa.sa_handler = on;
    sigaction(SIGRTMIN + 2, &sa, NULL);
    sa.sa_handler = SIG_IGN;
    sigaction(SIGRTMIN + 3, &sa, NULL);
    raise(SIGRTMIN + 1);
    raise(SIGUSR1);
    for (int n = 31; n <= 34; n++) printf("field %d %s\n", n, field(n));
    sa.sa_handler = SIG_IGN;
    sigaction(SIGUSR1, &sa, NULL);
    // And once they are let go, the answer goes back to nothing.
    sigprocmask(SIG_UNBLOCK, &block, NULL);
    sa.sa_handler = SIG_DFL;
    sigaction(SIGUSR2, &sa, NULL);
    printf("blocked after %d ignored after %d\n", bit(32, SIGUSR1), bit(33, SIGUSR2));
    return 0;
}
