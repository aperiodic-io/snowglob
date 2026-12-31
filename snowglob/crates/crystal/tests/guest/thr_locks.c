// Record locks belong to a table of descriptors: closing in a table of one's own releases nothing of the others.
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
static int d;
static void ask(const char *who) {
    fflush(stdout);
    if (!fork()) {
        struct flock l = {.l_type = F_WRLCK};
        int r = fcntl(d, F_GETLK, &l);
        printf("%s: %d %s\n", who, r, l.l_type == F_UNLCK ? "free" : "locked");
        fflush(stdout);
        _exit(0);
    }
    waitpid(-1, 0, 0);
}
static void *own(void *x) {
    printf("unshare %d\n", unshare(CLONE_FILES));
    struct flock l = {.l_type = F_WRLCK};
    printf("a second table locks: %s\n", fcntl(d, F_SETLK, &l) ? strerror(errno) : "granted");
    if (x) close(d);
    return 0;
}
static void *nothing(void *x) { return x; }
// Two threads with a table each are two owners: what one waits for and the other then asks for is a deadlock.
static int wait_for(int byte) {
    struct flock l = {.l_type = F_WRLCK, .l_start = byte, .l_len = 1};
    return fcntl(d, F_SETLKW, &l) ? errno : 0;
}
static pthread_barrier_t both;
static void *other(void *x) {
    unshare(CLONE_FILES);
    printf("the other takes 101: %d\n", wait_for(101));
    pthread_barrier_wait(&both);
    printf("and waits for 100: %d\n", wait_for(100));
    return x;
}
static void deadlock(void) {
    pthread_t t;
    pthread_barrier_init(&both, 0, 2);
    printf("the first takes 100: %d\n", wait_for(100));
    pthread_create(&t, 0, other, 0);
    pthread_barrier_wait(&both);
    usleep(300000);
    int e = wait_for(101);
    printf("the first asks for 101: %s\n", e ? strerror(e) : "granted");
    struct flock l = {.l_type = F_UNLCK, .l_start = 100, .l_len = 1};
    fcntl(d, F_SETLK, &l);
    pthread_join(t, 0);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    mkdir("/tmp", 0777);
    d = open("/tmp/tl", O_CREAT | O_RDWR, 0600);
    struct flock l = {.l_type = F_WRLCK};
    pid_t holder = fork(); if (!holder) for (;;) pause();
    pthread_t t;
    printf("lock %d\n", fcntl(d, F_SETLK, &l)); ask("held");
    pthread_create(&t, 0, nothing, 0); pthread_join(t, 0); ask("after a thread ended");
    fcntl(d, F_SETLK, &l);
    pthread_create(&t, 0, own, 0); pthread_join(t, 0); ask("after a thread with its own table ended");
    fcntl(d, F_SETLK, &l);
    pthread_create(&t, 0, own, &d); pthread_join(t, 0); ask("after it closed its own copy");
    kill(holder, 9); wait(0);
    l.l_type = F_UNLCK;
    fcntl(d, F_SETLK, &l);
    deadlock();
    return 0;
}
