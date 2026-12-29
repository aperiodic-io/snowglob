// Differences that pinned upstream suites found (tests/upstream: gVisor's getdents tests),
// reduced to the calls themselves. Compared with this host's Linux by `upstream_suites_differences_are_gone` (abi.rs).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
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
