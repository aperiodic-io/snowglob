// Speed of the paths that look at pages. gcc -O2 -static -w paths.c -o paths; put it into xcc; then pk run ROOT 1 -- paths with two commits in turn, 30 times.
// ns per page (or call): first writes one page apart, writes after a fork, whole-page file reads and writes, small ones.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static double now() { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e9 + t.tv_nsec; }
#define N 16384
int main() {
    static char b[4096]; double t;
    char *p = mmap(0, 4096L * N, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    t = now(); for (long i = 0; i < N; i++) p[(i * 7919 % N) * 4096] = 1; printf("first %.0f ", (now() - t) / N);
    fflush(stdout); int x[2]; pipe(x);
    if (!fork()) { t = now(); for (long i = 0; i < N; i++) p[(i * 7919 % N) * 4096] = 2; printf("forked %.0f ", (now() - t) / N); fflush(stdout); _exit(0); } wait(0);
    int f = open("/tmp/p", O_RDWR | O_CREAT | O_TRUNC, 0600);
    t = now(); for (int i = 0; i < N; i++) pwrite(f, b, 4096, i * 4096L); printf("write4k %.0f ", (now() - t) / N);
    t = now(); for (int i = 0; i < N; i++) pwrite(f, b, 100, i * 4096L + 50); printf("write100 %.0f ", (now() - t) / N);
    t = now(); for (int i = 0; i < N; i++) if (pread(f, b, 4096, i * 4096L) != 4096) abort(); printf("read4k %.0f ", (now() - t) / N);
    t = now(); long s = 0; char *m = mmap(0, 4096L * N, 1, MAP_SHARED, f, 0); for (int i = 0; i < N; i++) s += m[(i * 7919L % N) * 4096]; printf("mapped %.0f\n", (now() - t) / N);
    unlink("/tmp/p"); return s != 0;
}
