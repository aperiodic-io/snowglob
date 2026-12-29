// The text of maps and smaps is made as it is read: pieces of any size give the same text, a change in between leaves every line
// whole and the addresses rising, and no reader is refused however many there are. Run here and on Linux.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#define PAGES 16000
static char a[4 << 20], b[4 << 20];
static long whole(const char *path, char *to, long chunk) {
    int f = open(path, O_RDONLY); long n = 0, r;
    while ((r = read(f, to + n, chunk)) > 0) n += r;
    close(f); to[n] = 0; return r < 0 ? -1 : n;
}
// Every line is a range with rising addresses.
static int ordered(const char *t) {
    unsigned long last = 0;
    for (const char *l = t; *l;) {
        unsigned long from, to; char p[8]; const char *end = strchr(l, '\n');
        if (!end || sscanf(l, "%lx-%lx %4s", &from, &to, p) != 3 || from < last || to <= from) return 0;
        last = to; l = end + 1;
    }
    return 1;
}
// Linux may give less than asked for, after a seek above all.
static int exactly(int f, char *to, long n) {
    for (long r; n > 0; to += r, n -= r) if ((r = read(f, to, n)) <= 0) return 0;
    return 1;
}
int main(void) {
    // Nothing may be allocated once the first text is read: it would show in the next.
    static char out[4096]; setvbuf(stdout, out, _IOFBF, sizeof out);
    char *m = mmap(0, PAGES * 4096L, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    for (long i = 0; i < PAGES; i += 2) mprotect(m + i * 4096, 4096, PROT_READ);
    long n = whole("/proc/self/maps", a, 4096);
    printf("maps: ordered %d, more than 500 KB %d\n", ordered(a), n > 500000);
    printf("in pieces of 37: same %d\n", whole("/proc/self/maps", b, 37) == n && !memcmp(a, b, n));
    int f = open("/proc/self/maps", O_RDONLY); char c[64];
    long at = lseek(f, 1000, SEEK_SET); int ok = exactly(f, c, 50) && !memcmp(c, a + 1000, 50);
    printf("lseek: %ld %d\n", at, ok);
    printf("pread: %d, position %ld\n", pread(f, c, 50, 70000) == 50 && !memcmp(c, a + 70000, 50), (long)lseek(f, 0, SEEK_CUR));
    at = lseek(f, 3, SEEK_SET); ok = exactly(f, c, 20) && !memcmp(c, a + 3, 20);
    printf("back: %ld %d\n", at, ok);
    errno = 0; long end = lseek(f, 0, SEEK_END);
    struct stat st; fstat(f, &st);
    printf("to the end: %ld %s, size %ld\n", end, strerror(errno), (long)st.st_size);
    close(f);
    // Half of the mappings go while a reader is in the middle of them.
    f = open("/proc/self/maps", O_RDONLY); long got = read(f, b, 100), r;
    munmap(m, PAGES * 2048L);
    while ((r = read(f, b + got, 1000)) > 0) got += r;
    b[got] = 0; close(f);
    printf("changed while read: ordered %d\n", ordered(b));
    for (long i = 0; i < PAGES; i += 2) mmap(m + i * 4096, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    int fds[40], k = 0;
    for (; k < 40; k++) if ((fds[k] = open("/proc/self/smaps", O_RDONLY)) < 0 || read(fds[k], c, 1) != 1) break;
    printf("%d of 40 readers of smaps\n", k);
    for (int i = 0; i < k; i++) close(fds[i]);
    return 0;
}
