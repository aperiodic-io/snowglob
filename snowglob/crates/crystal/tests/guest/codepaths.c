/* One way per argument for the code at an address to change. `codepaths WAY RAN`: a page returns 1; if
   RAN, it has been executed before the machine is cloned. After "ready" comes a number: below 100
   it is what the page has to return next, by the given way, and else the page stays as it is. */
#include "t.h"
#include <pthread.h>
#include <sys/ipc.h>
#include <sys/sendfile.h>
#include <sys/shm.h>
#include <sys/uio.h>
#define AT ((void *)0x100000000)
static unsigned *p = AT; static int fd = -1, ran; static unsigned char c;
static void put(unsigned *q, int v) { q[0] = 0xb8 | v << 8; q[1] = 0xc300; } /* mov $v, %eax; ret */
static void fence(void) { __asm__ volatile("" ::: "memory"); }
static int run(void) { int r = ((int (*)(void))p)(); for (int i = 0; i < 40; i++) if (((int (*)(void))p)() != r) return -1; return r; }
static void map(int prot, int fl) { void *r = mmap(AT, 4096, prot, fl | MAP_FIXED, fd, 0); if (r != AT) { printf("mmap %d\n", errno); exit(1); } }
static void anon(int prot) { fd = -1; map(prot, MAP_PRIVATE | MAP_ANONYMOUS); }
static void file(void) { unsigned b[1024] = {0}; put(b, 1); fd = open("/tmp/code", O_RDWR | O_CREAT | O_TRUNC, 0700); write(fd, b, 4096); }
static unsigned nb[1024];
static void a_rwx(void) { anon(7); put(p, 1); }
static void b_direct(int v) { put(p, v); fence(); }
static void a_rx(void) { anon(3); put(p, 1); mprotect(p, 4096, 5); }
static void b_protect(int v) { mprotect(p, 4096, 3); put(p, v); mprotect(p, 4096, 5); fence(); }
static void a_none(void) { anon(3); put(p, 1); if (ran) mprotect(p, 4096, 5); }
static void b_late(int v) { if (ran) mprotect(p, 4096, 3); put(p, v); }
static void b_remap(int v) { munmap(p, 4096); anon(3); put(p, v); mprotect(p, 4096, 5); fence(); }
static void b_fixed(int v) { anon(7); put(p, v); fence(); }
static void b_mremap(int v) { unsigned *q = mmap(0, 4096, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); put(q, v); mprotect(q, 4096, 5); mremap(q, 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, p); fence(); }
static void a_priv(void) { file(); map(5, MAP_PRIVATE); }
static void a_shar(void) { file(); map(5, MAP_SHARED); }
static void b_pwrite(int v) { put(nb, v); pwrite(fd, nb, 8, 0); fence(); }
static void b_trunc(int v) { put(nb, v); ftruncate(fd, 0); pwrite(fd, nb, 4096, 0); fence(); }
static void b_otrunc(int v) { put(nb, v); int f = open("/tmp/code", O_WRONLY | O_TRUNC); write(f, nb, 4096); close(f); fence(); }
static void b_sendfile(int v) { int f = open("/tmp/new", O_RDWR | O_CREAT, 0600); put(nb, v); write(f, nb, 4096); off_t o = 0; lseek(fd, 0, 0); sendfile(fd, f, &o, 4096); fence(); }
static void b_copyrange(int v) { int f = open("/tmp/new", O_RDWR | O_CREAT, 0600); put(nb, v); write(f, nb, 4096); loff_t o = 0, d = 0; copy_file_range(f, &o, fd, &d, 4096, 0); fence(); }
static void b_splice(int v) { int q[2]; pipe(q); put(nb, v); write(q[1], nb, 4096); loff_t d = 0; splice(q[0], 0, fd, &d, 4096, 0); fence(); }
static void b_punch(int v) { put(nb, v); fallocate(fd, 3, 0, 4096); pwrite(fd, nb, 8, 0); fence(); }
/* the file grows under a mapping that had nothing behind it */
static void a_short(void) { file(); map(5, MAP_PRIVATE); if (!ran) ftruncate(fd, 0); }
static void b_grow(int v) { put(nb, v); pwrite(fd, nb, 4096, 0); fence(); }
static void b_alias(int v) { unsigned *w = mmap(0, 4096, 3, MAP_SHARED, fd, 0); munmap(p, 4096); w = mmap(0, 4096, 3, MAP_SHARED, fd, 0); put(w, v); munmap(w, 4096); map(5, MAP_SHARED); fence(); }
static void a_cow(void) { file(); map(7, MAP_PRIVATE); put(p, 1); }
static void b_dontneed(int v) { put(nb, v); pwrite(fd, nb, 8, 0); madvise(p, 4096, MADV_DONTNEED); fence(); }
static void b_thread_(void *a) { put(p, (long)a); fence(); }
static void b_thread(int v) { pthread_t t; pthread_create(&t, 0, (void *)b_thread_, (void *)(long)v); pthread_join(t, 0); fence(); }
static void b_vfork(int v) { static int w; w = v; if (!vfork()) { put(p, w); fence(); _exit(0); } wait(0); fence(); }
/* a child changes its own page, runs it, and so does the parent; each has its own */
static void b_child(int v) { int s; fflush(stdout); pid_t k = fork(); if (!k) { put(p, v + 1); fence(); printf("child %d\n", run()); fflush(stdout); _exit(0); } waitpid(k, &s, 0); printf("between %d\n", run()); put(p, v); fence(); }
static void b_parent(int v) { int s, q[2]; char x; pipe(q); fflush(stdout); pid_t k = fork(); if (!k) { read(q[0], &x, 1); printf("child %d\n", run()); put(p, v + 1); fence(); printf("child %d\n", run()); fflush(stdout); _exit(0); } put(p, v); fence(); run(); write(q[1], "x", 1); waitpid(k, &s, 0); }
static void b_exec(int v) { char n[9]; sprintf(n, "%d", v); fflush(stdout); pid_t k = fork(); if (!k) execl("/t", "/t", "leaf", n, (char *)0); wait(0); put(p, v); fence(); }
static void a_shm(void) { int i = shmget(IPC_PRIVATE, 4096, 0700); unsigned *w = shmat(i, 0, 0); put(w, 1); shmdt(w); if (shmat(i, AT, SHM_RDONLY) != AT || mprotect(AT, 4096, 5)) printf("shmat %d\n", errno); fd = i; }
static void b_shm(int v) { unsigned *w = shmat(fd, 0, 0); shmdt(p); w = shmat(fd, 0, 0); put(w, v); shmdt(w); shmat(fd, AT, SHM_RDONLY); mprotect(AT, 4096, 5); fence(); }
/* by the kernel, into a page that is writable and executable */
static void b_read(int v) { int q[2]; pipe(q); put(nb, v); write(q[1], nb, 8); read(q[0], p, 8); fence(); }
static void a_two(void) { a_rwx(); }
static void b_two(int v) { for (int i = 1; i <= v; i++) { put(p, i); fence(); if (run() != i) printf("stale at %d\n", i); } }
/* nothing is mapped there when the machine is cloned, and each clone maps something else */
static void a_empty(void) { file(); if (ran) map(5, MAP_PRIVATE); }
static void b_map(int v) { put(nb, v); pwrite(fd, nb, 8, 0); map(5, MAP_PRIVATE); }
/* the page returns to what the file has, 7, and nothing else changes */
static void a_back(void) { file(); put(nb, 7); pwrite(fd, nb, 8, 0); map(7, MAP_PRIVATE); put(p, 1); fence(); }
static void b_back(int v) { madvise(p, 4096, MADV_DONTNEED); if (v != 7) { put(p, v); fence(); } }
/* code that is gone must not run, although it did before */
static sigjmp_buf jb; static void segv(int s) { siglongjmp(jb, 1); }
static void b_gone(int v) { signal(SIGSEGV, segv); munmap(p, 4096); if (!sigsetjmp(jb, 1)) { run(); puts("stale: ran an unmapped page"); } anon(7); put(p, v); fence(); }
static void none(int v) {}
static struct { char *n; void (*a)(void); void (*b)(int); } T[] = {
    {"direct", a_rwx, b_direct}, {"mprotect", a_rx, b_protect}, {"late", a_none, b_late}, {"munmap+mmap", a_rx, b_remap}, {"MAP_FIXED", a_rwx, b_fixed}, {"mremap", a_rx, b_mremap},
    {"write private", a_priv, b_pwrite}, {"write shared", a_shar, b_pwrite}, {"ftruncate", a_priv, b_trunc}, {"O_TRUNC", a_shar, b_otrunc}, {"sendfile", a_priv, b_sendfile}, {"copy_file_range", a_shar, b_copyrange}, {"splice", a_priv, b_splice}, {"fallocate", a_priv, b_punch}, {"grow", a_short, b_grow},
    {"alias", a_shar, b_alias}, {"madvise", a_cow, b_dontneed}, {"thread", a_rwx, b_thread}, {"vfork", a_rwx, b_vfork}, {"fork, child", a_rwx, b_child}, {"fork, parent", a_rwx, b_parent}, {"exec", a_rwx, b_exec}, {"shmat", a_shm, b_shm}, {"kernel writes", a_rwx, b_read}, {"many times", a_two, b_two}, {"mmap", a_empty, b_map}, {"back to file", a_back, b_back}, {"munmap", a_rx, b_gone}, {"by the host", a_priv, none}};
int main(int n, char **v) {
    if (n == 1) { for (int i = 0; i < sizeof T / sizeof *T; i++) puts(T[i].n); return 0; }
    if (!strcmp(v[1], "leaf")) { anon(7); put(p, atoi(v[2]) + 2); fence(); printf("exec'd %d\n", run()); return 0; }
    ran = v[2][0] == '1';
    for (int i = 0; i < sizeof T / sizeof *T; i++) if (!strcmp(T[i].n, v[1])) {
        T[i].a(); if (ran) printf("before %d\n", run());
        if (T[i].b == b_map && ran) munmap(p, 4096);
        puts("ready"); fflush(stdout); if (read(0, &c, 1) != 1) return 1;
        int late = T[i].b == b_late || T[i].b == b_grow;
        if (c < 100) T[i].b(c); else if (T[i].b == b_grow && !ran) b_grow(1);
        else if (T[i].b == b_map) b_map(1);
        if (late) { mprotect(p, 4096, 5); fence(); }
        int r = run(); printf("after %d\n", r); if (c < 100 && T[i].b != none && r != c) puts("WRONG"); return 0;
    }
    return 9;
}
