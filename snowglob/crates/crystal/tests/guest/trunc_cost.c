// What a cut of a file that nobody maps costs while 9 address spaces hold many mappings: argv[1] holes in one mapping of each
// (two mappings per hole), argv[2] pairs of ftruncate up and down; with argv[3] = 1, before each pair a private mapping of
// another file is made and removed. Prints the time of one pair to stderr, not to be compared.
// Run by `what_a_cut_costs_beside_many_mappings` (abi.rs, ignored).
#include "t.h"
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
int main(int argc, char **argv) {
    int holes = argc > 1 ? atoi(argv[1]) : 300, n = argc > 2 ? atoi(argv[2]) : 20000, mix = argc > 3 && atoi(argv[3]), kids = 8;
    char *base = mmap(0, (long)holes * 2 * 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    assert(base != MAP_FAILED);
    for (int i = 0; i < holes; i++) assert(!mprotect(base + (long)i * 2 * 4096, 4096, PROT_NONE));
    int p[2];
    assert(!pipe(p));
    for (int k = 0; k < kids; k++) {
        if (!fork()) {
            char c;
            close(p[1]);
            read(p[0], &c, 1);
            _exit(0);
        }
    }
    int g = memfd_create("u", 0), h = memfd_create("h", 0);
    assert(!ftruncate(h, 8192));
    double t = now();
    for (int i = 0; i < n; i++) {
        if (mix) {
            void *m = mmap(0, 8192, PROT_READ, MAP_PRIVATE, h, 0);
            assert(m != MAP_FAILED && !munmap(m, 8192));
        }
        assert(!ftruncate(g, 8192) && !ftruncate(g, 0));
    }
    fprintf(stderr, "one pair: %.2f us, %d mappings in each of %d address spaces%s\n", (now() - t) / n * 1e6, 2 * holes, kids + 1,
            mix ? ", a private mapping made and removed before each" : "");
    close(p[1]);
    while (wait(0) > 0) {
    }
    printf("done\n");
    return 0;
}
