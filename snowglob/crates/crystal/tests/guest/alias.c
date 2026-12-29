/* Every way of changing code that is mapped executable, each followed by running it. */
#include "t.h"
#include <sys/sendfile.h>
static void put(unsigned *p, int v) { p[0] = 0xb8 | v << 8; p[1] = 0xc300; } /* mov $v, %eax; ret */
static int run(void *p) { return ((int (*)(void))p)(); }
static int hot(void *p) { int s = 0; for (int i = 0; i < 50; i++) s += run(p); return s; }
int main(int c, char **v) {
    setvbuf(stdout, 0, _IONBF, 0);
    unsigned b[2]; int f = open("/tmp/code", O_RDWR | O_CREAT | O_TRUNC, 0755); ftruncate(f, 8192); put(b, 1); pwrite(f, b, 8, 0);
    unsigned *x = mmap(0, 4096, 5, MAP_PRIVATE, f, 0); P(hot(x));
    /* writes to the file reach private text that was not copied */
    put(b, 2); pwrite(f, b, 8, 0); P(hot(x));
    /* a shared writable view of the same file */
    P(mmap(0, 4096, 3, MAP_SHARED, f, 0) == MAP_FAILED); unsigned *ro = mmap(0, 4096, 1, MAP_SHARED, f, 0); P(ro != MAP_FAILED); P(mprotect(ro, 4096, 3));
    if (!fork()) { P(mprotect(ro, 4096, 3)); P(mmap(0, 4096, 3, MAP_SHARED, f, 0) == MAP_FAILED); put(b, 3); pwrite(f, b, 8, 0); _exit(0); } wait(0); P(hot(x));
    int p[2]; pipe(p); put(b, 4); write(p[1], b, 8); lseek(f, 0, SEEK_SET); struct iovec io = {b, 8}; put(b, 5); P(pwritev(f, &io, 1, 0)); P(hot(x));
    int g = open("/tmp/src", O_RDWR | O_CREAT | O_TRUNC, 0644); put(b, 6); write(g, b, 8); loff_t i = 0, o = 0; P(copy_file_range(g, &i, f, &o, 8, 0)); P(hot(x));
    put(b, 7); pwrite(g, b, 8, 0); off_t so = 0; lseek(f, 0, SEEK_SET); P(sendfile(f, g, &so, 8)); P(hot(x));
    munmap(x, 4096); unsigned *w = mmap(0, 4096, 3, MAP_SHARED, f, 0); P(w != MAP_FAILED); P(mmap(0, 4096, 5, MAP_PRIVATE, f, 0) == MAP_FAILED); P(mprotect(ro, 4096, 5)); put(w, 8); munmap(w, 4096);
    x = mmap(0, 4096, 5, MAP_PRIVATE, f, 0); P(hot(x));
    /* private memory: W^X flips, RWX, remap, MAP_FIXED */
    unsigned *a = mmap(0, 8192, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); put(a, 9); mprotect(a, 4096, 5); P(hot(a)); mprotect(a, 4096, 3); put(a, 10); mprotect(a, 4096, 5); P(hot(a));
    unsigned *j = mmap(0, 4096, 7, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0); for (int k = 11; k < 15; k++) { put(j, k); __builtin___clear_cache(j, j + 2); P(hot(j)); }
    put(b, 15); int nul = open("/tmp/src", O_RDONLY); pwrite(g, b, 8, 0); P(pread(nul, j, 8, 0)); __builtin___clear_cache(j, j + 2); P(hot(j));
    mprotect(a, 4096, 3); put(a, 16); put(a + 1024, 17); mprotect(a, 8192, 5); P(hot(a)); P(hot(a + 1024)); munmap(a, 4096); unsigned *q = mremap(a + 1024, 4096, 4096, MREMAP_MAYMOVE | MREMAP_FIXED, a); P(q == a); P(hot(a));
    P(mmap(a, 4096, 5, MAP_PRIVATE | MAP_FIXED, f, 0) == a); P(hot(a)); ftruncate(f, 0); put(b, 18); ftruncate(f, 4096); pwrite(f, b, 8, 0); P(hot(a));
    int id = shmget(IPC_PRIVATE, 4096, IPC_CREAT | 0700); P(shmat(id, 0, SHM_EXEC) == (void *)-1); unsigned *s = shmat(id, 0, 0); P(shmat(id, 0, 0) != (void *)-1); P(mprotect(s, 4096, 5));
    P(mmap(0, 4096, 7, MAP_SHARED | MAP_ANONYMOUS, -1, 0) == MAP_FAILED);
    P(open("/proc/self/exe", O_WRONLY));
}
