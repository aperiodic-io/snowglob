/* Fills private, shared and file-backed pages with the last byte read from stdin and checks them. */
#include "t.h"
int main(void) {
    enum { N = 6 * 4096 }; int f = open("/tmp/x", O_RDWR | O_CREAT, 0600); ftruncate(f, N);
    volatile unsigned char *m[3] = {mmap(0, N, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), mmap(0, N, 3, MAP_SHARED | MAP_ANONYMOUS, -1, 0), mmap(0, N, 3, MAP_SHARED, f, 0)};
    unsigned char c; char out[2] = "?\n"; write(1, "r", 1);
    // A second process shares m[1] and m[2] and has its own copy of m[0]; they take turns.
    int a[2], b[2]; pipe(a); pipe(b); pid_t p = fork();
    if (!p) {
        while (read(a[0], &c, 1) == 1) {
            unsigned char ok = 1;
            for (int k = 1; k < 3; k++) for (int i = 0; i < N; i += 512) { ok &= m[k][i] == c; m[k][i] = c ^ 0x80; }
            for (int i = 0; i < N; i += 512) { m[0][i]++; ok &= m[0][i] == m[0][0]; }
            write(b[1], &ok, 1);
        }
        _exit(0);
    }
    while (read(0, &c, 1) == 1) {
        int bad = 0;
        for (int round = 0; round < 40; round++) {
            for (int k = 0; k < 3; k++) for (int i = 0; i < N; i += 512) m[k][i] = c;
            for (int k = 0; k < 3; k++) for (int i = 0; i < N; i += 512) bad += m[k][i] != c;
            if (round % 4) continue;
            unsigned char ok; write(a[1], &c, 1); read(b[0], &ok, 1); bad += !ok;
            for (int i = 0; i < N; i += 512) bad += m[0][i] != c || m[1][i] != (c ^ 0x80) || m[2][i] != (c ^ 0x80);
        }
        out[0] = bad ? '!' : c; write(1, out, 1);
    }
    return 0;
}
