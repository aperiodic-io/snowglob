#define _GNU_SOURCE
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
static long blocks(int fd) { struct stat st; fstat(fd, &st); return st.st_blocks * 512 / 4096; }
int main(void) {
    long n = 1L << 20, pg = 4096;  // 4 GiB of address, as an arena
    int fd = memfd_create("frames", MFD_CLOEXEC);
    ftruncate(fd, n * pg);
    char *a = mmap(0, n * pg, 3, MAP_SHARED | MAP_NORESERVE, fd, 0);
    for (int way = 0; way < 3; way++) {
        long s = blocks(fd), bad = 0;
        for (long i = 0; i < 5000; i++) {
            char *p = a + (way * 10000 + i) * pg;
            memset(p, 7, 2048);
            if (way == 1) memset(p, 7, 4096);
            if (madvise(p, pg, MADV_REMOVE)) bad++;
        }
        printf("way %d: %ld pages stay of 5000, %ld madvise failed\n", way, blocks(fd) - s, bad);
    }
    // In threads? and the order: pages next to each other in a 2 MiB range
    long s = blocks(fd);
    for (long i = 0; i < 512; i++) memset(a + (40000 + i) * pg, 7, 2048);
    printf("512 touched: %ld\n", blocks(fd) - s);
    for (long i = 0; i < 512; i++) madvise(a + (40000 + i) * pg, pg, MADV_REMOVE);
    printf("after remove: %ld\n", blocks(fd) - s);
}
