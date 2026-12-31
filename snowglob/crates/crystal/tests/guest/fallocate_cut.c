// A hole that was mapped, cut off and then written again must show the write through the mapping, whether or not its
// page was reserved past the end or the file grown in between. A cut that drops no page has to be told all the same.
// Compared with this host's Linux by `a_mapping_sees_what_is_written_after_a_cut` (abi.rs).
#include "t.h"
static int go(int tail, int keep, int grow) {
    int m = memfd_create("m", 0); assert(!ftruncate(m, 16384));
    volatile char *p = mmap(0, 16384, PROT_READ, MAP_SHARED, m, 0);
    int z = p[0] + p[4096] + p[8192];
    if (tail) assert(pwrite(m, "t", 1, 12288) == 1);
    assert(!ftruncate(m, 4096));
    if (keep) assert(!fallocate(m, FALLOC_FL_KEEP_SIZE, 0, 16384));
    if (grow) assert(!ftruncate(m, 16384));
    assert(pwrite(m, "yy", 2, 8192) == 2);
    return z + p[8192];
}
int main(void) {
    setvbuf(stdout, 0, _IONBF, 0);
    for (int i = 0; i < 8; i++) printf("page cut %d, reserved %d, grown first %d: %d\n", i & 1, i >> 1 & 1, i >> 2, go(i & 1, i >> 1 & 1, i >> 2));
    return 0;
}
