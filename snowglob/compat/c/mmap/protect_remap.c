// mprotect, munmap splitting, MAP_FIXED, MAP_FIXED_NOREPLACE, mremap, mincore-free error codes
#include "t.h"
#include <setjmp.h>
static sigjmp_buf jb;
static void h(int s, siginfo_t *i, void *c) { siglongjmp(jb, s == SIGSEGV ? i->si_code : 100); }
#define TRY(x) do { int s_ = sigsetjmp(jb, 1); if (!s_) { x; out("%s: ok\n", #x); } \
    else out("%s: %s\n", #x, s_ == SEGV_MAPERR ? "MAPERR" : s_ == SEGV_ACCERR ? "ACCERR" : "other"); } while (0)
#define PG 4096
int main(void) {
    struct sigaction sa = {.sa_sigaction = h, .sa_flags = SA_SIGINFO};
    sigaction(SIGSEGV, &sa, 0); sigaction(SIGBUS, &sa, 0);
    int an = MAP_PRIVATE | MAP_ANONYMOUS, rw = PROT_READ | PROT_WRITE;
    volatile char *p = mmap(0, 8 * PG, rw, an, -1, 0);
    for (int i = 0; i < 8; i++) p[i * PG] = i + 1;
    R(mprotect((void *)(p + PG), PG, PROT_READ));
    TRY(p[PG]); TRY(p[PG] = 9); TRY(p[2 * PG] = 9);
    R(mprotect((void *)(p + PG), PG, PROT_NONE)); TRY(p[PG]);
    R(mprotect((void *)(p + PG), PG, rw)); R(p[PG]);
    R(munmap((void *)(p + 3 * PG), PG)); TRY(p[3 * PG]); R(p[4 * PG]);
    R(mprotect((void *)p, 8 * PG, PROT_READ));
    R(munmap((void *)(p + 3 * PG), PG));
    R(munmap((void *)(p + 1), PG)); R(munmap((void *)p, 0));
    R(syscall(SYS_mprotect, p + 1, PG, rw));
    OK(mmap((void *)(p + 3 * PG), PG, rw, an | MAP_FIXED, -1, 0) == p + 3 * PG); R(p[3 * PG]);
    OK(mmap((void *)(p + 4 * PG), PG, rw, an | MAP_FIXED, -1, 0) == p + 4 * PG); R(p[4 * PG]);
    R(mmap((void *)p, PG, rw, an | MAP_FIXED_NOREPLACE, -1, 0));
    R(mmap((void *)(p + 1), PG, rw, an | MAP_FIXED, -1, 0));
    R(mmap(0, 0, rw, an, -1, 0)); R(mmap(0, PG, rw, MAP_ANONYMOUS, -1, 0)); R(mmap(0, PG, rw, MAP_PRIVATE, -1, 0));
    char *q = mmap(0, 2 * PG, rw, an, -1, 0); strcpy(q, "moved"); strcpy(q + PG, "two");
    char *r = mremap(q, 2 * PG, 64 * PG, MREMAP_MAYMOVE);
    OK(r != MAP_FAILED); out("%s %s %d\n", r, r + PG, r[63 * PG]);
    OK(mremap(r, 64 * PG, PG, 0) == r); TRY(((volatile char *)r)[PG]);
    char *t = mmap(0, 4 * PG, PROT_NONE, an, -1, 0);
    OK(mremap(r, PG, PG, MREMAP_MAYMOVE | MREMAP_FIXED, t + PG) == t + PG); out("%s\n", t + PG); TRY(((volatile char *)r)[0]);
    R(mremap(t + 1, PG, 2 * PG, 0));
    TRY(*(volatile int *)16);
    return 0;
}
