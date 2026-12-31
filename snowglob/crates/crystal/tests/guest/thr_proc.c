// /proc/thread-self shows what the thread itself has, also after it took a table of descriptors and a folder of its own.
#define _GNU_SOURCE
#include <fcntl.h>
#include <pthread.h>
#include <sched.h>
#include <stdio.h>
#include <unistd.h>
static void *own(void *x) {
    char c[256] = "";
    unshare(CLONE_FILES | CLONE_FS);
    close(100);
    chdir("/proc");
    printf("its descriptor 100: %d\n", access("/proc/thread-self/fd/100", F_OK));
    readlink("/proc/thread-self/cwd", c, sizeof c - 1);
    printf("its folder: %s\n", c);
    return x;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    chdir("/");
    int d = open("/", O_RDONLY);
    dup2(d, 100);
    pthread_t t;
    pthread_create(&t, 0, own, 0);
    pthread_join(t, 0);
    return 0;
}
