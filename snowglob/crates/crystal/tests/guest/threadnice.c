// The nice value is a thread's: who sets it, who takes after whom, and who is told what.
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
static pthread_barrier_t a, b;
static int tid2;
// As the call returns it: 20 - nice.
static long get(int which, int who) { errno = 0; long r = syscall(SYS_getpriority, which, who); return r < 0 ? -errno : r; }
static void told(const char *when) {
    char path[64], line[512];
    int ids[2] = {getpid(), tid2};
    printf("%s: own %ld, first %ld, second %ld, group %ld; stat", when, get(PRIO_PROCESS, 0), get(PRIO_PROCESS, ids[0]),
           get(PRIO_PROCESS, ids[1]), get(PRIO_PGRP, 0));
    for (int i = 0; i < 2; i++) {
        long priority = -99, nice = -99;
        sprintf(path, "/proc/self/task/%d/stat", ids[i]);
        FILE *f = fopen(path, "r");
        if (f && fgets(line, sizeof line, f))
            sscanf(strrchr(line, ')') + 2, "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %*u %*u %*d %*d %ld %ld", &priority, &nice);
        if (f) fclose(f);
        printf(" %ld/%ld", priority, nice);
    }
    printf("\n");
}
static void *born(void *who) { printf("a thread made by %s starts with %ld\n", (char *)who, get(PRIO_PROCESS, 0)); return 0; }
static void make(char *who) { pthread_t t; pthread_create(&t, 0, born, who), pthread_join(t, 0); }
static void *second(void *arg) {
    tid2 = syscall(SYS_gettid);
    pthread_barrier_wait(&a);
    printf("second sets its own: %d\n", setpriority(PRIO_PROCESS, 0, 5) ? errno : 0);
    told("by the second");
    make("the second");
    fflush(stdout);
    if (!fork()) printf("a child of the second starts with %ld\n", get(PRIO_PROCESS, 0)), fflush(stdout), _exit(0);
    wait(0);
    pthread_barrier_wait(&b), pthread_barrier_wait(&a);
    told("by the second, after the first set the group");
    pthread_barrier_wait(&b), pthread_barrier_wait(&a);
    return 0;
}
int main(void) {
    pthread_barrier_init(&a, 0, 2), pthread_barrier_init(&b, 0, 2);
    pthread_t t;
    pthread_create(&t, 0, second, 0);
    pthread_barrier_wait(&a), pthread_barrier_wait(&b);
    told("by the first");
    make("the first");
    printf("first sets the second's: %d\n", setpriority(PRIO_PROCESS, tid2, 7) ? errno : 0);
    told("by the first");
    printf("first sets the group's: %d\n", setpriority(PRIO_PGRP, 0, 9) ? errno : 0);
    pthread_barrier_wait(&a), pthread_barrier_wait(&b);
    told("by the first");
    pthread_barrier_wait(&a);
    pthread_join(t, 0);
    return 0;
}
