// At the memory limit of a machine the process that goes is chosen as Linux chooses it: the largest by its score, never one at
// -1000; not the process that needed the page. In 64 MiB: natively in a memory group of that size, as root,
//     mkdir /sys/fs/cgroup/memory/t && echo $((64<<20)) > /sys/fs/cgroup/memory/t/memory.limit_in_bytes
//     sh -c 'echo $$ > /sys/fs/cgroup/memory/t/cgroup.procs; exec ./oomvictim'
// (in a group of version 2, memory.max). With an argument, and the right to lower a score, only the case at -1000.
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>
static void adj(int v) {
    FILE *f = fopen("/proc/self/oom_score_adj", "w");
    if (!f || fprintf(f, "%d", v) < 0 || fclose(f)) _exit(90);
}
// In pieces of 8 MiB: a machine of 64 MiB, as one of Linux with that much memory, refuses to map more at once.
static void touch(long mb) {
    for (long done = 0; done < mb; done += 8) {
        long n = mb - done < 8 ? mb - done : 8;
        char *p = mmap(0, n << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (p == MAP_FAILED) _exit(91);
        for (long i = 0; i < n << 20; i += 4096) p[i] = 1;
    }
}
static const char *how(int st) {
    static char b[2][32];
    static int n;
    char *s = b[n++ & 1];
    if (WIFSIGNALED(st)) snprintf(s, 32, "ended by signal %d", WTERMSIG(st));
    else snprintf(s, 32, "exit %d", WEXITSTATUS(st));
    return s;
}
// A holds `a` MiB at score `sa`; then B, at `sb`, uses `b` MiB.
static void one(const char *name, int sa, long a, int sb, long b) {
    int fd[2];
    if (pipe(fd)) exit(1);
    pid_t pa = 0;
    if (a) {
        pa = fork();
        if (pa == 0) {
            adj(sa);
            touch(a);
            write(fd[1], "r", 1);
            for (;;) pause();
        }
        char c;
        if (read(fd[0], &c, 1) != 1) exit(2);
    }
    pid_t pb = fork();
    if (pb == 0) {
        adj(sb);
        touch(b);
        _exit(0);
    }
    int sta = 0, stb;
    waitpid(pb, &stb, 0);
    if (pa) {
        kill(pa, SIGTERM);
        waitpid(pa, &sta, 0);
    }
    printf("%s: B %s", name, how(stb));
    if (pa) printf(", A %s", how(sta));
    printf("\n");
    close(fd[0]);
    close(fd[1]);
}
int main(int argc, char **argv) {
    (void)argv;
    setbuf(stdout, 0);
    // Lowering a score needs a right that a container may not have: with it, B at -1000 is never chosen.
    if (argc > 1) {
        adj(-1000);
        one("B at -1000 needs more than is left", 0, 24, -1000, 52);
        return 0;
    }
    one("A is larger", 0, 36, 0, 40);
    one("A has the higher score", 1000, 8, 0, 60);
    one("B is larger", 0, 8, 0, 70);
    one("B is larger by its score", 0, 20, 500, 48);
    one("B alone", 0, 0, 0, 80);
    return 0;
}
