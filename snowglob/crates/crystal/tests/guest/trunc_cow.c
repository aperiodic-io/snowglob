// A private page copied before its file was cut stays readable here, where Linux sends SIGBUS
// (gVisor MMapDeathTest.TruncateAfterCOWBreak). Map private, write to a page (the copy), cut the
// file below it, read or write the page: SIGBUS, also in a child after fork. A page within the new
// end stays readable, and a page never copied was already refused. A copy wholly past the new end is gone for good, as on
// Linux: when the file grows again, the page reads the file. Compared with this host's Linux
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
// The file grows again after the cut: Linux threw the copy of a page wholly past the new end away, and the page reads the
// file again (zeroes). The copy of the page that holds the new end stays, as does a copy before it; a copy in a child after
// fork goes as well. Also for a page that was a hole in the file when it was copied.
static void regrow(void) {
    int f = memfd_create("g", 0);
    assert(f >= 0 && !ftruncate(f, 4 * 4096) && pwrite(f, "abcdefgh", 8, 2 * 4096) == 8);
    volatile char *p = mmap(0, 4 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
    assert(p != MAP_FAILED);
    p[100] = 'A', p[4096 + 5] = 'B', p[2 * 4096 + 1] = 'C', p[3 * 4096 + 2] = 'D';
    assert(!ftruncate(f, 4096 + 10) && !ftruncate(f, 4 * 4096));
    printf("regrow: %d %d %d %d %d\n", p[100], p[4096 + 5], p[2 * 4096 + 1], p[2 * 4096], p[3 * 4096 + 2]);
    p[3 * 4096 + 2] = 'E';
    int go[2], back[2];
    assert(!pipe(go) && !pipe(back));
    pid_t c = fork();
    assert(c >= 0);
    if (!c) {
        char x;
        assert(write(go[1], "r", 1) == 1 && read(back[0], &x, 1) == 1);
        printf("regrow child: %d\n", p[3 * 4096 + 2]);
        _exit(0);
    }
    char x;
    assert(read(go[0], &x, 1) == 1);
    assert(!ftruncate(f, 4096) && !ftruncate(f, 4 * 4096));
    assert(write(back[1], "g", 1) == 1);
    int st;
    assert(waitpid(c, &st, 0) == c && WIFEXITED(st) && WEXITSTATUS(st) == 0);
    printf("regrow parent: %d\n", p[3 * 4096 + 2]);
    assert(!munmap((void *)p, 4 * 4096));
    // A mapping from offset 4096: its first page is the file's second, which holds the end after the cut and stays.
    p = mmap(0, 2 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 4096);
    assert(p != MAP_FAILED);
    p[5] = 'F', p[4096 + 5] = 'G';
    assert(!ftruncate(f, 4096 + 10) && !ftruncate(f, 4 * 4096));
    printf("regrow at an offset: %d %d\n", p[5], p[4096 + 5]);
    assert(!munmap((void *)p, 2 * 4096) && !close(f));
    close(go[0]), close(go[1]), close(back[0]), close(back[1]);
}
// A file mapped after another one was cut, with nothing unmapped in between: its copy past the end goes all the same.
static void mapped_after_a_cut(void) {
    int f = memfd_create("h", 0), g = memfd_create("i", 0);
    assert(f >= 0 && g >= 0 && !ftruncate(f, 2 * 4096) && !ftruncate(g, 2 * 4096));
    volatile char *p = mmap(0, 2 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
    assert(p != MAP_FAILED && !ftruncate(f, 4096));
    volatile char *q = mmap(0, 2 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, g, 0);
    assert(q != MAP_FAILED);
    q[4096] = 'M';
    assert(!ftruncate(g, 4096) && !ftruncate(g, 2 * 4096));
    printf("mapped after a cut: %d\n", q[4096]);
    // Two private mappings of one file, one removed after a cut: the copy in the other goes all the same.
    volatile char *r = mmap(0, 2 * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE, g, 0);
    assert(r != MAP_FAILED && !ftruncate(f, 1) && !munmap((void *)q, 2 * 4096));
    r[4096] = 'N';
    assert(!ftruncate(g, 4096) && !ftruncate(g, 2 * 4096));
    printf("the other mapping after a cut: %d\n", r[4096]);
    assert(!munmap((void *)p, 2 * 4096) && !munmap((void *)r, 2 * 4096) && !close(f) && !close(g));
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
    // Copied page beyond the cut, after its copied neighbour within the end was read: SIGBUS all the same.
    {
        int f = memfd_create("b", 0);
        assert(f >= 0 && !ftruncate(f, 8192));
        volatile char *p = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
        assert(p != MAP_FAILED);
        p[0] = 'A', p[4096] = 'B';
        assert(!ftruncate(f, 4096));
        if (!sigsetjmp(jb, 1)) {
            printf("neighbour: %d\n", p[0]);
            (void)p[4096];
            printf("copied after neighbour: no signal\n");
        } else {
            printf("copied after neighbour: sig %d code %d addr %d\n", sig, code, addr == (long)(p + 4096));
        }
        assert(!munmap((void *)p, 8192) && !close(f));
    }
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
    regrow();
    mapped_after_a_cut();
    return 0;
}
