// A pidfd of a process that ended and was reaped: its number is given to another process, and pidfd_getfd must not take a
// descriptor of that one. Linux answers ESRCH.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
int main(void) {
    setbuf(stdout, 0);
    // Past the numbers that are never given again (ours: below 300).
    pid_t old;
    for (;;) {
        old = fork();
        if (!old) _exit(0);
        if (old > 1000) break;
        waitpid(old, 0, 0);
    }
    int pd = syscall(SYS_pidfd_open, old, 0);
    waitpid(old, 0, 0);
    int link[2];
    pipe(link);
    pid_t c = -1;
    for (int i = 0; i < 70000; i++) {
        c = fork();
        if (!c) {
            if (getpid() != old) _exit(0);
            // The new one with the old number: a descriptor of its own at 9, then it waits.
            int f = open("/proc/self/comm", O_RDONLY);
            dup2(f, 9);
            close(link[0]);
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
    errno = 0;
    int got = syscall(SYS_pidfd_getfd, pd, 9, 0);
    printf("pidfd_getfd of a reaped process: %s\n", got < 0 ? strerrorname_np(errno) : "took a descriptor of the new process");
    kill(c, 9);
    waitpid(c, 0, 0);
    return 0;
}
