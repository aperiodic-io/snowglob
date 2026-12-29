// Arguments and environment are held by the kernel for /proc, also after the program gave their pages back: they are memory
// of the machine. A copy shared by fork counts once.
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static char big[100001];
static void again(char *fd) {
    static char *av[24];
    av[0] = "/t", av[1] = fd;
    for (int k = 2; k < 21; k++) av[k] = big;
    execv("/t", av);
    write(atoi(fd), errno == ENOMEM ? "m" : "?", 1);
    _exit(1);
}
int main(int argc, char **argv) {
    char c, fd[8];
    if (argc > 2) {
        // The arguments' own pages are given back; what is left is the kernel's copy.
        uintptr_t a = ((uintptr_t)argv[2] + 4095) & ~4095UL, z = (uintptr_t)argv[argc - 1] & ~4095UL;
        madvise((void *)a, z - a, MADV_DONTNEED);
        if (argv[1][0] != '-') {
            write(atoi(argv[1]), "y", 1);
            for (;;) pause();
        }
        // Forks share the copy: a hundred of them fit.
        int made = 0, st;
        for (int i = 0; i < 100; i++) {
            pid_t p = fork();
            if (!p) pause(), _exit(0);
            made += p > 0;
        }
        printf("forks of one copy: %d\n", made);
        fflush(stdout);
        signal(SIGTERM, SIG_IGN), kill(0, SIGTERM);
        _exit(0);
    }
    int p[2], n = 0;
    pid_t pid[200];
    pipe(p), sprintf(fd, "%d", p[1]);
    memset(big, 'x', 100000);
    while (n < 200) {
        if ((pid[n] = fork()) == 0) again(fd);
        struct pollfd r = {p[0], POLLIN, 0};
        if (pid[n] < 0 || poll(&r, 1, 10000) != 1 || read(p[0], &c, 1) != 1 || c != 'y') break;
        n++;
    }
    printf("%d programs, then %s\n", n, c == 'm' ? "ENOMEM" : "something else");
    for (int i = 0; i < n; i++) kill(pid[i], SIGKILL);
    while (wait(0) > 0) {}
    // What they held is free again.
    pid_t q = fork();
    if (!q) again(fd);
    printf("after they ended: %s\n", read(p[0], &c, 1) == 1 && c == 'y' ? "one more" : "none");
    fflush(stdout);
    kill(q, SIGKILL), wait(0);
    q = fork();
    if (!q) setpgid(0, 0), again("-");
    wait(0);
    return 0;
}
