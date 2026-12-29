// gens FILE GEN BLOCKS: write generation GEN into every block, from the first to the last. gens FILE: is the file what a
// moment of that would be? The first blocks have one generation, the rest the one before, and no block has two.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
static unsigned long b[512];
int main(int c, char **v) {
    int f = open(v[1], O_RDWR | O_CREAT, 0644);
    if (c > 2) {
        long g = atol(v[2]), n = atol(v[3]);
        for (long i = 0; i < n; i++) {
            for (int k = 0; k < 512; k++) b[k] = g << 32 | i;
            if (pwrite(f, b, 4096, i * 4096) != 4096) return puts("write failed"), 1;
        }
        printf("wrote %ld\n", g);
        return 0;
    }
    long n = lseek(f, 0, SEEK_END) / 4096, first = -1, last = -1, turns = 0;
    for (long i = 0; i < n; i++) {
        if (pread(f, b, 4096, i * 4096) != 4096) return puts("BAD read"), 1;
        for (int k = 1; k < 512; k++) if (b[k] != b[0]) return printf("BAD block %ld has two generations\n", i), 1;
        long g = b[0] >> 32;
        if ((b[0] & 0xffffffff) != (unsigned long)i) return printf("BAD block %ld is another one\n", i), 1;
        if (first < 0) first = last = g;
        if (g != last) { if (g != last - 1 || turns++) return printf("BAD order at %ld: %ld after %ld\n", i, g, last), 1; last = g; }
    }
    printf("good %ld %ld %ld\n", first, last, n);
}
