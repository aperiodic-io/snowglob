// Pages written in place through shared mappings, as Postgres keeps its buffers: anonymous shared memory that a child writes too, and a
// file mapped shared. The words come from the clock of the CPU, so a copy of this machine writes others. Before each step a page must hold
// what this machine put there last; `want` is private memory, so a copy has the original's as they were when it was made.
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#include <x86intrin.h>
#define N 64
static unsigned long want[3][N];
static int check(char *m, int k, unsigned long round, const char *what) {
    for (int i = 0; i < N; i++) {
        unsigned long *q = (unsigned long *)(m + i * 4096L);
        if (*(volatile unsigned long *)q != want[k][i]) {
            printf("WRONG in round %lu, %s page %d: %lx, not %lx\n", round, what, i, *q, want[k][i]);
            return 1;
        }
        *(volatile unsigned long *)q = want[k][i] = __rdtsc() | 1;
    }
    return 0;
}
int main(void) {
    char *anon = mmap(0, N * 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    char *kid = mmap(0, N * 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    int f = open("/f", O_RDWR | O_CREAT, 0600);
    if (anon == MAP_FAILED || kid == MAP_FAILED || f < 0 || ftruncate(f, N * 4096)) return 3;
    char *file = mmap(0, N * 4096, 3, MAP_SHARED, f, 0);
    if (file == MAP_FAILED) return 4;
    // The child writes `kid` when told through `go`, and the parent checks it: the child's `want` is the parent's, shared below.
    unsigned long *kw = mmap(0, sizeof want[2], 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    int go[2], done[2];
    if (pipe(go) || pipe(done)) return 5;
    if (!fork()) {
        char c;
        for (;;) {
            if (read(go[0], &c, 1) != 1) _exit(0);
            for (int i = 0; i < N; i++) *(volatile unsigned long *)(kid + i * 4096L) = kw[i] = __rdtsc() | 1;
            if (write(done[1], &c, 1) != 1) _exit(1);
        }
    }
    for (int i = 0; i < N; i++) {
        *(unsigned long *)(anon + i * 4096L) = want[0][i] = 0;
        *(unsigned long *)(file + i * 4096L) = want[1][i] = 0;
    }
    char c = 0;
    if (write(go[1], &c, 1) != 1 || read(done[0], &c, 1) != 1) return 6;
    for (int i = 0; i < N; i++) want[2][i] = kw[i];
    for (unsigned long round = 0;; round++) {
        if (check(anon, 0, round, "anonymous shared") || check(file, 1, round, "file shared")) return 1;
        for (int i = 0; i < N; i++)
            if (*(volatile unsigned long *)(kid + i * 4096L) != want[2][i]) {
                printf("WRONG in round %lu, the child's page %d: %lx, not %lx\n", round, i, *(unsigned long *)(kid + i * 4096L), want[2][i]);
                return 1;
            }
        if (write(go[1], &c, 1) != 1 || read(done[0], &c, 1) != 1) return 7;
        for (int i = 0; i < N; i++) want[2][i] = kw[i];
        printf("round\n");
        fflush(stdout);
    }
}
