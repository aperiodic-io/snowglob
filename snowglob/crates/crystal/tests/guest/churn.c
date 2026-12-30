// Changes a little of everything, step after step, in a fixed order: for the chain of states that a durable commit stores as changes
// to the one before (abi.rs, a_chain_of_changes_is_the_machine). The same page is written again and again, mappings come and go in the
// middle, processes end and others take their place, a child writes a page that it shares with its parent, and files are made,
// written, cut short, renamed and deleted. At the end it says what it sees, which a plain run says too.
#include "t.h"
#define PAGES 512
static unsigned long x = 88172645463325252ul;
static unsigned long next(void) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; return x; }
static unsigned long sum(const char *p, long n) { unsigned long s = 0; for (long i = 0; i < n; i += 8) s = s * 31 + *(unsigned long *)(p + i); return s; }
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    char *mem = mmap(0, PAGES * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    char *maps[8] = {0};
    pid_t kids[4] = {0};
    mkdir("/tmp", 0777);
    for (int step = 0; step < 3000; step++) {
        switch (next() % 8) {
        case 0: case 1: { // A few pages, and one of them always the same.
            mem[0] = step;
            // Read before it is written, as most programs do: a page that is mapped for reading must not become writable in place.
            for (int i = next() % 8; i >= 0; i--) { unsigned long *p = (unsigned long *)(mem + next() % PAGES * 4096 + next() % 4088); *p = *(volatile unsigned long *)p + next(); }
            break;
        }
        case 2: { // A mapping in the middle comes or goes.
            int i = next() % 8;
            if (maps[i]) { munmap(maps[i], 16 * 4096); maps[i] = 0; }
            else { maps[i] = mmap(0, 16 * 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); memset(maps[i] + next() % 16 * 4096, step, 4096); }
            break;
        }
        case 3: { // A process ends, or another one takes its place; it writes what it shares with its parent.
            int i = next() % 4;
            if (kids[i]) { kill(kids[i], 9); waitpid(kids[i], 0, 0); kids[i] = 0; }
            else if (!(kids[i] = fork())) { mem[4096 * 7] = 'k'; for (;;) { mem[4096 * 7 + 1]++; usleep(1000); } }
            break;
        }
        case 4: { // A child that writes a shared page and ends at once.
            pid_t k = fork();
            if (!k) { mem[4096 * 3] = 'c'; _exit(0); }
            waitpid(k, 0, 0);
            break;
        }
        case 5: { // A file is made or written.
            char n[32]; snprintf(n, sizeof n, "/tmp/f%lu", next() % 8);
            int f = open(n, O_CREAT | O_WRONLY, 0644); char b[3000]; memset(b, step, sizeof b);
            pwrite(f, b, next() % sizeof b, next() % 20000); close(f);
            break;
        }
        case 6: { // Cut short, or renamed.
            char a[32], b[32]; snprintf(a, sizeof a, "/tmp/f%lu", next() % 8); snprintf(b, sizeof b, "/tmp/f%lu", next() % 8);
            if (next() & 1) truncate(a, next() % 9000); else rename(a, b);
            break;
        }
        case 7: { // Deleted.
            char a[32]; snprintf(a, sizeof a, "/tmp/f%lu", next() % 8); unlink(a);
            break;
        }
        }
    }
    for (int i = 0; i < 4; i++) if (kids[i]) { kill(kids[i], 9); waitpid(kids[i], 0, 0); }
    unsigned long s = sum(mem, PAGES * 4096);
    for (int i = 0; i < 8; i++) if (maps[i]) s = s * 7 + sum(maps[i], 16 * 4096);
    for (int i = 0; i < 8; i++) {
        char n[32], b[30000]; snprintf(n, sizeof n, "/tmp/f%d", i);
        int f = open(n, O_RDONLY); if (f < 0) { s = s * 3; continue; }
        long r = read(f, b, sizeof b); close(f); s = s * 5 + r;
        for (long j = 0; j < r; j++) s = s * 131 + (unsigned char)b[j];
    }
    printf("%lx\n", s);
    return 0;
}
