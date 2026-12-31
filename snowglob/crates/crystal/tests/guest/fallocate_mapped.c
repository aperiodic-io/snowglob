// A hole that is mapped shows the page of zeroes. Once fallocate has put a page there, later writes must show through
// the mapping, or a reader of shared memory never sees them. Compared with this host's Linux by
// `a_mapping_sees_what_is_written_after_fallocate` (abi.rs).
#include "t.h"
static void here(const char *what, int flags, off_t size, off_t len) {
    int m = memfd_create("m", 0);
    assert(m >= 0 && !ftruncate(m, size));
    volatile char *p = mmap(0, 16384, PROT_READ, MAP_SHARED, m, 0);
    assert(p != MAP_FAILED);
    int before = p[0] + p[4096] + p[8192];
    if (len) assert(!fallocate(m, flags, 0, len));
    assert(pwrite(m, "y", 1, 4096) == 1);
    int first = p[4096];
    assert(pwrite(m, "z", 1, 4097) == 1);
    printf("%s: before %d, then %d and %d\n", what, before, first, p[4097]);
    assert(!munmap((void *)p, 16384) && !close(m));
}
static void child(int reserve) {
    int f = memfd_create("c", 0);
    assert(f >= 0 && !ftruncate(f, 8192));
    int a[2], b[2];
    assert(!pipe(a) && !pipe(b));
    char c;
    pid_t p = fork();
    if (!p) {
        volatile char *m = mmap(0, 8192, PROT_READ, MAP_SHARED, f, 0);
        c = m[4096];
        assert(write(a[1], "r", 1) == 1 && read(b[0], &c, 1) == 1);
        _exit(m[4096]);
    }
    assert(read(a[0], &c, 1) == 1);
    if (reserve) assert(!fallocate(f, 0, 0, 8192));
    assert(pwrite(f, "y", 1, 4096) == 1 && write(b[1], "g", 1) == 1);
    int st;
    assert(waitpid(p, &st, 0) == p);
    printf("reserved %d: the child sees %d\n", reserve, WEXITSTATUS(st));
    close(f), close(a[0]), close(a[1]), close(b[0]), close(b[1]);
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    here("no fallocate", 0, 16384, 0);
    here("fallocate", 0, 16384, 16384);
    here("size kept", FALLOC_FL_KEEP_SIZE, 16384, 16384);
    here("growing from a whole page", 0, 16384, 20480);
    here("growing from within a page", 0, 12289, 20480);
    child(0);
    child(1);
    return 0;
}
