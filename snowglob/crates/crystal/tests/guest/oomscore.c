// /proc/PID/oom_score is what Linux 6.18 computes (fs/proc/base.c, mm/oom_kill.c): (1000 + badness * 1000 / pages) * 2 / 3, with
// pages = MemTotal + SwapTotal, badness = resident pages + page tables + score * (pages / 1000). Printed is whether it agrees, to
// one either way: what the process holds moves a little between the reads.
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static long field(const char *file, const char *name) {
    FILE *f = fopen(file, "r");
    char line[256];
    long v = 0;
    size_t n = strlen(name);
    while (f && fgets(line, sizeof line, f))
        if (!strncmp(line, name, n) && line[n] == ':') v = atol(line + n + 1);
    if (f) fclose(f);
    return v;
}
static long score(void) {
    FILE *f = fopen("/proc/self/oom_score", "r");
    long v = -1;
    if (!f || fscanf(f, "%ld", &v) != 1) v = -2;
    if (f) fclose(f);
    return v;
}
static int adj(int v) {
    FILE *f = fopen("/proc/self/oom_score_adj", "w");
    return f && fprintf(f, "%d", v) > 0 && fclose(f) == 0;
}
static void check(const char *what, int a) {
    long pages = (field("/proc/meminfo", "MemTotal") + field("/proc/meminfo", "SwapTotal")) / 4;
    long held = (field("/proc/self/status", "VmRSS") + field("/proc/self/status", "VmPTE")) / 4;
    long got = score();
    long want = (1000 + (held + a * (pages / 1000)) * 1000 / pages) * 2 / 3;
    printf("%s, score %d: %s\n", what, a, labs(got - want) <= 1 ? "agrees" : "differs");
    if (labs(got - want) > 1) fprintf(stderr, "got %ld, want %ld (pages %ld, held %ld)\n", got, want, pages, held);
}
int main(void) {
    setbuf(stdout, 0);
    check("small", 0);
    int ok = adj(500);
    check("small", 500);
    ok &= adj(1000);
    check("small", 1000);
    // A tenth of the memory, held.
    long n = field("/proc/meminfo", "MemTotal") * 1024 / 10;
    if (n > 64L << 20) n = 64L << 20;
    char *p = mmap(0, n, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    for (long i = 0; p != MAP_FAILED && i < n; i += 4096) p[i] = 1;
    check("holding more", 1000);
    printf("set: %d\n", ok);
    // Fork keeps the score.
    pid_t c = fork();
    if (c == 0) {
        check("child", 1000);
        _exit(0);
    }
    waitpid(c, 0, 0);
    return 0;
}
