// A mapping of a file may not grow past offset 2^63: our stored state has no room for it, and a machine that has one is
// refused when it is read back. Linux counts in pages and allows it; here EINVAL, as Linux says where its count would wrap.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
int main(void) {
    int f = open("/tmp/mr", O_RDWR | O_CREAT, 0600); off_t top = 0x7fffffffffffe000LL - 4096;
    char *p = mmap(0, 4096, PROT_READ, MAP_SHARED, f, top); if (p == MAP_FAILED) { printf("map %s\n", strerror(errno)); return 1; }
    char *q = mremap(p, 4096, 4096 * 2, MREMAP_MAYMOVE); printf("grow to the last offset: %s\n", q == MAP_FAILED ? strerror(errno) : "ok"); if (q != MAP_FAILED) p = q;
    q = mremap(p, 8192, 4096 * 8, MREMAP_MAYMOVE); printf("grow past it: %s\n", q == MAP_FAILED ? strerror(errno) : "ok"); if (q != MAP_FAILED) p = q;
    q = mremap(p, 4096, 4096 * 2, MREMAP_MAYMOVE | MREMAP_FIXED, (void *)0x200000000000); printf("move and grow: %s\n", q == MAP_FAILED ? strerror(errno) : "ok");
    fflush(stdout); write(1, "ready\n", 6); char c; read(0, &c, 1); return 0;
}
