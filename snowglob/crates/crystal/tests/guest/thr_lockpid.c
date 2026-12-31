// A record lock that joins one the table already has keeps the number of who made the first: a process that shares the table takes
// some bytes, then its maker takes bytes next to them, over them or among them.
#define _GNU_SOURCE
#include <fcntl.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static int d;
static char st[65536];
static void lk(int type, int from, int len) {
    struct flock l = {.l_type = type, .l_start = from, .l_len = len};
    fcntl(d, F_SETLK, &l);
}
static int first, many;
static int sh(void *x) {
    lk(F_WRLCK, first, 2);
    if (many) lk(F_WRLCK, 20, 2);
    syscall(SYS_exit_group, 0);
    return 0;
}
static void run(const char *what, int at, int type, int from, int len) {
    d = open("/thr_lockpid", O_CREAT | O_TRUNC | O_RDWR, 0600);
    first = at;
    int k = clone(sh, st + sizeof st, CLONE_VM | CLONE_FILES | CLONE_UNTRACED | SIGCHLD, 0);
    waitpid(k, 0, 0);
    int me = getpid();
    lk(type, from, len);
    if (!fork()) {
        for (int i = 0; i < 30;) {
            struct flock q = {.l_type = F_WRLCK, .l_start = i, .l_len = 30 - i};
            fcntl(d, F_GETLK, &q);
            if (q.l_type == F_UNLCK) break;
            printf("%s: %s from %d, %d bytes\n", what, q.l_pid == me ? "maker" : q.l_pid == k ? "sharer" : "other", (int)q.l_start,
                   (int)q.l_len);
            i = q.l_start + q.l_len;
        }
        fflush(stdout);
        _exit(0);
    }
    wait(0);
    close(d);
    unlink("/thr_lockpid");
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    run("joins after", 0, F_WRLCK, 2, 2);
    run("joins before", 4, F_WRLCK, 2, 2);
    run("over it", 0, F_WRLCK, 0, 4);
    run("within it", 0, F_WRLCK, 1, 1);
    run("another kind", 0, F_RDLCK, 1, 1);
    run("part given back", 0, F_UNLCK, 0, 1);
    many = 1;
    run("joins both", 0, F_WRLCK, 2, 18);
    return 0;
}
