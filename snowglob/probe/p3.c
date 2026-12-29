#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
// After MADV_REMOVE, does a page still hold what was written: seen through this mapping, a second mapping, and pread?
int main(void) {
    long n = 1L << 16, pg = 4096;
    int fd = memfd_create("p", MFD_CLOEXEC);
    if (ftruncate(fd, n * pg)) return 1;
    char *a = mmap(0, n * pg, 3, MAP_SHARED | MAP_NORESERVE, fd, 0), *b = mmap(0, n * pg, 1, MAP_SHARED, fd, 0);
    const char *names[] = {"half, remove", "full, remove", "half, dontneed, remove", "half via write(), remove"};
    for (int way = 0; way < 4; way++) {
        long here = 0, other = 0, file = 0, base = way * 10000;
        for (long i = 0; i < 5000; i++) {
            char *p = a + (base + i) * pg, c;
            if (way == 3) { char buf[2048]; memset(buf, 7, sizeof buf); if (pwrite(fd, buf, 2048, (base + i) * pg) != 2048) return 2; }
            else memset(p, 7, way == 1 ? 4096 : 2048);
            if (way == 2) madvise(p, pg, MADV_DONTNEED);
            madvise(p, pg, MADV_REMOVE);
            here += p[0] == 7;
            other += b[(base + i) * pg] == 7;
            if (pread(fd, &c, 1, (base + i) * pg) == 1 && c == 7) file++;
        }
        printf("%-26s of 5000 the old byte is still seen: here %ld, in another mapping %ld, by pread %ld\n", names[way], here, other, file);
    }
}
