// More of `trunc_cow`: a cut takes the private copies past the new end from every address space that maps the file: a thread
// that runs on another CPU meanwhile, a process that maps it after exec and runs meanwhile; a file opened by two names and also
// mapped shared (that mapping keeps to the file); ends within a page, a mapping wholly past the end, one at an offset, one
// moved by mremap; a run of 1,024 pages; an executable mapping. Compared with this host's Linux by
// `a_cut_takes_the_copies_from_every_mapping` (abi.rs).
#include "t.h"
static __thread sigjmp_buf jb;
static __thread volatile long addr;
static __thread volatile int code, sig;
static void bus(int s, siginfo_t *i, void *u) { sig = s; addr = (long)i->si_addr; code = i->si_code; siglongjmp(jb, 1); }
#define PG 4096
static void touch(const char *what, volatile char *p, int wr) {
    if (!sigsetjmp(jb, 1)) {
        int v = wr ? (p[0] = 'Q') : p[0];
        printf("%s: no signal %d\n", what, v);
    } else {
        printf("%s: sig %d code %d addr %d\n", what, sig, code, addr == (long)p);
    }
}
static volatile char *tp;
static volatile int flag;
static void *thr(void *a) {
    tp[PG] = 'T';
    __atomic_store_n(&flag, 1, __ATOMIC_SEQ_CST);
    while (__atomic_load_n(&flag, __ATOMIC_SEQ_CST) != 2) {
    }
    touch("thread spinning", tp + PG, 0);
    return 0;
}
int main(int argc, char **argv) {
    setvbuf(stdout, 0, _IONBF, 0);
    struct sigaction a = {0};
    a.sa_sigaction = bus;
    a.sa_flags = SA_SIGINFO | SA_NODEFER;
    sigaction(SIGBUS, &a, 0);
    if (argc > 2) {
        // After exec: the file, two pipes and a shared page to wait on.
        int f = atoi(argv[2]), w = atoi(argv[3]), r = atoi(argv[4]), sf = atoi(argv[5]);
        volatile int *fl = mmap(0, PG, PROT_READ | PROT_WRITE, MAP_SHARED, sf, 0);
        volatile char *m = mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
        m[PG] = 'X', m[3 * PG] = 'Y';
        char c;
        assert(write(w, "r", 1) == 1 && read(r, &c, 1) == 1);
        touch("exec child page 1", m + PG, 0);
        __atomic_store_n(fl, 1, __ATOMIC_SEQ_CST);
        while (__atomic_load_n(fl, __ATOMIC_SEQ_CST) != 2) {
        }
        touch("exec child spinning page 3", m + 3 * PG, 0);
        _exit(0);
    }
    // A thread that spins on another CPU while the main one cuts.
    {
        int f = memfd_create("a", 0);
        assert(!ftruncate(f, 2 * PG));
        tp = mmap(0, 2 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
        pthread_t t;
        pthread_create(&t, 0, thr, 0);
        while (__atomic_load_n(&flag, __ATOMIC_SEQ_CST) != 1) {
        }
        assert(!ftruncate(f, PG));
        __atomic_store_n(&flag, 2, __ATOMIC_SEQ_CST);
        pthread_join(t, 0);
        munmap((void *)tp, 2 * PG), close(f);
    }
    // Another process, by exec: the second touch after it spun on another CPU while the parent cut.
    {
        int f = memfd_create("b", 0), sf = memfd_create("s", 0);
        assert(!ftruncate(f, 4 * PG) && !ftruncate(sf, PG));
        volatile int *fl = mmap(0, PG, PROT_READ | PROT_WRITE, MAP_SHARED, sf, 0);
        int go[2], back[2];
        assert(!pipe(go) && !pipe(back));
        pid_t c = fork();
        if (!c) {
            char b[5][16];
            sprintf(b[0], "%d", f), sprintf(b[1], "%d", go[1]), sprintf(b[2], "%d", back[0]), sprintf(b[3], "%d", sf);
            char *av[] = {"t", "x", b[0], b[1], b[2], b[3], 0};
            execv("/proc/self/exe", av);
            _exit(9);
        }
        char x;
        assert(read(go[0], &x, 1) == 1);
        assert(!ftruncate(f, PG + 1));
        assert(write(back[1], "g", 1) == 1);
        while (__atomic_load_n(fl, __ATOMIC_SEQ_CST) != 1) {
        }
        assert(!ftruncate(f, PG));
        __atomic_store_n(fl, 2, __ATOMIC_SEQ_CST);
        int st;
        waitpid(c, &st, 0);
        printf("exec child status %d\n", st);
        close(f), close(sf), close(go[0]), close(go[1]), close(back[0]), close(back[1]);
    }
    // MAP_SHARED and MAP_PRIVATE of one file by two names, cut and grown again by name.
    {
        mkdir("/tmp", 01777);
        char d[] = "/tmp/tcXXXXXX", n1[64], n2[64];
        assert(mkdtemp(d));
        sprintf(n1, "%s/a", d), sprintf(n2, "%s/b", d);
        int f = open(n1, O_RDWR | O_CREAT, 0600);
        assert(f >= 0 && !link(n1, n2) && !ftruncate(f, 4 * PG));
        int g = open(n2, O_RDWR);
        volatile char *s = mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
        volatile char *p = mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, g, 0);
        s[3 * PG] = 's';
        p[0] = 'a', p[PG] = 'b', p[2 * PG] = 'c', p[3 * PG + 1] = 'd';
        assert(!truncate(n1, PG + 7));
        touch("shared past", s + 3 * PG, 0);
        touch("private past", p + 2 * PG, 0);
        touch("private end page", p + PG, 0);
        assert(!truncate(n2, 4 * PG));
        s[2 * PG] = 'S';
        printf("names regrow: %d %d %d %d %d\n", p[0], p[PG], p[2 * PG], p[3 * PG], p[3 * PG + 1]);
        munmap((void *)s, 4 * PG), munmap((void *)p, 4 * PG), close(f), close(g), unlink(n1), unlink(n2), rmdir(d);
    }
    // Ends within a page, a mapping wholly past the end, one at an offset and one moved.
    {
        int f = memfd_create("c", 0);
        assert(!ftruncate(f, 8 * PG));
        volatile char *p = mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 4 * PG);
        volatile char *q = mmap(0, 4 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 0);
        volatile char *r = mmap(0, 2 * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE, f, 2 * PG);
        for (int i = 0; i < 4; i++) p[i * PG] = 'p', q[i * PG] = 'q';
        r[0] = 'r', r[PG] = 'R';
        r = mremap((void *)r, 2 * PG, 3 * PG, MREMAP_MAYMOVE | MREMAP_FIXED, (void *)(p + 16 * PG));
        assert(r != MAP_FAILED);
        assert(!ftruncate(f, 3 * PG - 1));
        touch("offset map past", p, 0);
        touch("q page 2", q + 2 * PG, 0);
        touch("q page 3", q + 3 * PG, 1);
        touch("moved page 0 (file 2)", r, 0);
        touch("moved page 1 (file 3)", r + PG, 0);
        assert(!ftruncate(f, 2 * PG + 1));
        touch("q page 2 after 2nd cut", q + 2 * PG, 0);
        assert(!ftruncate(f, 1));
        assert(!ftruncate(f, 8 * PG));
        printf("unaligned regrow: %d %d %d %d %d %d\n", q[0], q[PG], q[2 * PG], q[3 * PG], p[0], r[0]);
        munmap((void *)p, 4 * PG), munmap((void *)q, 4 * PG), munmap((void *)r, 3 * PG), close(f);
    }
    // A run of 1,024 pages, aligned to 2 MiB, cut in the middle.
    {
        int f = memfd_create("d", 0);
        long n = 1024;
        assert(!ftruncate(f, n * PG));
        char *raw = mmap(0, (n + 512) * PG, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        char *al = (char *)(((long)raw + (2 << 20) - 1) & ~((2L << 20) - 1));
        volatile char *p = mmap(al, n * PG, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_FIXED, f, 0);
        madvise((void *)p, n * PG, MADV_HUGEPAGE);
        for (long i = 0; i < n; i++) p[i * PG + 5] = 1 + i % 100;
        assert(!ftruncate(f, 600 * PG + 100) && !ftruncate(f, n * PG));
        long sum = 0, nz = 0;
        for (long i = 0; i < n; i++) sum += p[i * PG + 5], nz += p[i * PG + 5] != 0;
        printf("run: sum %ld nonzero %ld\n", sum, nz);
        munmap(raw, (n + 512) * PG), close(f);
    }
    // An executable private mapping with a copy that ran.
    {
        int f = memfd_create("e", 0);
        assert(!ftruncate(f, 2 * PG));
        volatile unsigned char *p = mmap(0, 2 * PG, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE, f, 0);
        p[PG] = 0xc3;
        ((void (*)(void))(p + PG))();
        assert(!ftruncate(f, PG));
        touch("exec past", (volatile char *)p + PG, 0);
        assert(!ftruncate(f, 2 * PG));
        printf("exec regrow: %d\n", p[PG]);
        munmap((void *)p, 2 * PG), close(f);
    }
    return 0;
}
