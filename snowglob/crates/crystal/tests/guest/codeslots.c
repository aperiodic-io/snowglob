/* Processes that keep rewriting and running the same page, which starts out as one shared frame. */
#include "t.h"
typedef int (*fn)(void);
enum { N = 3 };
static unsigned *code[N];
static void put(int k, int v) { /* mov $v, %eax; ret */
    code[k][0] = 0xb8 | (unsigned)v << 8; code[k][1] = 0xc300;
    __builtin___clear_cache((char *)code[k], (char *)code[k] + 8);
}
static int check(int v) { int bad = 0; for (int k = 0; k < N; k++) bad += ((fn)code[k])() != v + k; return bad; }
static void fill(int v) { for (int k = 0; k < N; k++) put(k, v + k); }
int main(void) {
    for (int k = 0; k < N; k++) code[k] = mmap(0, 4096, 7, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    unsigned char c; char out[2] = "?\n"; write(1, "r", 1);
    while (read(0, &c, 1) == 1) {
        int bad = 0;
        for (int round = 0; round < 12; round++) {
            int base = c + round * 8, a[2], b[2]; pipe(a); pipe(b);
            fill(base); if (round & 1) bad += check(base); /* else the child is first to run it */
            pid_t p = fork();
            if (!p) {
                int e = 0; char t;
                for (int i = 0; i < 3; i++) {
                    e += check(i ? base + 900 + i * 8 : base); /* what the parent wrote since is not ours */
                    write(b[1], "x", 1); read(a[0], &t, 1);
                    e += check(i ? base + 900 + i * 8 : base);
                    fill(base + 900 + (i + 1) * 8);
                }
                _exit(e != 0);
            }
            for (int i = 0; i < 3; i++) {
                char t; read(b[0], &t, 1); bad += check(base + i * 8);
                fill(base + (i + 1) * 8); if (i != 1) bad += check(base + (i + 1) * 8);
                write(a[1], "x", 1);
            }
            int st; waitpid(p, &st, 0); bad += st != 0; bad += check(base + 24);
            close(a[0]); close(a[1]); close(b[0]); close(b[1]);
        }
        out[0] = bad ? '!' : c; write(1, out, 1);
    }
    return 0;
}
