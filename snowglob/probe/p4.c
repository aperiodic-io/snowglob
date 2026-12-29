#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
// Each way in a process of its own, with a memfd of its own: pages that stay in the file after they are taken out, by st_blocks
// and by the host's Shmem (other processes add noise to Shmem: it is only a hint).
static long blocks(int fd) { struct stat st; fstat(fd, &st); return st.st_blocks * 512 / 4096; }
static long shmem(void) { FILE *f = fopen("/proc/meminfo", "r"); char l[256]; long v = -1; while (fgets(l, sizeof l, f)) if (sscanf(l, "Shmem: %ld", &v) == 1) break; fclose(f); return v / 4; }
static void way(int w, int rounds) {
    long n = 1L << 20, pg = 4096;
    int fd = memfd_create("frames", MFD_CLOEXEC);
    if (ftruncate(fd, n * pg)) exit(1);
    char *a = mmap(0, n * pg, 3, MAP_SHARED | MAP_NORESERVE, fd, 0);
    const char *names[] = {"A half, remove", "D half, dontneed, remove", "E full, remove", "C half, punch hole", "G one byte, remove", "Z half, rest zeroed, remove"};
    for (int r = 0; r < rounds; r++) {
        long s = blocks(fd), m = shmem(), base = 20000 + r * 20000;
        for (long i = 0; i < 5000; i++) {
            char *p = a + (base + i) * pg;
            memset(p, 7, w == 2 ? 4096 : w == 4 ? 1 : 2048);
            if (w == 5) memset(p + 2048, 0, 2048);
            if (w == 3) fallocate(fd, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, (base + i) * pg, pg);
            else { if (w == 1) madvise(p, pg, MADV_DONTNEED); madvise(p, pg, MADV_REMOVE); }
        }
        long left = blocks(fd) - s, sm = shmem() - m;
        sleep(1);
        printf("%-28s round %d: %5ld pages stay of 5000 (Shmem %+ld); a second later %ld (Shmem %+ld)\n", names[w], r, left, sm, blocks(fd) - s, shmem() - m);
    }
    fflush(stdout);
}
int main(void) {
    for (int w = 0; w < 6; w++) {
        if (fork() == 0) { way(w, 3); exit(0); }
        wait(0);
    }
}
