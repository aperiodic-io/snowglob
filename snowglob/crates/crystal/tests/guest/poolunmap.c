// Small mappings (a few pages, private, anonymous, no address asked for) are what the native engine's pool gives out without a call to
// our kernel (crates/dome/stub/pool.h). Each way of taking such memory away or replacing it is done here to one of them, a piece of one,
// two at once, a range that begins below the lowest of them, and in a child and in threads: what is left must be what Linux leaves, and
// no later mapping may lie over memory in use. Every step makes 40 new ones first, so that there is a pool again (it begins with the 32nd).
#define _GNU_SOURCE
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
#define P 4096ul
#define N 40
static char *map(unsigned long n) {
    char *p = mmap(0, n * P, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED) {
        puts("NO: mmap");
        exit(1);
    }
    return p;
}
static sigjmp_buf jb;
static volatile int armed;
// Anywhere but in `gone` a fault is a page of this program that was taken away: that is said, and the program ends.
static void segv(int s) {
    (void)s;
    if (armed) siglongjmp(jb, 1);
    static const char m[] = "NO: a page in use was taken away\n";
    write(1, m, sizeof m - 1);
    _exit(3);
}
// 1 if the page at `p` can't be read.
static int gone(volatile char *p) {
    int r = 0;
    if (sigsetjmp(jb, 1))
        r = 1;
    else
        armed = 1, (void)*p;
    armed = 0;
    return r;
}
static char *a[N];
static long bad;
static void fresh(void) {
    for (int i = 0; i < N; i++) {
        a[i] = map(1);
        memset(a[i], i + 1, P);
    }
}
// Every block of `a` that is still there holds its mark on every byte, except those named by `skip`.
static void check(const char *what, int skip1, int skip2) {
    int wrong = 0;
    for (int i = 0; i < N; i++) {
        if (i == skip1 || i == skip2 || !a[i]) continue;
        for (unsigned long j = 0; j < P; j += 512)
            if (a[i][j] != (char)(i + 1)) wrong++;
    }
    // New ones don't lie over anything in use, and come empty.
    char *n[8];
    for (int k = 0; k < 8; k++) {
        n[k] = map(1 + k % 3);
        for (unsigned long j = 0; j < (1 + k % 3) * P; j += 256) wrong += n[k][j] != 0;
        memset(n[k], 0x7f, (1 + k % 3) * P);
    }
    for (int i = 0; i < N; i++) {
        if (i == skip1 || i == skip2 || !a[i]) continue;
        for (unsigned long j = 0; j < P; j += 512)
            if (a[i][j] != (char)(i + 1)) wrong++;
    }
    for (int k = 0; k < 8; k++) munmap(n[k], (1 + k % 3) * P);
    printf("%s %s\n", wrong ? "NO" : "ok", what);
    bad += wrong != 0;
}
static void drop(void) {
    for (int i = 0; i < N; i++)
        if (a[i]) munmap(a[i], P), a[i] = 0;
}
// The lowest of them: below it lies nothing of this program.
static char *lowest(void) {
    char *lo = a[0];
    for (int i = 1; i < N; i++)
        if (a[i] < lo) lo = a[i];
    return lo;
}
static int which(char *p) {
    for (int i = 0; i < N; i++)
        if (a[i] == p) return i;
    return -1;
}
static void step(const char *what, int ok) {
    printf("%s %s\n", ok ? "ok" : "NO", what);
    bad += !ok;
}
static _Atomic int stop;
static _Atomic long foreign, rounds;
// Takes small blocks and gives them back, and checks that nobody else writes there.
static void *churn(void *x) {
    unsigned s = (long)x * 77 + 1;
    char me = (long)x + 101;
    while (!stop) {
        s = s * 1103515245 + 12345;
        unsigned long n = 1 + (s >> 16) % 8;
        char *p = map(n);
        for (unsigned long i = 0; i < n; i++) {
            volatile char *q = p + i * P;
            if (*q) foreign++;
            *q = me;
        }
        sched_yield();
        for (unsigned long i = 0; i < n; i++)
            if (*(volatile char *)(p + i * P) != me) foreign++;
        munmap(p, n * P);
        rounds++;
    }
    return 0;
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction sa = {.sa_handler = segv, .sa_flags = SA_NODEFER};
    sigaction(SIGSEGV, &sa, 0);

    fresh();
    int k = 35;
    madvise(a[k], P, MADV_DONTNEED);
    step("DONTNEED on one: it reads zero", a[k][0] == 0 && a[k][P - 1] == 0);
    check("DONTNEED on one: the others keep theirs", k, -1);
    drop();

    fresh();
    char *b = map(3);
    memset(b, 9, 3 * P);
    munmap(b + P, P);
    step("the middle page of three unmapped: it is gone, the others stay", gone(b + P) && b[0] == 9 && b[2 * P] == 9);
    check("the middle page of three unmapped", -1, -1);
    munmap(b, P), munmap(b + 2 * P, P);
    drop();

    fresh();
    b = map(3);
    memset(b, 9, 3 * P);
    munmap(b, P);
    step("the first page of three unmapped", gone(b) && b[P] == 9 && b[2 * P] == 9);
    munmap(b + P, 2 * P);
    step("the rest of them unmapped at once", gone(b + P) && gone(b + 2 * P));
    check("a block unmapped in two pieces", -1, -1);
    drop();

    fresh();
    // Two neighbours at once, wherever they lie.
    int x = -1, y = -1;
    for (int i = 32; i < N && x < 0; i++)
        for (int j = 32; j < N; j++)
            if (a[j] == a[i] + P) {
                x = i, y = j;
                break;
            }
    if (x >= 0) {
        munmap(a[x], 2 * P);
        step("two neighbours unmapped in one call", gone(a[x]) && gone(a[y]));
        check("two neighbours unmapped in one call", x, y);
        a[x] = a[y] = 0;
    } else {
        step("two neighbours unmapped in one call", 1);
        check("two neighbours unmapped in one call", -1, -1);
    }
    drop();

    fresh();
    k = 36;
    char *o = a[k], *n = mremap(o, P, 3 * P, MREMAP_MAYMOVE);
    step("mremap larger: the mark moves along, the rest is zero", n != MAP_FAILED && n[0] == k + 1 && n[P] == 0 && n[2 * P] == 0 && (n == o || gone(o)));
    a[k] = 0;
    check("mremap larger", k, -1);
    munmap(n, 3 * P);
    drop();

    fresh();
    b = map(3);
    memset(b, 9, 3 * P);
    n = mremap(b, 3 * P, P, 0);
    step("mremap smaller: the end is gone", n == b && b[0] == 9 && gone(b + P) && gone(b + 2 * P));
    check("mremap smaller", -1, -1);
    munmap(b, P);
    drop();

    fresh();
    x = 33, y = 37;
    n = mremap(a[x], P, P, MREMAP_MAYMOVE | MREMAP_FIXED, a[y]);
    step("mremap of one onto another: that one holds the first's mark, the first is gone", n == a[y] && n[0] == x + 1 && gone(a[x]));
    a[x] = 0;
    check("mremap of one onto another", y, -1);
    drop();

    fresh();
    k = 38;
    n = mmap(a[k], P, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    step("MAP_FIXED over one: it is new and empty", n == a[k] && n[0] == 0);
    check("MAP_FIXED over one", k, -1);
    drop();

    fresh();
    // From two pages below the lowest of them over it and the one above.
    char *lo = lowest();
    x = which(lo), y = which(lo + P);
    n = mmap(lo - 2 * P, 4 * P, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    step("MAP_FIXED from below the lowest: what it covers is empty", n == lo - 2 * P && lo[0] == 0 && lo[P] == 0);
    check("MAP_FIXED from below the lowest", x, y);
    munmap(lo - 2 * P, 4 * P);
    a[x] = 0;
    if (y >= 0) a[y] = 0;
    drop();

    fresh();
    lo = lowest();
    x = which(lo), y = which(lo + P);
    munmap(lo - 2 * P, 3 * P);
    step("munmap from below the lowest: it is gone, the one above stays", gone(lo) && (y < 0 || lo[P] == y + 1));
    check("munmap from below the lowest", x, -1);
    a[x] = 0;
    drop();

    fresh();
    k = 34;
    mprotect(a[k], P, PROT_READ);
    munmap(a[k], P);
    step("munmap after mprotect: it is gone", gone(a[k]));
    a[k] = 0;
    check("munmap after mprotect", -1, -1);
    drop();

    // A child that takes its copies away: the parent keeps its own, and the child's new ones are empty.
    fresh();
    pid_t c = fork();
    if (!c) {
        bad = 0;
        lo = lowest();
        madvise(lo - P, 20 * P, MADV_DONTNEED);
        for (int i = 32; i < N; i++) munmap(a[i], P);
        for (int i = 0; i < 32; i++) memset(a[i], 0x55, P);
        char *m[16];
        int wrong = 0;
        for (int i = 0; i < 16; i++) {
            m[i] = map(1 + i % 4);
            wrong += m[i][0] != 0;
            memset(m[i], 0x66, (1 + i % 4) * P);
        }
        for (int i = 0; i < 32; i++) wrong += a[i][0] != 0x55;
        _exit(wrong ? 2 : 0);
    }
    int st;
    waitpid(c, &st, 0);
    step("a child that gives its copies back", WIFEXITED(st) && WEXITSTATUS(st) == 0);
    check("the parent after the child", -1, -1);
    // And the other way round: the parent gives back, the child's copies stay.
    int pp[2];
    pipe(pp);
    c = fork();
    if (!c) {
        char z;
        read(pp[0], &z, 1);
        int wrong = 0;
        for (int i = 0; i < N; i++)
            for (unsigned long j = 0; j < P; j += 512) wrong += a[i][j] != (char)(i + 1);
        _exit(wrong ? 2 : 0);
    }
    lo = lowest();
    madvise(lo - P, 20 * P, MADV_DONTNEED);
    for (int i = 32; i < N; i++) munmap(a[i], P), a[i] = 0;
    char *m = map(2);
    memset(m, 0x44, 2 * P);
    write(pp[1], "", 1);
    waitpid(c, &st, 0);
    step("a parent that gives its blocks back: the child keeps its copies", WIFEXITED(st) && WEXITSTATUS(st) == 0);
    munmap(m, 2 * P);
    close(pp[0]), close(pp[1]);
    drop();

    // Threads that take and give back small blocks while this one takes its own away in the ways above.
    pthread_t t[2];
    for (long i = 0; i < 2; i++) pthread_create(&t[i], 0, churn, (void *)i);
    int wrong = 0;
    for (int r = 0; r < 200; r++) {
        fresh();
        switch (r % 5) {
        // Only its own blocks: the other threads' may lie anywhere beside them.
        case 0:
            for (int i = 32; i < N; i++)
                if ((y = which(a[i] + P)) >= 0) {
                    munmap(a[i], 2 * P);
                    a[i] = a[y] = 0;
                    break;
                }
            break;
        case 1: mmap(a[37], P, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0); memset(a[37], 38, P); break;
        case 2: mremap(a[33], P, P, MREMAP_MAYMOVE | MREMAP_FIXED, a[34]); a[33] = 0; a[34][0] = 35; break;
        case 3: madvise(a[35], P, MADV_DONTNEED); memset(a[35], 36, P); break;
        case 4: n = mremap(a[36], P, 2 * P, MREMAP_MAYMOVE); munmap(n, 2 * P); a[36] = 0; break;
        }
        for (int i = 0; i < N; i++)
            if (a[i] && a[i][0] != (char)(i + 1)) wrong++;
        drop();
    }
    stop = 1;
    for (int i = 0; i < 2; i++) pthread_join(t[i], 0);
    if (wrong || foreign || !rounds) printf("wrong %d foreign %ld rounds %ld\n", wrong, (long)foreign, (long)rounds);
    step("beside threads at work: nobody's memory is given out twice", !wrong && !foreign && rounds > 0);
    printf("%s\n", bad ? "NO" : "done");
    return bad != 0;
}
