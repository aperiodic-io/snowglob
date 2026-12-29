// What system calls write into our memory is ours alone. 256 pages that only system calls write to, once they are there: a call reads one, so that the kernel
// remembers it, then another call fills it. The words come from the clock of the CPU, so a copy of this machine has others. Before each step
// a page must hold what this machine put there last. `want` is written by the program itself.
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#include <x86intrin.h>
#define N 256
static unsigned long want[N];
int main(void) {
    int p[2];
    char *m = mmap(0, N * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    pipe(p);
    for (int i = 0; i < N; i++) *(volatile unsigned long *)(m + i * 4096L) = want[i] = i + 1;
    for (unsigned long round = 0;; round++) {
        for (int i = 0; i < N; i++) {
            char *q = m + i * 4096L;
            unsigned long g = 0, own = *(volatile unsigned long *)q, w = __rdtsc() | 1;
            if (write(p[1], q, 8) != 8 || read(p[0], &g, 8) != 8 || g != want[i] || own != want[i]) {
                printf("WRONG in round %lu, page %d: %lx, by a call %lx, not %lx\n", round, i, own, g, want[i]);
                return 1;
            }
            want[i] = w;
            if (write(p[1], &w, 8) != 8 || read(p[0], q, 8) != 8) return 2;
        }
        printf("round\n");
        fflush(stdout);
    }
}
