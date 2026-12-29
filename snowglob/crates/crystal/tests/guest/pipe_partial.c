// A write that waits and loses its reader returns what was taken, and Linux signals SIGPIPE for that call too.
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <unistd.h>
static volatile int signals;
static void on(int s) { (void)s; signals++; }
static int fd;
static long r1, r2;
static int e2;
static char big[131072];
static void *write_twice(void *x) {
    r1 = write(fd, big, sizeof big);
    r2 = write(fd, big, sizeof big);
    e2 = errno;
    return x;
}
int main(void) {
    signal(SIGPIPE, on);
    pthread_t t;
    int p[2];
    pipe(p);
    fd = p[1];
    pthread_create(&t, 0, write_twice, 0);
    usleep(200000);
    close(p[0]);
    pthread_join(t, 0);
    usleep(100000);
    printf("%ld then %ld errno %d, %d signals\n", r1, r2, e2, signals);
    return 0;
}
