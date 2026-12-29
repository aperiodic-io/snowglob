// shared mappings: file, anonymous and memfd, seen across fork, through read(2) and after msync
#include "t.h"
int main(void) {
    int fd = MUST(open("f", O_RDWR | O_CREAT, 0644));
    MUST(ftruncate(fd, 8192));
    char *a = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    char *b = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 4096);
    OK(a != MAP_FAILED && b != MAP_FAILED);
    strcpy(a + 4096, "via a"); out("%s\n", b);
    strcpy(b, "via b"); out("%s\n", a + 4096);
    char r[16] = {0};
    R(pread(fd, r, 5, 4096)); out("%s\n", r);
    R(pwrite(fd, "write", 5, 0)); out("%s\n", a);
    int *an = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    int *pr = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    an[0] = pr[0] = 1;
    pid_t p = MUST(fork());
    if (!p) { an[0] = 2; pr[0] = 2; strcpy(a, "child"); munmap(a, 8192); _exit(0); }
    reap("child", p);
    out("shared %d private %d file %s\n", an[0], pr[0], a);
    // both directions while both run
    gate g = gate_new(), h = gate_new();
    p = MUST(fork());
    if (!p) { await(g); an[1] = an[0] + 40; post(h); _exit(0); }
    an[0] = 3; post(g); await(h); R(an[1]); reap("child", p);
    R(msync(a, 8192, MS_SYNC)); R(msync(a + 1, 1, MS_SYNC)); R(msync(a, 4096, MS_SYNC | MS_ASYNC));
    int m = MUST(memfd_create("x", 0)); MUST(ftruncate(m, 4096));
    char *mm = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, m, 0);
    p = MUST(fork());
    if (!p) { MUST(pwrite(m, "memfd", 5, 0)); _exit(0); }
    reap("child", p); out("%s\n", mm);
    // growing the file makes the mapped pages usable
    int s = MUST(open("grow", O_RDWR | O_CREAT, 0644));
    char *g2 = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_SHARED, s, 0);
    MUST(ftruncate(s, 8192)); g2[5000] = 'Z'; MUST(pread(s, r, 1, 5000)); out("%c\n", r[0]);
    MUST(ftruncate(s, 100)); MUST(ftruncate(s, 8192)); R(g2[5000]);
    return 0;
}
