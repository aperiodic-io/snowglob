#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
// What a memfd keeps after its first use on this kernel: by how many pages that first use wrote, and in a second file.
static long blocks(int fd) { struct stat st; fstat(fd, &st); return st.st_blocks * 512 / 4096; }
static char *file(int *fd) { *fd = memfd_create("frames", MFD_CLOEXEC); if (ftruncate(*fd, (1L << 20) * 4096)) exit(1); return mmap(0, (1L << 20) * 4096, 3, MAP_SHARED | MAP_NORESERVE, *fd, 0); }
static long use(char *a, int fd, long from, long n) {
    long s = blocks(fd);
    for (long i = from; i < from + n; i++) { memset(a + i * 4096, 7, 2048); madvise(a + i * 4096, 4096, MADV_REMOVE); }
    return blocks(fd) - s;
}
int main(void) {
    long first[] = {1, 10, 100, 1000, 3000};
    for (int k = 0; k < 5; k++) {
        if (fork() == 0) {
            int fd, fd2; char *a = file(&fd);
            long x = use(a, fd, 100000, first[k]), y = use(a, fd, 200000, 5000);
            char *b = file(&fd2);
            long z = use(b, fd2, 100000, 5000);
            printf("first use of %4ld pages keeps %4ld; then 5000 more keep %4ld; a second file of the same process keeps %4ld of 5000\n", first[k], x, y, z);
            exit(0);
        }
        wait(0);
    }
}
