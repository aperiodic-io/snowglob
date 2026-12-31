// Threads share one table of descriptors until one of them unshares it (clone with CLONE_FILES, as pthread_create does).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
static pthread_barrier_t a, b;
static int early, made, p[2];
static void put(const char *f, const char *s) { int d = open(f, O_CREAT | O_TRUNC | O_RDWR, 0600); write(d, s, strlen(s)); close(d); }
static void say(const char *what, int d) {
    char s[16] = "";
    int n = pread(d, s, 9, 0);
    printf("%s: %d %s %s\n", what, n, n < 0 ? strerror(errno) : "-", s);
}
static void *second(void *x) {
    made = open("/tmp/ts_made", O_RDONLY);
    pipe(p);
    close(early);
    pthread_barrier_wait(&a);
    pthread_barrier_wait(&b);
    say("second reads what the first opened later", *(int *)x);
    return 0;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    mkdir("/tmp", 0777);
    put("/tmp/ts_early", "early...."); put("/tmp/ts_made", "made....."); put("/tmp/ts_late", "late.....");
    early = open("/tmp/ts_early", O_RDONLY);
    pthread_barrier_init(&a, 0, 2); pthread_barrier_init(&b, 0, 2);
    pthread_t t; int later = -1;
    pthread_create(&t, 0, second, &later);
    pthread_barrier_wait(&a);
    say("first reads what the second opened", made);
    printf("pipe of the second: %d\n", (int)write(p[1], "x", 1));
    printf("closed by the second: %d\n", fcntl(early, F_GETFD));
    later = open("/tmp/ts_late", O_RDONLY);
    pthread_barrier_wait(&b);
    pthread_join(t, 0);
    say("after the second ended", made);
    say("after the second ended, late", later);
    return 0;
}
