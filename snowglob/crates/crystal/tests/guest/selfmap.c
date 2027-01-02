// selfmap: a file read into and written from a mapping of itself, whole pages at the offset they come from and at another one,
// through a shared mapping, a private one and a child's. Our kernel stages such bytes in a buffer (crystal/src/io.rs, `maps_ino`):
// straight from the file's page to the same page, a copy would read what it has just written. As on Linux.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <unistd.h>
#define P 4096
#define N 4
static unsigned sum(const unsigned char *p, int n) {
    unsigned s = 0;
    for (int i = 0; i < n; i++) s = s * 31 + p[i];
    return s;
}
static void show(const char *what, int f) {
    static unsigned char b[N * P];
    long n = pread(f, b, sizeof b, 0);
    printf("%s: %ld", what, n);
    for (int k = 0; k < N; k++) printf(" %08x", sum(b + k * P, P));
    printf("\n");
}
int main(void) {
    setvbuf(stdout, 0, _IOLBF, 0);
    static unsigned char d[N * P];
    for (int i = 0; i < N * P; i++) d[i] = i * 7 + i / P;
    int f = open("/tmp/selfmap", O_RDWR | O_CREAT | O_TRUNC, 0644), st;
    if (f < 0 || pwrite(f, d, sizeof d, 0) != sizeof d) return 2;
    unsigned char *s = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    unsigned char *r = mmap(0, N * P, PROT_READ, MAP_PRIVATE, f, 0);
    if (s == MAP_FAILED || r == MAP_FAILED) return 2;
    show("start", f);
    // Each page into itself, as a whole and in pieces: nothing changes.
    printf("read itself: %ld %ld\n", pread(f, s, P, 0), pread(f, s + P + 100, 200, P + 100));
    printf("write itself: %ld %ld\n", pwrite(f, s + 2 * P, P, 2 * P), pwrite(f, s + 3 * P + 5, 1000, 3 * P + 5));
    show("after itself", f);
    // A page into another page of the same mapping, and back.
    printf("read across: %ld\n", pread(f, s + P, P, 0));
    printf("write across: %ld\n", pwrite(f, s + 3 * P, P, 2 * P));
    show("after across", f);
    // From the private mapping, which still shows the file's pages, and several pieces in one call.
    struct iovec io[2] = {{r + P, 300}, {r + 2 * P, P}};
    printf("write private: %ld %ld\n", pwrite(f, r, P, 0), pwritev(f, io, 2, P));
    struct iovec in[2] = {{s, 100}, {s + 100, P - 100}};
    printf("read in pieces: %ld\n", preadv(f, in, 2, 0));
    show("after private", f);
    // A child with the same shared mapping writes and reads it, then the parent looks.
    if (!fork()) {
        printf("child: %ld %ld\n", pwrite(f, s + P, P, P), pread(f, s + 2 * P, P, 2 * P));
        _exit(0);
    }
    wait(&st);
    show("after child", f);
    for (int k = 0; k < N; k++) printf("mapped %d: %08x %08x\n", k, sum(s + k * P, P), sum(r + k * P, P));
    return 0;
}
