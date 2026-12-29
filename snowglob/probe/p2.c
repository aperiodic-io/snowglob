#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
static long blocks(int fd) { struct stat st; fstat(fd, &st); return st.st_blocks * 512 / 4096; }
int main(void) {
    long n = 1L << 20, pg = 4096, base = 0;
    int fd = memfd_create("frames", MFD_CLOEXEC);
    if (ftruncate(fd, n * pg)) return 1;
    char *a = mmap(0, n * pg, 3, MAP_SHARED | MAP_NORESERVE, fd, 0);
    const char *names[] = {"A half, remove", "B half, rest zeroed, remove", "C half, punch hole", "D half, dontneed, remove",
                           "E full, remove", "F half every 16th, remove", "G one byte, remove", "H half, remove twice",
                           "I half, remove 16 pages around"};
    for (int way = 0; way < 9; way++) {
        base += 20000;
        long s = blocks(fd);
        for (long i = 0; i < 5000; i++) {
            long at = base + (way == 5 ? i * 16 : i);
            char *p = a + at * pg;
            memset(p, 7, way == 4 ? 4096 : way == 6 ? 1 : 2048);
            if (way == 1) memset(p + 2048, 0, 2048);
            if (way == 2) fallocate(fd, FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE, at * pg, pg);
            else if (way == 3) { madvise(p, pg, MADV_DONTNEED); madvise(p, pg, MADV_REMOVE); }
            else if (way == 8) madvise(a + (at & ~15L) * pg, 16 * pg, MADV_REMOVE);
            else { madvise(p, pg, MADV_REMOVE); if (way == 7) madvise(p, pg, MADV_REMOVE); }
        }
        long left = blocks(fd) - s;
        madvise(a + base * pg, 16 * 5000 * pg, MADV_REMOVE);
        printf("%-32s %5ld pages stay of 5000; after removing the whole range %ld\n", names[way], left, blocks(fd) - s);
    }
}
