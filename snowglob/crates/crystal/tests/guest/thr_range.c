// What shares a table of descriptors and what takes a copy: close_range with CLOSE_RANGE_UNSHARE in a thread, and a process
// made with CLONE_FILES (as LeakSanitizer's tracer is), whose closes and record locks are its maker's too.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/close_range.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static int a, b, c;
static const char *is(int d) { return fcntl(d, F_GETFD) < 0 ? "closed" : "open"; }
static void *ranged(void *x) {
    printf("close_range: %ld\n", syscall(SYS_close_range, a, a, CLOSE_RANGE_UNSHARE));
    printf("the thread after it: %s %s\n", is(a), is(b));
    return x;
}
static int sharer(void *x) {
    close(b);
    c = open("/tmp_range", O_RDWR);
    struct flock l = {.l_type = F_WRLCK};
    fcntl(c, F_SETLK, &l);
    return 0;
}
static void ask(const char *who) {
    pid_t k = fork();
    if (!k) {
        struct flock l = {.l_type = F_WRLCK};
        fcntl(a, F_GETLK, &l);
        printf("%s: %s\n", who, l.l_type == F_UNLCK ? "free" : "locked");
        _exit(0);
    }
    waitpid(k, 0, 0);
}
int main(void) {
    static char stack[65536];
    setvbuf(stdout, 0, _IONBF, 0);
    a = open("/tmp_range", O_CREAT | O_RDWR, 0600);
    b = dup(a);
    pthread_t t;
    pthread_create(&t, 0, ranged, 0);
    pthread_join(t, 0);
    printf("the first: %s %s\n", is(a), is(b));
    pid_t k = clone(sharer, stack + sizeof stack, CLONE_VM | CLONE_FILES | CLONE_UNTRACED | SIGCHLD, 0);
    waitpid(k, 0, 0);
    printf("after the sharer: %s, its file %s\n", is(b), is(c));
    ask("its lock, after it ended");
    close(c);
    ask("after closing the file");
    unlink("/tmp_range");
    return 0;
}
