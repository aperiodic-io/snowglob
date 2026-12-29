// Every thread in `poll` waits for each of its files, and the kernel notes each: memory of the machine. `poll` says ENOMEM.
#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdio.h>
#include <sys/eventfd.h>
#include <sys/resource.h>
#include <unistd.h>
#define FILES 16000
static struct pollfd fds[FILES];
static volatile int full, up;
static void *wait_all(void *x) {
    // One list for all of them: what differs is what the kernel notes.
    __sync_add_and_fetch(&up, 1);
    if (poll(fds, FILES, -1) < 0 && errno == ENOMEM) full = 1;
    return x;
}
int main(void) {
    struct rlimit r = {65536, 65536};
    setrlimit(RLIMIT_NOFILE, &r);
    for (int i = 0; i < FILES; i++) fds[i] = (struct pollfd){eventfd(0, 0), POLLIN, 0};
    pthread_attr_t a;
    pthread_attr_init(&a), pthread_attr_setstacksize(&a, 1 << 16);
    int made = 0;
    int why = 0;
    while (made < 450 && !full) {
        pthread_t t;
        if ((why = pthread_create(&t, &a, wait_all, 0))) break;
        made++;
        while (up < made) usleep(1000);
        usleep(1000);
    }
    printf("%d %s %d\n", made, full ? "then ENOMEM" : "not refused", why);
    // One thread can still wait for one file.
    struct pollfd one = fds[0];
    printf("one more wait: %d\n", poll(&one, 1, 10));
    fflush(stdout);
    _exit(0);
}
