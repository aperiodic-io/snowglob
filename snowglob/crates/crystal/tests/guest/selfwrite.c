// selfwrite: as selfmap, but the file is only written from a mapping of itself, never read into it, so that a copy straight from the
// file's page to the same page can only be a write's (the control of the test that runs it, in tests/abi.rs).
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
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
    for (int i = 0; i < N * P; i++) d[i] = i * 13 + i / P;
    int f = open("/tmp/selfwrite", O_RDWR | O_CREAT | O_TRUNC, 0644), st;
    if (f < 0 || pwrite(f, d, sizeof d, 0) != sizeof d) return 2;
    unsigned char *s = mmap(0, N * P, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    if (s == MAP_FAILED) return 2;
    show("start", f);
    printf("write itself: %ld %ld\n", pwrite(f, s, P, 0), pwrite(f, s + P + 5, 1000, P + 5));
    struct iovec io[2] = {{s + 2 * P, 300}, {s + 2 * P + 300, P - 300}};
    printf("in pieces: %ld\n", pwritev(f, io, 2, 2 * P));
    show("after itself", f);
    printf("across: %ld\n", pwrite(f, s + 3 * P, P, 0));
    if (!fork()) {
        printf("child: %ld\n", pwrite(f, s + P, P, P));
        _exit(0);
    }
    wait(&st);
    show("after across", f);
    for (int k = 0; k < N; k++) printf("mapped %d: %08x\n", k, sum(s + k * P, P));
    return 0;
}
