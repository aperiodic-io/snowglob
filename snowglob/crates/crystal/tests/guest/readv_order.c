// readv and preadv: what a descriptor can't do is said before the list of places is read, as Linux's `vfs_readv` and `do_preadv`
// do it; and a timerfd, which Linux reads one place after the other, needs room for its count in the first place.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/timerfd.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>
#define R(x) do { long r_ = (x); printf("%s: %ld %d\n", #x, r_, r_ < 0 ? errno : 0); errno = 0; } while (0)
int main(void) {
    static char a[64], b[64];
    struct iovec v[2] = {{a, 4}, {b, 4}};
    struct iovec bad[2] = {{a, 4}, {(void *)1, 4}};
    int p[2];
    pipe(p);
    int wo = open("/dev/null", O_WRONLY);
    int path = open("/", O_PATH);
    // Too many places, or places that can't be written, on a descriptor not open for reading.
    R(readv(wo, v, 2000));
    R(readv(wo, bad, 2));
    R(readv(p[1], v, 2000));
    R(readv(path, v, 2000));
    R(preadv(wo, v, 2000, 0));
    // No position in a pipe.
    R(preadv(p[0], v, 2000, 0));
    R(preadv(p[0], bad, 2, 0));
    R(pread(p[0], (void *)1, 4, 0));
    R(preadv(p[1], v, 2000, 0));
    R(preadv2(p[1], v, 2000, 0, 0));
    R(preadv2(p[1], v, 2000, -1, 0));
    R(preadv2(wo, v, 2000, -1, 0));
    R(preadv2(p[1], v, 2000, -2, 0));
    // A directory can be read: the list is looked at first.
    int d = open("/", O_RDONLY | O_DIRECTORY);
    R(readv(d, v, 2000));
    R(readv(d, v, 2));
    // A timerfd's count in two places of four bytes, or in the first of two of eight.
    int t = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
    struct itimerspec soon = {.it_value = {0, 1000}};
    timerfd_settime(t, 0, &soon, 0);
    struct timespec w = {0, 20000000};
    nanosleep(&w, 0);
    R(readv(t, v, 2));
    struct iovec eight[2] = {{a, 8}, {b, 8}};
    R(readv(t, eight, 2));
    R(readv(t, eight, 2));
    return 0;
}
