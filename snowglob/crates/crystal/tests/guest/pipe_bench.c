// For `pipe_cost` (abi.rs): bytes through one pipe, written and read in turn. `byte`: 1 byte, `page`: 4096, `full`: 65536 in one
// call each, `many`: 64 writes of 10 bytes and one read. Checks that what comes out is what went in.
#include "t.h"
int main(int argc, char **argv) {
    static char in[65536], out[65536];
    const char *mode = argc > 1 ? argv[1] : "byte";
    int p[2], n = !strcmp(mode, "byte") ? 1 : !strcmp(mode, "page") ? 4096 : !strcmp(mode, "full") ? 65536 : 10;
    int writes = !strcmp(mode, "many") ? 64 : 1, rounds = n == 65536 ? 20000 : writes == 64 ? 4000 : 200000;
    for (int i = 0; i < sizeof in; i++) in[i] = i * 13 + (i >> 8);
    if (pipe(p)) return 1;
    for (int r = 0; r < rounds; r++) {
        for (int i = 0; i < writes; i++) if (write(p[1], in + i * n, n) != n) return 2;
        if (read(p[0], out, sizeof out) != n * writes) return 3;
        if (r % 1000 == 0 && memcmp(in, out, n * writes)) return 4;
    }
    return 0;
}
