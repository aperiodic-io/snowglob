// A private page copied before its file was cut stays readable here, where Linux sends SIGBUS
// (gVisor MMapDeathTest.TruncateAfterCOWBreak). Map private, write to a page (the copy), cut the
// file below it, read or write the page: SIGBUS, also in a child after fork. A page within the new
// end stays readable, and a page never copied was already refused. Compared with this host's Linux
// by `a_private_page_copied_before_a_cut_is_bus` (abi.rs).
#include "t.h"
static sigjmp_buf jb;
static volatile long addr;
static volatile int code, sig;
static void bus(int s, siginfo_t *i, void *u) { sig = s; addr = (long)i->si_addr; code = i->si_code; siglongjmp(jb, 1); }
// Map `len` bytes of `f` private, write `at` (the copy), cut to `cut`, then touch `at` again.
// Prints whether the touch raised SIGBUS and at what address.
static void one(const char *what, off_t len, off_t at, off_t cut, int dowrite) {
    int f = memfd_create("t", 0);
    assert(f >= 0 && !ftruncate(f, len) && pwrite(f, "abcdefgh", 8, at) == 8);
    volatile char *p = mmap(0, len, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
    assert(p != MAP_FAILED);
    p[at] = 'Z';
    assert(!ftruncate(f, cut));
    if (!sigsetjmp(jb, 1)) {
        if (dowrite) p[at] = 'Y';
        else (void)p[at];
        printf("%s: no signal\n", what);
    } else {
        printf("%s: sig %d code %d addr %d\n", what, sig, code, addr == (long)(p + at));
    }
    assert(!munmap((void *)p, len) && !close(f));
}
// The child copies a page, the parent cuts the file below it, the child reads the page.
static void after_fork(void) {
    int f = memfd_create("f", 0);
    assert(f >= 0 && !ftruncate(f, 8192) && pwrite(f, "abcdefgh", 8, 4096) == 8);
    int go[2], back[2];
    assert(!pipe(go) && !pipe(back));
    pid_t p = fork();
    assert(p >= 0);
    if (!p) {
        volatile char *m = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
        assert(m != MAP_FAILED);
        m[4096] = 'Z';
        char c;
        assert(write(go[1], "r", 1) == 1 && read(back[0], &c, 1) == 1);
        struct sigaction a = {0};
        a.sa_sigaction = bus;
        a.sa_flags = SA_SIGINFO | SA_NODEFER;
        sigaction(SIGBUS, &a, 0);
        if (!sigsetjmp(jb, 1)) {
            (void)m[4096];
            printf("child after fork: no signal\n");
        } else {
            printf("child after fork: sig %d code %d addr %d\n", sig, code, addr == (long)(m + 4096));
        }
        _exit(0);
    }
    char c;
    assert(read(go[0], &c, 1) == 1);
    assert(!ftruncate(f, 4096));
    assert(write(back[1], "g", 1) == 1);
    int st;
    assert(waitpid(p, &st, 0) == p && WIFEXITED(st) && WEXITSTATUS(st) == 0);
    close(f), close(go[0]), close(go[1]), close(back[0]), close(back[1]);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction a = {0};
    a.sa_sigaction = bus;
    a.sa_flags = SA_SIGINFO | SA_NODEFER;
    sigaction(SIGBUS, &a, 0);
    // Copied page beyond the cut: SIGBUS on read and on write.
    one("copied read", 8192, 4096, 4096, 0);
    one("copied write", 8192, 4096, 4096, 1);
    // Copied page within the new end: no signal.
    one("copied within", 8192, 0, 4096, 0);
    // Never copied, beyond the cut: SIGBUS as before.
    int f = memfd_create("n", 0);
    assert(f >= 0 && !ftruncate(f, 8192));
    volatile char *p = mmap(0, 8192, PROT_READ, MAP_PRIVATE, f, 0);
    assert(p != MAP_FAILED && !ftruncate(f, 4096));
    if (!sigsetjmp(jb, 1)) {
        (void)p[4096];
        printf("untouched beyond: no signal\n");
    } else {
        printf("untouched beyond: sig %d code %d addr %d\n", sig, code, addr == (long)(p + 4096));
    }
    assert(!munmap((void *)p, 8192) && !close(f));
    after_fork();
    return 0;
}
