// copy on write across nested forks, large zero-filled areas, MADV_DONTNEED
#include "t.h"
static long sum(const unsigned char *p, size_t n) { long s = 0; for (size_t i = 0; i < n; i += 4096) s += p[i]; return s; }
int main(void) {
    size_t n = 16 << 20;
    unsigned char *p = mmap(0, n, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    OK(p != MAP_FAILED);
    R(sum(p, n));
    for (size_t i = 0; i < n; i += 4096) p[i] = 1;
    R(sum(p, n));
    pid_t a = MUST(fork());
    if (!a) {
        for (size_t i = 0; i < n / 2; i += 4096) p[i] = 2;
        pid_t b = MUST(fork());
        if (!b) { memset(p, 0, n); p[0] = 5; out("grandchild %ld\n", sum(p, n)); _exit(0); }
        reap("grandchild", b);
        out("child %ld\n", sum(p, n));
        _exit(0);
    }
    reap("child", a);
    out("parent %ld\n", sum(p, n));
    R(madvise(p, n / 2, MADV_DONTNEED));
    R(sum(p, n));
    R(madvise(p + 1, 4096, MADV_DONTNEED));
    void *huge = mmap(0, 1UL << 36, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    OK(huge != MAP_FAILED); R(munmap(huge, 1UL << 36));
    // the raw call: musl's sbrk only answers sbrk(0)
    char *h = (char *)syscall(SYS_brk, 0); OK((char *)syscall(SYS_brk, h + 10000) == h + 10000); memset(h, 7, 10000);
    OK((char *)syscall(SYS_brk, h) == h); OK((char *)syscall(SYS_brk, 1) == h);
    return 0;
}
