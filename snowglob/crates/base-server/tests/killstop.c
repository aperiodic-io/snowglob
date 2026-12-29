// Loaded before libc by killstop.py: while the first word of the file FLAKY is not 0, every third write or flush of a file below FLAKY_DIR fails with EIO.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <fcntl.h>
#include <unistd.h>
// Mapped at the start, since the server shuts itself off from other files: whether calls fail now, how many came since, how many failed.
static unsigned *t;
static const char *d;
__attribute__((constructor)) static void start(void) {
    int f = getenv("FLAKY") ? open(getenv("FLAKY"), O_RDWR | O_CLOEXEC) : -1;
    if (f < 0) return;
    void *m = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    if (m == MAP_FAILED || !(d = getenv("FLAKY_DIR"))) abort();
    t = m; close(f);
}
static int fails(int fd) {
    if (!t || !__atomic_load_n(t, __ATOMIC_ACQUIRE)) return 0;
    char l[64], p[PATH_MAX]; snprintf(l, 64, "/proc/self/fd/%d", fd);
    ssize_t k = readlink(l, p, sizeof p - 1);
    if (k < 0 || (p[k] = 0, strncmp(p, d, strlen(d)))) return 0;
    if (__atomic_add_fetch(t + 1, 1, __ATOMIC_RELAXED) % 3) return 0;
    __atomic_add_fetch(t + 2, 1, __ATOMIC_RELAXED);
    errno = EIO; return 1;
}
#define REAL(name) static __typeof__(name) *real; if (!real) real = dlsym(RTLD_NEXT, #name)
ssize_t pwrite64(int fd, const void *b, size_t n, off64_t at) { REAL(pwrite64); return fails(fd) ? -1 : real(fd, b, n, at); }
int fsync(int fd) { REAL(fsync); return fails(fd) ? -1 : real(fd); }
int fdatasync(int fd) { REAL(fdatasync); return fails(fd) ? -1 : real(fd); }
