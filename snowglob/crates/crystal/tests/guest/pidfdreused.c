// A pidfd of a process that ended and was reaped: its number is given to another process, and nothing asked of the pidfd may
// reach that one. Linux answers as for a process that is gone. A folder of /proc that was opened for it stands for it too.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
#ifndef P_PIDFD
#define P_PIDFD 3
#endif
static const char *er(long r) { return r < 0 ? strerrorname_np(errno) : "ok"; }
static void said(const char *what, long r) { printf("%s: %s\n", what, er(r)); }
static void info(int pd) {
    char path[64], line[256];
    snprintf(path, sizeof path, "/proc/self/fdinfo/%d", pd);
    FILE *f = fopen(path, "r");
    while (f && fgets(line, sizeof line, f))
        if (!strncmp(line, "Pid:", 4)) printf("fdinfo %s", line);
    if (f) fclose(f);
}
int main(void) {
    setbuf(stdout, 0);
#ifdef WITH_A_PID_NAMESPACE
    // A namespace of somebody else's, there as long as the test runs.
    int up[2];
    pipe(up);
    pid_t keeper = fork();
    if (!keeper) {
        if (unshare(CLONE_NEWPID)) _exit(1);
        pid_t first = fork();
        if (!first) pause();
        write(up[1], &first, sizeof first);
        waitpid(first, 0, 0);
        _exit(0);
    }
    pid_t first;
    read(up[0], &first, sizeof first);
#endif
    // Past the numbers that are never given again (ours: below 300).
    pid_t old;
    int hold[2];
    pipe(hold);
    for (;;) {
        old = fork();
        if (!old) {
            char b;
            close(hold[1]);
            read(hold[0], &b, 1);
            _exit(0);
        }
        if (old > 1000) break;
        kill(old, 9);
        waitpid(old, 0, 0);
    }
    int pd = syscall(SYS_pidfd_open, old, 0);
    char path[32];
    snprintf(path, sizeof path, "/proc/%d", old);
    int dir = open(path, O_RDONLY | O_DIRECTORY);
    struct stat before, after;
    fstat(pd, &before);
    printf("a pidfd of a process that runs: %s\n", er(syscall(SYS_pidfd_send_signal, pd, 0, 0, 0)));
    close(hold[1]);
    waitpid(old, 0, 0);
    usleep(10000);
    info(pd);
    int link[2];
    pipe(link);
    pid_t c = -1;
    // Up to the old number with children that copy nothing: some 32,000 of them, and the whole program has a minute.
    for (int i = 0; i < 70000 && !(c >= old - 20 && c < old); i++) {
        c = vfork();
        if (!c) _exit(0);
        waitpid(c, 0, 0);
    }
    usleep(10000);
    for (int i = 0; i < 100; i++) {
        c = fork();
        if (!c) {
            if (getpid() != old) _exit(0);
            // The new one with the old number: a descriptor of its own at 100, then it waits.
            int f = open("/proc/self/comm", O_RDONLY);
            dup2(f, 100);
            write(link[1], "x", 1);
            pause();
            _exit(0);
        }
        if (c == old) break;
        waitpid(c, 0, 0);
    }
    if (c != old) { printf("the number did not come again\n"); return 0; }
    char b;
    read(link[0], &b, 1);
    usleep(10000);
    errno = 0;
    int got = syscall(SYS_pidfd_getfd, pd, 100, 0);
    printf("pidfd_getfd of a reaped process: %s\n", got < 0 ? strerrorname_np(errno) : "took a descriptor of the new process");
    said("signal 0", syscall(SYS_pidfd_send_signal, pd, 0, 0, 0));
    siginfo_t q = {0};
    q.si_signo = SIGKILL, q.si_code = SI_QUEUE;
    said("SIGKILL with siginfo", syscall(SYS_pidfd_send_signal, pd, SIGKILL, &q, 0));
    said("SIGKILL", syscall(SYS_pidfd_send_signal, pd, SIGKILL, 0, 0));
    said("signal through the folder of /proc", syscall(SYS_pidfd_send_signal, dir, SIGKILL, 0, 0));
    int st = openat(dir, "status", O_RDONLY);
    printf("status through the folder: %s\n", st < 0 ? "gone" : "opened");
    memset(&q, 0, sizeof q);
    said("waitid", waitid(P_PIDFD, pd, &q, WEXITED | WNOHANG));
    struct pollfd p = {pd, POLLIN, 0};
    int n = poll(&p, 1, 0);
    printf("poll: %d, readable %d\n", n, !!(p.revents & POLLIN));
    info(pd);
    fstat(pd, &after);
    printf("same inode: %d\n", before.st_ino == after.st_ino);
    usleep(10000);
    usleep(20000);
    printf("the new process is running: %d\n", waitpid(c, 0, WNOHANG) == 0);
    kill(c, 9);
    waitpid(c, 0, 0);
    close(pd);
    close(dir);
#ifdef WITH_A_PID_NAMESPACE
    kill(first, 9);
    waitpid(keeper, 0, 0);
#endif
    return 0;
}
