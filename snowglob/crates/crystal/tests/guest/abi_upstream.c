// Differences that pinned upstream suites found (tests/upstream: open-posix mmap_21-1, gVisor's getdents tests),
// reduced to the calls themselves. Compared with this host's Linux by `upstream_suites_differences_are_gone` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
static void map(int fd, const char *name, unsigned long flags) {
    errno = 0;
    void *p = (void *)syscall(SYS_mmap, 0, 4096, PROT_READ, flags, fd, 0);
    printf("mmap %s: %s\n", name, p == MAP_FAILED ? strerrorname_np(errno) : "mapped");
    if (p != MAP_FAILED) munmap(p, 4096);
}
static void dents(const char *name, int fd, unsigned long n) {
    static char buf[4096];
    errno = 0;
    long r = syscall(SYS_getdents64, fd, buf, n);
    printf("getdents64 %s: %s\n", name, r < 0 ? strerrorname_np(errno) : r > 0 ? "entries" : "none");
}
int main(void) {
    const char *p = "/tmp/abi_upstream";
    unlink(p);
    int fd = open(p, O_CREAT | O_RDWR | O_EXCL, 0600);
    if (fd < 0 || ftruncate(fd, 4096) || write(fd, "x", 1) != 1) { printf("no file %d\n", errno); return 0; }
    // Every bit: Linux looks first at the size of the huge pages asked for (the bits from 26), and there is none of 2^63 bytes.
    map(fd, "~0", ~0UL);
    map(-1, "anonymous, huge, size 2^63", MAP_PRIVATE | MAP_ANONYMOUS | MAP_HUGETLB | (63UL << 26));
    map(-1, "anonymous, huge, size 2^63, fixed at 0", MAP_PRIVATE | MAP_ANONYMOUS | MAP_HUGETLB | MAP_FIXED | (63UL << 26));
    // Not "fixed at 0" alone: a guest gets EPERM, and so does Linux, except for root of the host (CAP_SYS_RAWIO), as CI runs it.
    map(-1, "anonymous, type 0xf", 0xf | MAP_ANONYMOUS);
    // A count that does not fit in an int is refused, before the directory is read.
    int d = open("/tmp", O_RDONLY | O_DIRECTORY);
    dents("count 2^31", d, 1UL << 31);
    dents("count 2^32 - 1", d, 0xffffffffUL);
    close(d);
    // A descriptor of O_PATH is no open directory to read.
    d = open("/tmp", O_PATH | O_DIRECTORY);
    dents("on O_PATH of a directory", d, 4096);
    close(d);
    d = open(p, O_PATH);
    dents("on O_PATH of a file", d, 4096);
    close(d);
    close(fd);
    unlink(p);
    return 0;
}
