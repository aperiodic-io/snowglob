// Processes that wait while the machine is copied: six children, each blocked in `read` until the parent asks, then writing clock
// words in place into pages of shared memory of its own and into private pages, and saying through a pipe what it wrote. The parent
// keeps that in private memory, the children keep their private words too: a copy of the machine has both as they were when it was
// made, so whatever a process of the original writes later must not show in the copy.
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>
#include <x86intrin.h>
#define KIDS 6
#define N 8
static unsigned long want[KIDS][N];
int main(void) {
    char *sh[KIDS];
    int go[KIDS][2], back[KIDS][2];
    for (int k = 0; k < KIDS; k++) {
        sh[k] = mmap(0, N * 4096, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
        if (sh[k] == MAP_FAILED || pipe(go[k]) || pipe(back[k])) return 3;
        if (!fork()) {
            char *own = mmap(0, N * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
            static unsigned long mine[N];
            char c;
            for (unsigned long r = 0;; r++) {
                if (read(go[k][0], &c, 1) != 1) _exit(0);
                unsigned long w[N];
                for (int i = 0; i < N; i++) {
                    unsigned long *p = (unsigned long *)(own + i * 4096L);
                    if (*(volatile unsigned long *)p != mine[i]) {
                        printf("WRONG in child %d, round %lu, private page %d: %lx, not %lx\n", k, r, i, *p, mine[i]);
                        fflush(stdout);
                        _exit(1);
                    }
                    *(volatile unsigned long *)p = mine[i] = __rdtsc() | 1;
                    *(volatile unsigned long *)(sh[k] + i * 4096L) = w[i] = __rdtsc() | 1;
                }
                if (write(back[k][1], w, sizeof w) != sizeof w) _exit(2);
            }
        }
    }
    for (unsigned long round = 0;; round++) {
        for (int k = 0; k < KIDS; k++) {
            for (int i = 0; i < N; i++) {
                unsigned long *p = (unsigned long *)(sh[k] + i * 4096L);
                if (*(volatile unsigned long *)p != want[k][i]) {
                    printf("WRONG in round %lu, shared page %d of child %d: %lx, not %lx\n", round, i, k, *p, want[k][i]);
                    return 1;
                }
            }
            char c = 0;
            if (write(go[k][1], &c, 1) != 1 || read(back[k][0], want[k], sizeof want[k]) != sizeof want[k]) return 4;
        }
        printf("round\n");
        fflush(stdout);
    }
}
