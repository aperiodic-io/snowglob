// private file mappings: copy on write, zero tail, SIGBUS past the end, sharing of later file writes
#include "t.h"
#include <setjmp.h>
static sigjmp_buf jb;
static void h(int s) { siglongjmp(jb, s); }
#define TRY(x) do { int s_ = sigsetjmp(jb, 1); if (!s_) { x; out("%s: ok\n", #x); } else out("%s: %s\n", #x, sname(s_)); } while (0)
int main(void) {
    signal(SIGSEGV, h); signal(SIGBUS, h);
    int fd = MUST(open("f", O_RDWR | O_CREAT, 0644));
    char page[4096]; memset(page, 'a', sizeof page);
    MUST(write(fd, page, 4096)); MUST(write(fd, "tail", 4));
    volatile char *p = mmap(0, 4 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
    OK(p != MAP_FAILED);
    out("%c %c %d\n", p[0], p[4096], p[4100]);
    p[0] = 'X'; p[4100] = 'T';
    char b[8] = {0};
    MUST(pread(fd, b, 1, 0)); out("file still %c, map %c\n", b[0], p[0]);
    OK(lseek(fd, 0, SEEK_END) == 4100);
    TRY(p[8192]);
    TRY(p[3 * 4096] = 1);
    volatile char *ro = mmap(0, 4096, PROT_READ, MAP_PRIVATE, fd, 0);
    TRY(ro[0] = 1);
    close(fd);
    out("%c after close\n", ro[1]);
    R(munmap((void *)ro, 4096));
    TRY(ro[0]);
    int r = MUST(open("f", O_RDONLY));
    E(mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, r, 0));
    R(mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, r, 0));
    int w = MUST(open("f", O_WRONLY));
    R(mmap(0, 4096, PROT_READ, MAP_PRIVATE, w, 0));
    char *off = mmap(0, 4096, PROT_READ, MAP_PRIVATE, r, 4096);
    out("%.4s\n", off);
    R(mmap(0, 4096, PROT_READ, MAP_PRIVATE, r, 100));
    MUST(unlink("f")); out("%.4s after unlink\n", off);
    return 0;
}
